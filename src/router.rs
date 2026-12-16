//! O roteador, sem token: `@frente` → voto das entidades → a frente atual há menos de 30 min →
//! margem de BM25 sobre os cartões → «geral» (`docs/desenho.md`).

use crate::Res;
use crate::config::Config;
use crate::fronts::{Front, GERAL, State, slug};
use crate::recall::fts_query;
use rusqlite::{Connection, params};

const STICKY_MS: i64 = 30 * 60_000;
/// No BM25 dos cartões, a primeira tem de valer tanto mais que a segunda.
const MARGIN: f64 = 1.5;
/// E valer algo sozinha: uma palavra que está em quase todos os cartões tem IDF quase zero, e só
/// o tamanho do cartão a desempataria.
const MIN_SCORE: f64 = 0.5;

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
    // 2. Voto das entidades: cada chave da mensagem que a frente tem vale o peso dela vezes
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
    // 3. A frente atual, se o último turno foi há pouco.
    if let Some((ws, at)) = current
        && now - at < STICKY_MS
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
    // 4. Margem de BM25 sobre os cartões.
    if let Some(q) = fts_query(text) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::{self, tests::config};
    use crate::time;

    #[test]
    fn routes_in_the_designed_order() {
        let cfg = config("router");
        let dir = fronts::cards_dir(&cfg);
        std::fs::write(
            dir.join("pedidos.md"),
            "# Pedidos\n\nA fila de pedidos duplica linhas na tabela_pedidos.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("fretes.md"),
            "# Fretes\n\nCotação de frete pelos correios, tabela_fretes.\n",
        )
        .unwrap();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let fs = fronts::sync(&c, &cfg).unwrap();
        let now = time::now_ms();
        let r = |msg: &str, cur: Option<(&str, i64)>| route(&c, &cfg, &fs, msg, cur, now).unwrap();

        let (rt, body) = r("@fretes e o prazo?", None);
        assert_eq!(
            (rt.ws.as_str(), rt.why.clone(), body.as_str()),
            ("fretes", Why::Explicit, "e o prazo?")
        );
        // A entidade vence a frente atual.
        let (rt, _) = r(
            "de novo linha duplicada na tabela_pedidos?",
            Some(("fretes", now - 60_000)),
        );
        assert_eq!(rt.line(), "→ pedidos · por tabela:tabela_pedidos");
        // Sem entidade, gruda na atual por 30 min.
        assert_eq!(
            r("continua", Some(("fretes", now - 60_000))).0.why,
            Why::Sticky
        );
        // Depois disso, o BM25 dos cartões decide se houver margem.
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
}
