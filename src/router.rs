//! O roteador, sem token: `@frente` → a frente atual, se o último turno foi há menos de 30 min e a
//! mensagem não abre outro assunto → voto das entidades → margem de BM25 sobre os cartões → «geral»
//! (`docs/desenho.md`, «Roteador»). No BM25, o link não conta (é entidade, não assunto), e uma
//! palavra só em comum com o cartão não basta: em 17/12, o «cria» de «cria um card» casou com «a
//! ponte que cria cards» de um cartão e levou o pedido a uma frente de outro produto.

use crate::Res;
use crate::config::Config;
use crate::fronts::{Front, GERAL, State, slug};
use crate::recall::fts_query;
use rusqlite::{Connection, params};

/// A janela do fio: uma mensagem até 30 min depois do último turno continua a conversa.
pub const STICKY_MS: i64 = 30 * 60_000;
/// Dentro da janela, só estas aberturas, no começo da mensagem, dizem que o assunto é outro. Uma
/// entidade no meio do fio não basta: «leia as regras da pasta acme/loja» depois de um SQL é o mesmo
/// fio.
const NEW_TOPIC: &[&str] = &[
    "outro assunto",
    "assunto novo",
    "novo assunto",
    "mudando de assunto",
    "mudar de assunto",
    "trocando de assunto",
    "nova demanda",
    "outra demanda",
];
/// No BM25 dos cartões, a primeira tem de valer tanto mais que a segunda.
const MARGIN: f64 = 1.5;
/// E valer algo sozinha: uma palavra que está em quase todos os cartões tem IDF quase zero, e só
/// o tamanho do cartão a desempataria.
const MIN_SCORE: f64 = 0.5;
/// E casar com o cartão em pelo menos tantas palavras diferentes: uma só costuma ser o verbo do
/// pedido («cria», «lê»), e não o assunto.
const MIN_TERMS: usize = 2;
/// O voto mínimo da frente que as entidades escolhem: a entidade do cartão (peso 1) ou repetida nas
/// rodadas. Uma menção de passagem a uma entidade instável (um canal do chat, com estabilidade 0,22,
/// numa rodada só: 0,5 × 0,72) não basta: o canal é o lugar da conversa, não o assunto, e o turno
/// que foi para a frente errada não ensina o canal a ela.
const MIN_VOTE: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    Explicit,
    /// A entidade que mais pesou, e se a frente estava arquivada (a menção a reabre).
    Entity {
        key: String,
        reopened: bool,
    },
    Sticky,
    Card,
    General,
    /// `/mover`.
    Moved,
    /// O cérebro devolveu `[rota: x]`.
    Brain,
    /// A conversa de uma tarefa aberta (`/abrir`).
    Task,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub ws: String,
    pub why: Why,
}

impl Route {
    /// A linha que aparece antes da resposta.
    pub fn line(&self) -> String {
        // A frente de uma tarefa tem o id dela por nome: a linha diz só que é a conversa da tarefa.
        match self.why {
            Why::Task => format!("→ {}", self.why_text()),
            _ => format!("→ {} · {}", self.ws, self.why_text()),
        }
    }

    /// Por que a mensagem foi para essa frente, em palavras.
    pub fn why_text(&self) -> String {
        match &self.why {
            Why::Explicit => "pedida com @".to_string(),
            Why::Entity {
                key,
                reopened: true,
            } => format!("reaberta por {key}"),
            Why::Entity {
                key,
                reopened: false,
            } => format!("por {key}"),
            Why::Sticky => "continua".into(),
            Why::Card => "pelo cartão".into(),
            Why::General => "sem frente clara".into(),
            Why::Moved => "movida".into(),
            Why::Brain => "o cérebro pediu".into(),
            Why::Task => "conversa da tarefa".into(),
        }
    }
}

/// Decide a frente de uma mensagem. `current` é a frente do último turno e quando ele foi.
/// Devolve a rota e o texto sem o `@frente` do começo.
pub fn route(
    c: &Connection,
    cfg: &Config,
    fronts: &[Front],
    msg: &str,
    current: Option<(&str, i64)>,
    now: i64,
) -> Res<(Route, String)> {
    let text = msg.trim();
    // 1. @frente explícito.
    if let Some(rest) = text.strip_prefix('@') {
        let (name, body) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let s = slug(name);
        if let Some(f) = fronts.iter().find(|f| f.id == s || slug(&f.name) == s) {
            let r = Route {
                ws: f.id.clone(),
                why: Why::Explicit,
            };
            return Ok((r, body.trim().to_string()));
        }
    }
    // 2. A frente atual, se o último turno foi há pouco e a mensagem não abre outro assunto: o fio
    //    da conversa vale mais que uma entidade citada nele, porque cada frente tem o seu cérebro e
    //    trocar de frente é perder o que se falou.
    if let Some((ws, at)) = current
        && now - at < STICKY_MS
        && !new_topic(text)
        && fronts.iter().any(|f| f.id == ws)
    {
        return Ok((
            Route {
                ws: ws.into(),
                why: Why::Sticky,
            },
            text.into(),
        ));
    }
    // 3. Voto das entidades: cada chave da mensagem que a frente tem vale o peso dela vezes
    //    (0,5 + estabilidade do tipo); uma tabela pesa mais que uma PR.
    let ents = cfg.extractor.extract(text);
    if !ents.is_empty() {
        let mut votes: Vec<(String, f64, String, f64)> = Vec::new(); // frente, total, chave, peso
        let mut st = c.prepare_cached("SELECT ws, weight FROM ws_entity WHERE entity = ?1")?;
        for e in &ents {
            let kind = e.split_once(':').map_or("", |k| k.0);
            let factor = 0.5 + cfg.extractor.stability(kind);
            for row in st.query_map([e], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))? {
                let (ws, w) = row?;
                let v = w * factor;
                match votes.iter_mut().find(|x| x.0 == ws) {
                    Some(x) => {
                        x.1 += v;
                        if v > x.3 {
                            (x.2, x.3) = (e.clone(), v);
                        }
                    }
                    None => votes.push((ws, v, e.clone(), v)),
                }
            }
        }
        votes.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some(top) = votes.first()
            && top.1 >= MIN_VOTE
            && votes.get(1).is_none_or(|second| second.1 < top.1)
            && let Some(f) = fronts.iter().find(|f| f.id == top.0)
        {
            let reopened = f.state == State::Arquivada;
            return Ok((
                Route {
                    ws: f.id.clone(),
                    why: Why::Entity {
                        key: top.2.clone(),
                        reopened,
                    },
                },
                text.into(),
            ));
        }
    }
    // 4. Margem de BM25 sobre os cartões, sem os links.
    let words: String = text
        .split_whitespace()
        .filter(|w| !w.contains("://"))
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(q) = fts_query(&words) {
        let top: Vec<(String, f64)> = c
            .prepare_cached(
                "SELECT id, bm25(ws_fts) FROM ws_fts WHERE ws_fts MATCH ?1 ORDER BY 2 LIMIT 2",
            )?
            .query_map(params![q], |r| Ok((r.get(0)?, -r.get::<_, f64>(1)?)))?
            .collect::<Result<_, _>>()?;
        if let Some((ws, s)) = top.first()
            && *s >= MIN_SCORE
            && top.get(1).is_none_or(|(_, s2)| *s >= MARGIN * s2.max(0.0))
            && ws != GERAL
            && shared_terms(c, ws, &words)? >= MIN_TERMS
        {
            return Ok((
                Route {
                    ws: ws.clone(),
                    why: Why::Card,
                },
                text.into(),
            ));
        }
    }
    Ok((
        Route {
            ws: GERAL.into(),
            why: Why::General,
        },
        text.into(),
    ))
}

/// Quantas palavras diferentes da mensagem o cartão da frente tem.
fn shared_terms(c: &Connection, ws: &str, text: &str) -> Res<usize> {
    let mut st =
        c.prepare_cached("SELECT count(*) FROM ws_fts WHERE ws_fts MATCH ?1 AND id = ?2")?;
    let mut n = 0;
    for t in crate::recall::terms(text) {
        n +=
            usize::from(st.query_row(params![format!("\"{t}\""), ws], |r| r.get::<_, i64>(0))? > 0);
    }
    Ok(n)
}

/// A mensagem começa dizendo que o assunto é outro.
fn new_topic(text: &str) -> bool {
    let t = text.trim_start().to_lowercase();
    NEW_TOPIC.iter().any(|p| t.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::{self, tests::config};
    use crate::time;

    /// Três frentes de exemplo e uma conexão: pedidos (a tabela_pedidos), fretes (os correios) e
    /// loja (as regras da pasta acme/loja, um repositório).
    fn setup(name: &str) -> (Config, Connection, Vec<Front>) {
        let mut cfg = config(name);
        let ents: toml::Table = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27\n[[nomes]]\ntipo = \"repo\"\nnomes = [\"acme/loja\"]"
            .parse()
            .unwrap();
        cfg.extractor =
            crate::entities::Extractor::new(&ents, &[], std::path::Path::new("/h")).unwrap();
        let dir = fronts::cards_dir(&cfg);
        for (file, card) in [
            (
                "pedidos.md",
                "# Pedidos\n\nA fila de pedidos duplica linhas na tabela_pedidos.\n",
            ),
            (
                "fretes.md",
                "# Fretes\n\nCotação de frete pelos correios, tabela_fretes.\n",
            ),
            ("loja.md", "# Loja\n\nAs regras da pasta acme/loja.\n"),
        ] {
            std::fs::write(dir.join(file), card).unwrap();
        }
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let fs = fronts::sync(&c, &cfg).unwrap();
        (cfg, c, fs)
    }

    #[test]
    fn routes_in_the_designed_order() {
        let (cfg, c, fs) = setup("router");
        let now = time::now_ms();
        let r = |msg: &str, cur: Option<(&str, i64)>| route(&c, &cfg, &fs, msg, cur, now).unwrap();

        let (rt, body) = r("@fretes e o prazo?", None);
        assert_eq!(
            (rt.ws.as_str(), rt.why.clone(), body.as_str()),
            ("fretes", Why::Explicit, "e o prazo?")
        );
        // Sem frente atual, a entidade decide.
        let (rt, _) = r("de novo linha duplicada na tabela_pedidos?", None);
        assert_eq!(rt.line(), "→ pedidos · por tabela:tabela_pedidos");
        // Com um turno há pouco, a frente atual vence a entidade.
        let (rt, _) = r(
            "de novo linha duplicada na tabela_pedidos?",
            Some(("fretes", now - 60_000)),
        );
        assert_eq!((rt.ws.as_str(), rt.why), ("fretes", Why::Sticky));
        // Depois da janela, a entidade decide de novo.
        let (rt, _) = r(
            "de novo linha duplicada na tabela_pedidos?",
            Some(("fretes", now - 2 * STICKY_MS)),
        );
        assert_eq!(rt.line(), "→ pedidos · por tabela:tabela_pedidos");
        // Sem entidade e depois da janela, o BM25 dos cartões decide se houver margem.
        let (rt, _) = r(
            "a cotação dos correios atrasou",
            Some(("pedidos", now - 2 * STICKY_MS)),
        );
        assert_eq!((rt.ws.as_str(), rt.why), ("fretes", Why::Card));
        assert_eq!(
            r("bom dia", None).0,
            Route {
                ws: GERAL.into(),
                why: Why::General
            }
        );

        // Uma frente arquivada é reaberta pela menção a uma chave dela.
        let mut fs = fs.clone();
        fs.iter_mut()
            .filter(|f| f.id == "pedidos")
            .for_each(|f| f.state = State::Arquivada);
        let (rt, _) = route(&c, &cfg, &fs, "a tabela_pedidos voltou", None, now).unwrap();
        assert_eq!(rt.line(), "→ pedidos · reaberta por tabela:tabela_pedidos");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A sequência de 16/12, em versão sintética: um SQL em pedidos, depois uma pasta de outro
    /// repositório, um pedido para guardar na memória e «gera os sqls certo». Antes, a pasta levava a
    /// conversa para loja, e o cérebro de lá não sabia de que SQL se tratava. Agora tudo fica em
    /// pedidos, e o repositório citado entra nas rodadas de pedidos.
    #[test]
    fn a_follow_up_stays_in_the_thread() {
        let (cfg, c, fs) = setup("fio");
        let t0 = time::now_ms();
        let mut cur: Option<(String, i64)> = None;
        let mut got = Vec::new();
        for (i, msg) in [
            "o relatório da tabela_pedidos está lento: gera uma generic query",
            "o primeiro sql não rodou, bateu no firewall",
            "ainda dá erro",
            "leia as regras da pasta acme/loja",
            "e guarda na memória como rodar a generic query",
            "gera os sqls certo então",
        ]
        .into_iter()
        .enumerate()
        {
            let at = t0 + i as i64 * 60_000;
            let c_ = cur.as_ref().map(|(w, t)| (w.as_str(), *t));
            let (rt, _) = route(&c, &cfg, &fs, msg, c_, at).unwrap();
            got.push(rt.ws.clone());
            cur = Some((rt.ws, at));
        }
        assert_eq!(got, ["pedidos"; 6]);
        // Sozinha, a pasta vai para loja: é o fio que a segura em pedidos.
        let (rt, _) = route(&c, &cfg, &fs, "leia as regras da pasta acme/loja", None, t0).unwrap();
        assert_eq!(rt.line(), "→ loja · por repo:acme/loja");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O caso de 17/12, em versão sintética: um link de um fio e «cria um card no mapear…». O «cria»
    /// é a única palavra em comum com um cartão («a ponte que cria cards»); antes, ela sozinha levava
    /// o pedido àquela frente, com o cartão e o repositório dela no contexto. Agora vai a «geral». Os
    /// pedaços do link também não contam.
    #[test]
    fn a_lone_word_or_a_link_does_not_pick_a_front() {
        let (cfg, c, _) = setup("palavra");
        std::fs::write(
            fronts::cards_dir(&cfg).join("dados.md"),
            "# Dados\n\nO roadmap e a ponte que cria cards no produto de cards.\n",
        )
        .unwrap();
        let fs = fronts::sync(&c, &cfg).unwrap();
        let now = time::now_ms();
        let r = |msg: &str| route(&c, &cfg, &fs, msg, None, now).unwrap().0;
        assert_eq!(
            r(
                "leia https://acme.slack.com/archives/C0LOJA42/p1765800000000100\ncria um card no \
               mapear para resolver esse problema, primeiro mapeia o problema"
            ),
            Route {
                ws: GERAL.into(),
                why: Why::General
            }
        );
        assert_eq!(r("olha https://acme.example/correios/cotacao").ws, GERAL);
        // O turno que foi parar em dados deixou lá o canal do link, numa rodada (peso 0,5): o canal
        // é o lugar, e uma menção dele não leva o próximo link do mesmo canal para dados. Repetido
        // (duas rodadas) ou no cartão, ele vota.
        let place = "canal:C0LOJA42";
        c.execute(
            "INSERT INTO ws_entity(ws, entity, weight) VALUES('dados', ?1, 0.5)",
            [place],
        )
        .unwrap();
        let mut cfg = cfg.clone();
        let ents: toml::Table = "[[padrao]]\ntipo = \"canal\"\nregex = 'https://acme.slack.com/archives/(C[A-Z0-9]+)'\ncanonico = '${1}'\nestabilidade = 0.22"
            .parse()
            .unwrap();
        cfg.extractor =
            crate::entities::Extractor::new(&ents, &[], std::path::Path::new("/h")).unwrap();
        let link = "leia https://acme.slack.com/archives/C0LOJA42/p1765800000000200 e cria um card";
        let (rt, _) = route(&c, &cfg, &fs, link, None, now).unwrap();
        assert_eq!(rt.ws, GERAL);
        c.execute(
            "UPDATE ws_entity SET weight = 1.0 WHERE entity = ?1",
            [place],
        )
        .unwrap();
        let (rt, _) = route(&c, &cfg, &fs, link, None, now).unwrap();
        assert_eq!(rt.line(), "→ dados · por canal:C0LOJA42");
        // Duas palavras do assunto ainda bastam.
        assert_eq!(r("o roadmap da ponte atrasou").ws, "dados");
        assert_eq!(r("a cotação dos correios atrasou").ws, "fretes");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A sequência de 17/12, sintética: um link caiu na frente errada, e o canal e o fio ficaram
    /// gravados como dela. Um ou dois turnos não bastam para o lugar decidir a frente; muitos turnos
    /// (um canal que é mesmo dela) bastam; e o `/mover` desfaz o que o turno errado ensinou.
    #[test]
    fn a_place_learned_in_a_wrong_turn_does_not_hold_the_subject() {
        let (mut cfg, c, _) = setup("lugar");
        let ents: toml::Table = "[[padrao]]\ntipo = \"canal\"\nregex = 'https://acme.slack.com/archives/(C[A-Z0-9]+)'\ncanonico = '${1}'\nestabilidade = 0.22\n[[padrao]]\ntipo = \"fio\"\nregex = 'https://acme.slack.com/archives/(C[A-Z0-9]+)/p([0-9]+)'\ncanonico = '${1}/p${2}'\nestabilidade = 0.0"
            .parse()
            .unwrap();
        cfg.extractor =
            crate::entities::Extractor::new(&ents, &[], std::path::Path::new("/h")).unwrap();
        let now = time::now_ms();
        let link = "https://acme.slack.com/archives/C0LOJA42/p1765800000000100";
        let turn = |i: i64, text: &str| {
            let r = crate::db::Round {
                id: format!("t{i}"),
                at: now - 1000 * i,
                ws: "pedidos".into(),
                origin: "leme",
                session: "s".into(),
                project: "leme".into(),
                src: format!("leme/pedidos#{i}"),
                text: text.into(),
            };
            crate::db::insert(&c, &r, &cfg.extractor.extract(text), &cfg.extractor).unwrap();
        };
        let ask = format!("leia {link} e cria um card");
        let go = || {
            let fs = fronts::sync(&c, &cfg).unwrap();
            route(&c, &cfg, &fs, &ask, None, now).unwrap().0
        };
        // Um turno errado, e o mesmo link volta no dia seguinte: não vai para «pedidos».
        turn(1, &format!("veja {link}\n\nok"));
        assert_eq!(go().ws, GERAL);
        turn(2, &format!("de novo {link}\n\nok"));
        assert_eq!(go().ws, GERAL);
        // O canal que é mesmo da frente (muitos turnos) continua valendo.
        turn(3, &format!("mais {link}\n\nok"));
        assert_eq!(go().ws, "pedidos");
    }

    /// O que troca de frente no meio do fio: o `@frente`, ou uma abertura de assunto novo no começo
    /// da mensagem (depois dela, o resto da ordem decide). Um assunto novo sem abertura, logo depois
    /// do turno, fica na frente atual: o cérebro de lá pode devolver `[rota: x]`, e o operador vê a
    /// linha da rota.
    #[test]
    fn only_a_strong_signal_leaves_the_thread() {
        let (cfg, c, fs) = setup("troca");
        let now = time::now_ms();
        let here = Some(("pedidos", now - 60_000));
        let r = |msg: &str| route(&c, &cfg, &fs, msg, here, now).unwrap().0;

        assert_eq!(r("@loja leia as regras").ws, "loja");
        assert_eq!(
            r("a cotação dos correios atrasou"),
            Route {
                ws: "pedidos".into(),
                why: Why::Sticky
            }
        );
        assert_eq!(
            r("Outro assunto: a cotação dos correios atrasou"),
            Route {
                ws: "fretes".into(),
                why: Why::Card
            }
        );
        assert_eq!(
            r("mudando de assunto, leia as regras da pasta acme/loja").line(),
            "→ loja · por repo:acme/loja"
        );
        // A abertura só vale no começo; no meio, é o fio.
        assert_eq!(
            r("isso era de outro assunto, mas e a tabela_pedidos?").why,
            Why::Sticky
        );
        // Abriu outro assunto sem nada que aponte uma frente: «geral».
        assert_eq!(r("nova demanda: bom dia").ws, GERAL);
        // Um assunto claramente novo depois de muito tempo troca, mesmo sem abertura.
        let old = Some(("pedidos", now - 2 * STICKY_MS));
        let (rt, _) = route(&c, &cfg, &fs, "leia as regras da pasta acme/loja", old, now).unwrap();
        assert_eq!(rt.ws, "loja");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
