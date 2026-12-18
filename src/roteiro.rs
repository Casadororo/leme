//! O roteiro: o código conduz a mensagem, e o modelo só preenche os passos.
//!
//! Antes, um cérebro (Sonnet, esforço baixo) decidia sozinho o que ler, quando parar e se uma coisa
//! existia, e as camadas de resumo entre ele e o dado perdiam informação sem avisar. Aqui o núcleo:
//!
//! 1. lê a intenção da mensagem (`intencao`), contra o estado da conversa (`Estado`);
//! 2. roda o procedimento dessa intenção, que busca nas fontes em ordem e sobe de nível sozinho
//!    (`encontrar`): «não achei» só sai com as fontes esgotadas, e diz onde procurou;
//! 3. entrega os achados, em dados, a uma chamada pequena de modelo sem ferramentas (`compor`), que
//!    devolve a resposta com os ids das fontes que usou; o núcleo confere os números contra os
//!    achados e escreve a linha de fontes (`conferir`).
//!
//! O que o modelo nunca decide: que terminou, que não existe, ou o que se lê.
//! Todo o protocolo, o cartão de ação e os níveis de `.claude/rules/seguranca.md` ficam como eram.
use crate::Res;
use crate::actions;
use crate::brain::{Event, TurnOut};
use crate::cards;
use crate::config::Config;
use crate::context;
use crate::db;
use crate::memory;
use crate::recall;
use crate::research;
use crate::worker::{self, Kind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// `LEME_ROTEIRO=0` volta ao cérebro livre.
pub fn ativo() -> bool {
    // Os testes do motor falam com o cérebro falso; os do roteiro chamam as peças direto.
    // O demo e os testes do app usam o `claude` falso (`LEME_CLAUDE`) pelo cérebro livre.
    let falso = cfg!(test) || std::env::var_os("LEME_CLAUDE").is_some();
    let padrao = if falso { "0" } else { "1" };
    std::env::var("LEME_ROTEIRO").unwrap_or_else(|_| padrao.into()) != "0"
}

/// Onde estão as sessões do Claude Code: `LEME_SESSOES`, ou `projects/` da conta. O benchmark a
/// aponta para uma cópia congelada.
pub fn sessions_root(cfg: &Config) -> PathBuf {
    std::env::var_os("LEME_SESSOES").map_or_else(|| cfg.claude_dir.join("projects"), PathBuf::from)
}

// ───────────────────────────── o estado da conversa ─────────────────────────────

/// O que o núcleo guarda da conversa de uma frente, no lugar dos turnos cortados: as coisas de que
/// se falou (com o id), as perguntas abertas, as decisões e os últimos resultados.
#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Estado {
    pub turnos: u32,
    pub entidades: Vec<Entidade>,
    pub abertas: Vec<String>,
    pub decisoes: Vec<String>,
    pub resultados: Vec<Resultado>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Entidade {
    /// `card`, `pr` ou `chamado`.
    pub tipo: String,
    pub id: String,
    pub rotulo: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Resultado {
    pub pergunta: String,
    pub resposta: String,
    pub fontes: Vec<String>,
}

const MAX_ENT: usize = 12;
const MAX_RES: usize = 4;

fn estado_path(cfg: &Config, ws: &str) -> PathBuf {
    let safe: String = ws
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    cfg.data_dir.join("roteiro").join(format!("{safe}.json"))
}

pub fn carregar(cfg: &Config, ws: &str) -> Estado {
    std::fs::read_to_string(estado_path(cfg, ws))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn guardar(cfg: &Config, ws: &str, e: &Estado) -> Res<()> {
    let p = estado_path(cfg, ws);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, serde_json::to_string(e)?)?;
    Ok(())
}

impl Estado {
    /// O estado em texto para o modelo: o que ele precisa para resolver «e o outro?».
    fn texto(&self) -> String {
        if self.turnos == 0 {
            return String::new();
        }
        let mut s = String::from("ESTADO DA CONVERSA (guardado pelo núcleo):\n");
        for e in &self.entidades {
            s += &format!("- {} {} ({})\n", e.tipo, e.id, e.rotulo);
        }
        for a in &self.abertas {
            s += &format!("- pergunta aberta: {a}\n");
        }
        for d in &self.decisoes {
            s += &format!("- decisão: {d}\n");
        }
        for r in &self.resultados {
            s += &format!(
                "- antes: «{}» → {}\n",
                context::cut(&r.pergunta, 160),
                context::cut(&r.resposta, 400)
            );
        }
        s
    }

    fn lembrar(&mut self, pergunta: &str, resposta: &str, fontes: &[String]) {
        self.turnos += 1;
        for e in entidades_de(&format!("{pergunta}\n{resposta}")) {
            self.entidades
                .retain(|x| !(x.tipo == e.tipo && x.id == e.id));
            self.entidades.push(e);
        }
        let n = self.entidades.len().saturating_sub(MAX_ENT);
        self.entidades.drain(..n);
        // Uma pergunta que a resposta não fechou fica aberta; a que fechou sai.
        self.abertas.retain(|a| a != pergunta);
        if resposta.contains("não achei") || resposta.contains("Não achei") {
            self.abertas.push(context::cut(pergunta, 200));
            let n = self.abertas.len().saturating_sub(4);
            self.abertas.drain(..n);
        }
        self.resultados.push(Resultado {
            pergunta: context::cut(pergunta, 300),
            resposta: context::cut(resposta, 600),
            fontes: fontes.to_vec(),
        });
        let n = self.resultados.len().saturating_sub(MAX_RES);
        self.resultados.drain(..n);
        if decide(pergunta) {
            self.decisoes.push(context::cut(pergunta, 200));
            let n = self.decisoes.len().saturating_sub(5);
            self.decisoes.drain(..n);
        }
    }
}

/// A mensagem do operador decide algo: «vamos de…», «fica assim», «decidi».
fn decide(msg: &str) -> bool {
    let m = norm(msg);
    [
        "vamos de ",
        "decidi",
        "fica assim",
        "pode ser o ",
        "escolho ",
    ]
    .iter()
    .any(|d| m.contains(d))
}

/// Números de card, de PR e de chamado do texto: «card 18072», «#18072», «PR 12», `…/pull/12`.
pub fn entidades_de(text: &str) -> Vec<Entidade> {
    let mut out = Vec::new();
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "()[],;:«»\"'".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| norm(words[j]));
        let digits: String = w
            .trim_start_matches('#')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if digits.len() < 2 {
            continue;
        }
        let tipo = match prev.as_deref() {
            Some("card" | "cards") => "card",
            Some("pr" | "pull") => "pr",
            Some("chamado" | "ticket") => "chamado",
            _ if w.starts_with('#') && digits.len() >= 4 => "card",
            _ if w.contains("/pull/") => "pr",
            _ => continue,
        };
        let e = Entidade {
            tipo: tipo.into(),
            id: digits.clone(),
            rotulo: context::cut(
                &words[i.saturating_sub(3)..(i + 4).min(words.len())].join(" "),
                60,
            ),
        };
        if !out.contains(&e) {
            out.push(e);
        }
    }
    // O fim de um link de PR: `…/pull/12`.
    for w in &words {
        if let Some((_, n)) = w.split_once("/pull/") {
            let id: String = n.chars().take_while(char::is_ascii_digit).collect();
            if !id.is_empty() && !out.iter().any(|e| e.tipo == "pr" && e.id == id) {
                out.push(Entidade {
                    tipo: "pr".into(),
                    id,
                    rotulo: context::cut(w, 60),
                });
            }
        }
    }
    out
}

// ───────────────────────────── a intenção ─────────────────────────────

#[derive(Debug, PartialEq, Clone)]
pub enum Intencao {
    /// Achar algo ou dar o estado dele: o tipo (`card`, `pr`, `fio`, `decisao`, `qualquer`).
    Achar(&'static str),
    /// Responder sobre código ou dados.
    Responder,
    /// Propor um card.
    Card,
    /// Trabalho longo: uma pesquisa no código que roda fora da conversa.
    Longo,
    Conversa,
    /// O que não cabe em nenhuma: o modo livre.
    Livre,
}

/// O que o roteiro não conduz fica com o cérebro livre, que continua inteiro: mandar mensagem, merge,
/// agenda, guardar na memória, começar um trabalho, o `/fundo` e a mensagem com imagem.
pub fn do_cerebro(msg: &str, deep: bool, com_imagem: bool) -> bool {
    let m = norm(msg);
    deep || com_imagem
        || tem(
            &m,
            &[
                "slack",
                "merge",
                "mergeia",
                "agenda",
                "agende",
                "lembra que",
                "guarda ",
                "guarde ",
                "anota ",
                "anote ",
                "comeca um trabalho",
                "comece um trabalho",
                "abre um pr",
                "manda uma mensagem",
                "mande uma mensagem",
                "envia ",
                "envie ",
                "avisa ",
            ],
        )
}

/// Um turno que o cérebro livre respondeu também entra no estado, para o seguimento resolver.
pub fn lembrar_externo(cfg: &Config, ws: &str, pergunta: &str, resposta: &str) {
    let mut e = carregar(cfg, ws);
    e.lembrar(pergunta, resposta, &[]);
    let _ = guardar(cfg, ws, &e);
}

pub fn norm(s: &str) -> String {
    s.to_lowercase().chars().map(recall::unaccent).collect()
}

fn tem(m: &str, termos: &[&str]) -> bool {
    termos.iter().any(|t| m.contains(t))
}

/// A intenção de uma mensagem, só por regras: nenhuma chamada de modelo no caminho. Um seguimento
/// curto («e o outro?») herda a intenção do turno de antes, pelo estado.
pub fn intencao(msg: &str, estado: &Estado) -> Intencao {
    let m = norm(msg);
    let palavras = m.split_whitespace().count();
    let achar = tem(
        &m,
        &[
            "encontr",
            "acha ",
            "ache ",
            "achar",
            "procur",
            "busca",
            "estado d",
            "estado da",
            "status",
            "como esta",
            "em que pe",
            "onde esta",
            "qual o estado",
            "me fale o estado",
            "andamento",
        ],
    );
    let tipo = if tem(&m, &["card", "cartao", "tarefa no"]) {
        "card"
    } else if tem(&m, &[" pr ", "pull request", " pr?", " pr."]) || m.starts_with("pr ") {
        "pr"
    } else if tem(&m, &["conversa", "sessao", " fio ", "falamos"]) {
        "fio"
    } else if tem(&m, &["decis", "decidimos"]) {
        "decisao"
    } else {
        "qualquer"
    };
    let cria_card = tem(&m, &["card"])
        && tem(
            &m,
            &[
                "cria ", "crie ", "criar ", "abre ", "abra ", "abrir ", "monta ", "monte ",
                "montar ", "propoe", "propor ", "propon", "escreve ", "escreva ",
            ],
        );
    if cria_card {
        return Intencao::Card;
    }
    if achar && tipo != "qualquer" {
        return Intencao::Achar(tipo);
    }
    if tem(
        &m,
        &[
            "analisa",
            "analise ",
            "investiga",
            "investigue",
            "causa raiz",
            "mapeia",
            "mapeie",
            "refator",
            "implementa ",
            "implemente ",
            "pesquisa ",
            "pesquise ",
        ],
    ) {
        return Intencao::Longo;
    }
    // Seguimento curto: herda o tipo do que se estava procurando.
    let segue = palavras <= 8
        && estado.turnos > 0
        && tem(
            &m,
            &[
                "e o outro",
                "e a outra",
                "e esse",
                "e essa",
                "e ele",
                "e ela",
                "e o ",
                "e a ",
                "aquele",
                "aquela",
                "o mesmo",
                "isso",
                "desse",
                "dele",
                "dela",
            ],
        );
    if segue {
        return if achar {
            Intencao::Achar(tipo)
        } else {
            Intencao::Responder
        };
    }
    if achar {
        return Intencao::Achar("qualquer");
    }
    if palavras <= 4 && !m.contains('?') {
        return Intencao::Conversa;
    }
    if m.contains('?')
        || tem(
            &m,
            &[
                "sql", "consulta", "query", "codigo", "funcao", "arquivo", "tabela", "endpoint",
                "como ", "por que", "porque", "qual ", "quais ", "quanto", "onde ", "explica",
                "explique", "o que ",
            ],
        )
    {
        return Intencao::Responder;
    }
    Intencao::Livre
}

// ───────────────────────────── as fontes ─────────────────────────────

/// Um achado de uma fonte. `ids` são os números e links que ele traz: o que a resposta pode citar.
#[derive(Clone, Debug)]
pub struct Achado {
    pub n: usize,
    pub fonte: &'static str,
    pub texto: String,
    pub ids: Vec<String>,
}

#[derive(Default, Debug)]
pub struct Cobertura {
    pub achados: Vec<Achado>,
    pub cobertas: Vec<String>,
    /// As fontes que não alcançaram, com o motivo.
    pub faltaram: Vec<String>,
    pub rodadas: u32,
    pub cost: f64,
    pub memos: Vec<memory::Memo>,
    /// O leitor de cards leu texto de outras pessoas.
    pub terceiros: bool,
}

const STOP: &[&str] = &[
    "para",
    "pelo",
    "pela",
    "pelos",
    "pelas",
    "como",
    "esta",
    "esse",
    "essa",
    "isso",
    "aquele",
    "nosso",
    "nossa",
    "temos",
    "tenho",
    "tinha",
    "sobre",
    "entre",
    "quando",
    "onde",
    "qual",
    "quais",
    "encontre",
    "encontra",
    "acha",
    "ache",
    "achar",
    "procure",
    "procura",
    "busque",
    "busca",
    "fale",
    "falar",
    "estado",
    "status",
    "andamento",
    "implementando",
    "implementar",
    "mensagem",
    "quero",
    "preciso",
    "pode",
    "poderia",
    "favor",
    "algum",
    "alguma",
    "umas",
    "uns",
    "mais",
    "muito",
    "ainda",
    "est",
    "que",
    "uma",
    "dos",
    "das",
    "nos",
    "nas",
    "com",
    "por",
    "dele",
    "dela",
    "essa",
    "esses",
    "card",
    "cards",
    "cartao",
    "ele",
    "ela",
    "tem",
    "ter",
    "foi",
    "fazer",
    "feito",
    "outro",
    "outra",
];

/// As palavras que importam da mensagem, as mais raras (longas) primeiro, sem repetir.
pub fn palavras(msg: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for w in norm(msg).split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() >= 4 && !STOP.contains(&w) && !v.iter().any(|x| x == w) {
            v.push(w.to_string());
        }
    }
    let mut by_len = v.clone();
    by_len.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    // Ordem de uso: a mais longa vira o centro; o resto vem na ordem em que o operador disse.
    let mut out = vec![];
    for w in by_len.iter().take(6) {
        out.push(w.clone());
    }
    out
}

/// As buscas, da mais precisa à mais larga: tudo junto, os três mais longos, e cada um dos três.
pub fn variantes(words: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    if words.len() > 1 {
        v.push(words.join(" "));
    }
    if words.len() > 3 {
        v.push(words[..3].join(" "));
    }
    for w in words.iter().take(3) {
        v.push(w.clone());
    }
    v.dedup();
    v
}

fn ids_de(text: &str) -> Vec<String> {
    let mut ids: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '/' && c != ':' && c != '.' && c != '-')
        .filter(|w| {
            w.starts_with("http")
                || (w.len() >= 4 && w.len() <= 6 && w.chars().all(|c| c.is_ascii_digit()))
        })
        .map(|w| w.trim_end_matches('.').to_string())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// A memória: os fatos que o operador mandou guardar e as rodadas que casam. Em dados, com ids.
fn memoria(cfg: &Config, q: &str, cob: &mut Cobertura, em_dia: &mut Vec<Achado>) {
    let Ok(c) = db::open_ro(&cfg.db_path()) else {
        cob.faltaram.push("memória: banco indisponível".into());
        return;
    };
    let kept = recall::kept(&c, q, 3).unwrap_or_default();
    let hits = recall::recall(&c, cfg, q, 6, cfg.rank, false).unwrap_or_default();
    cob.cobertas.push("memória".into());
    cob.memos
        .extend(memory::facts_used(kept.iter().map(|(f, _)| &f.id)));
    cob.memos.extend(memory::hits(&hits));
    if !kept.is_empty() {
        em_dia.push(Achado {
            n: 0,
            fonte: "memória",
            ids: ids_de(&recall::kept_text(cfg, &kept)),
            texto: context::cut(&recall::kept_text(cfg, &kept), 1200),
        });
    }
    for h in hits {
        em_dia.push(Achado {
            n: 0,
            fonte: "memória",
            ids: ids_de(&h.snippet),
            texto: format!("[{} · {}] {}", h.origin, h.src, h.snippet),
        });
    }
}

/// As sessões do Claude Code: as linhas que trazem todas as palavras da busca (ou a mais rara, se
/// nenhuma traz todas), de arquivos dos últimos 30 dias. Sem modelo.
fn sessoes(cfg: &Config, words: &[String], cob: &mut Cobertura, out: &mut Vec<Achado>) {
    let root = sessions_root(cfg);
    if !root.is_dir() {
        cob.faltaram
            .push(format!("sessões: {} não existe", root.display()));
        return;
    }
    let mut files = Vec::new();
    collect(&root, &mut files, 0);
    let limite = std::time::SystemTime::now() - Duration::from_secs(30 * 86_400);
    files.retain(|(_, t)| *t >= limite);
    files.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    let need: Vec<&str> = words.iter().take(3).map(String::as_str).collect();
    if need.is_empty() {
        return;
    }
    let mut got: Vec<(usize, String, String)> = Vec::new();
    for (p, _) in files.iter().take(400) {
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        for line in text.lines() {
            let l = norm(line);
            let hit = need.iter().filter(|w| l.contains(**w)).count();
            if hit >= need.len().min(2) && line.len() < 400_000 {
                let at = need.iter().filter_map(|w| l.find(w)).min().unwrap_or(0);
                let from = (0..=at.saturating_sub(300))
                    .rev()
                    .find(|i| line.is_char_boundary(*i))
                    .unwrap_or(0);
                let to = (at + 700).min(line.len());
                let to = (to..=line.len())
                    .find(|i| line.is_char_boundary(*i))
                    .unwrap_or(line.len());
                got.push((hit, p.display().to_string(), line[from..to].to_string()));
            }
        }
        if got.len() > 60 {
            break;
        }
    }
    cob.cobertas.push("sessões".into());
    got.sort_by_key(|g| std::cmp::Reverse(g.0));
    for (_, file, snip) in got.into_iter().take(5) {
        let nome = Path::new(&file)
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        out.push(Achado {
            n: 0,
            fonte: "sessões",
            ids: ids_de(&snip),
            texto: format!("[sessão {nome}] {}", snip.replace("\\n", " ")),
        });
    }
}

fn collect(dir: &Path, out: &mut Vec<(PathBuf, std::time::SystemTime)>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out, depth + 1);
        } else if p.extension().is_some_and(|x| x == "jsonl")
            && let Ok(t) = e.metadata().and_then(|m| m.modified())
        {
            out.push((p, t));
        }
    }
}

/// O `gh`: PRs de cada repositório do `repos.toml` cujo título ou corpo casa com a busca.
fn github(cfg: &Config, q: &str, cob: &mut Cobertura, out: &mut Vec<Achado>) {
    if cfg.repos.is_empty() {
        cob.faltaram
            .push("GitHub: nenhum repositório no repos.toml".into());
        return;
    }
    let mut ok = false;
    for (name, _) in cfg.repos.iter().take(6) {
        let r = std::process::Command::new("gh")
            .args([
                "pr", "list", "-R", name, "--state", "all", "--limit", "5", "--search", q,
            ])
            .args(["--json", "number,title,state,url"])
            .output();
        match r {
            Ok(o) if o.status.success() => {
                ok = true;
                let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_default();
                for pr in v.as_array().into_iter().flatten() {
                    out.push(Achado {
                        n: 0,
                        fonte: "GitHub",
                        ids: vec![
                            pr["url"].as_str().unwrap_or_default().into(),
                            pr["number"].to_string(),
                        ],
                        texto: format!(
                            "[PR {name}#{} {}] {}",
                            pr["number"],
                            pr["state"].as_str().unwrap_or("?"),
                            pr["title"].as_str().unwrap_or_default()
                        ),
                    });
                }
            }
            _ => cob
                .faltaram
                .push(format!("GitHub {name}: o gh não respondeu")),
        }
    }
    if ok {
        cob.cobertas.push("GitHub".into());
    }
}

/// As ferramentas de busca do conector de cards, a partir do prefixo da ferramenta `ler` do
/// `cards.toml` (`mcp__<conector>__get_card` → `my_activity` e `list_tag_cards` do mesmo conector),
/// mais as de leitura que o `cards.toml` já lista. `busca` no `cards.toml` troca a dedução.
fn ferramentas_cards(cfg: &Config) -> Vec<String> {
    let mut t: Vec<String> = cards::reading(cfg).iter().map(|s| s.to_string()).collect();
    if let Some((pre, _)) = cfg.cards.read.rsplit_once("__") {
        for n in ["my_activity", "list_tag_cards"] {
            let f = format!("{pre}__{n}");
            if !t.contains(&f) {
                t.push(f);
            }
        }
    }
    t
}

/// O leitor de cards, num pedido tipado: as buscas por texto, na ordem, e só depois o card.
fn cards_busca(cfg: &Config, qs: &[String], cob: &mut Cobertura, out: &mut Vec<Achado>) {
    if !cards::enabled(cfg) && cfg.cards.read.is_empty() {
        cob.faltaram
            .push("cards: o cards.toml não tem conector".into());
        return;
    }
    let tools = ferramentas_cards(cfg);
    let lista = qs
        .iter()
        .enumerate()
        .map(|(i, q)| format!("{}. q=\"{q}\"", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Você só lê cards; nunca cria, muda, comenta, move nem assume. Procure o card pelo texto, \
         nesta ordem, parando na primeira busca que devolver algum card:\n{lista}\n\
         Para cada busca, chame a ferramenta de atividade (my_activity) com esse q e, se vier vazio, a \
         de cards por tag (list_tag_cards) com o mesmo q. Achou: chame a de ler um card (get_card) nos \
         até 3 melhores. Devolva, de cada card: número, título, quadro, coluna, quem está com ele, o \
         estado, o link e um resumo do corpo e dos comentários. Só o que as ferramentas devolveram; \
         não invente nenhum número. Nenhuma busca achou: responda só NENHUM."
    );
    let kind = Kind {
        model: "haiku",
        effort: "low",
        cap_usd: 0.5,
        deadline: Duration::from_secs(150),
        task: None,
        connector: "de cards",
    };
    match worker::run(cfg, &kind, &prompt, &json!({"ferramentas": tools})) {
        Ok(o) => {
            cob.cost += o.cost;
            cob.terceiros = true;
            if let Some(e) = o.error.filter(|_| o.text.trim().is_empty()) {
                cob.faltaram.push(format!("cards: {e}"));
                return;
            }
            cob.cobertas.push("cards".into());
            let reais = o.results.join("\n");
            let texto = o.text.trim();
            if texto.is_empty() || texto.starts_with("NENHUM") {
                return;
            }
            // Um número que o leitor cita e nenhuma ferramenta devolveu não passa como achado.
            let mut texto = texto.to_string();
            for id in ids_de(&texto).iter().filter(|i| !i.starts_with("http")) {
                if !reais.contains(id.as_str()) {
                    texto = texto.replace(
                        id.as_str(),
                        &format!("{id} (não veio de nenhuma ferramenta)"),
                    );
                }
            }
            out.push(Achado {
                n: 0,
                fonte: "cards",
                ids: ids_de(&reais),
                texto: format!("{}\n{}", cards::THIRD_PARTY, context::cut(&texto, 5000)),
            });
        }
        Err(e) => cob.faltaram.push(format!("cards: {e}")),
    }
}

/// Achou o que o tipo pede? Um card pede um número de card ou um link; os outros, qualquer achado
/// que não seja só memória solta.
fn suficiente(tipo: &str, a: &[Achado]) -> bool {
    match tipo {
        "card" => a.iter().any(|x| {
            x.fonte == "cards" || (!x.ids.is_empty() && x.texto.to_lowercase().contains("card"))
        }),
        "pr" => a.iter().any(|x| x.fonte == "GitHub"),
        "fio" => a
            .iter()
            .any(|x| x.fonte == "sessões" || x.fonte == "memória"),
        _ => !a.is_empty(),
    }
}

/// `encontrar(tipo, q)`: as fontes em ordem, subindo de nível sozinho. Rodada 1: as palavras da
/// mensagem; sem achado suficiente, rodada 2: um modelo pequeno reescreve a busca (sinônimos, a
/// outra grafia) e as fontes rodam de novo. A memória, as sessões e o GitHub são locais e rodam ao
/// lado do leitor de cards.
pub fn encontrar(
    cfg: &Config,
    tipo: &str,
    msg: &str,
    estado: &Estado,
    on: &mut dyn FnMut(Event),
    stop: &AtomicBool,
) -> Cobertura {
    let mut cob = Cobertura::default();
    let mut words = palavras(msg);
    // «e o outro?»: sem palavras próprias, a busca é a da pergunta de antes.
    if words.is_empty()
        && let Some(r) = estado.resultados.last()
    {
        words = palavras(&r.pergunta);
    }
    let mut achados: Vec<Achado> = Vec::new();
    for rodada in 1..=2u32 {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        cob.rodadas = rodada;
        let qs = variantes(&words);
        let q_all = qs.first().cloned().unwrap_or_default();
        on(Event::Tool("mcp__leme__recall", &json!({"texto": q_all})));
        let (mut local, mut cards_out) = (Vec::new(), Vec::new());
        let mut cob_cards = Cobertura::default();
        std::thread::scope(|s| {
            let h = (tipo != "pr" && tipo != "decisao").then(|| {
                let (cob_cards, cards_out, qs) = (&mut cob_cards, &mut cards_out, &qs);
                s.spawn(move || cards_busca(cfg, qs, cob_cards, cards_out))
            });
            if h.is_some() {
                on(Event::Tool(
                    "mcp__leme__ler_cards",
                    &json!({"pedido": q_all}),
                ));
            }
            memoria(
                cfg,
                &qs.last().cloned().unwrap_or_default().max(q_all.clone()),
                &mut cob,
                &mut local,
            );
            // A busca larga na memória, e a precisa também.
            if qs.len() > 1 {
                memoria(cfg, &q_all, &mut cob, &mut local);
            }
            on(Event::Tool("Grep", &json!({"pattern": q_all})));
            sessoes(cfg, &words, &mut cob, &mut local);
            if tipo != "card" || rodada == 2 {
                on(Event::Tool(
                    "Bash",
                    &json!({"command": format!("gh pr list --search {q_all}")}),
                ));
                github(cfg, &q_all, &mut cob, &mut local);
            }
            if let Some(h) = h {
                let _ = h.join();
            }
        });
        cob.cost += cob_cards.cost;
        cob.terceiros |= cob_cards.terceiros;
        cob.cobertas.extend(cob_cards.cobertas);
        cob.faltaram.extend(cob_cards.faltaram);
        achados.extend(cards_out);
        achados.extend(local);
        if suficiente(tipo, &achados) || rodada == 2 {
            break;
        }
        // Sobe de nível: um modelo pequeno reescreve a busca com outras palavras.
        match reescrever(cfg, msg) {
            Ok((novas, custo)) => {
                cob.cost += custo;
                if novas.is_empty() {
                    break;
                }
                words = novas;
            }
            Err(e) => {
                cob.faltaram.push(format!("reescrita da busca: {e}"));
                break;
            }
        }
    }
    cob.cobertas.sort();
    cob.cobertas.dedup();
    // Cada achado ganha o número pelo qual a resposta o cita.
    for (i, a) in achados.iter_mut().enumerate() {
        a.n = i + 1;
    }
    cob.achados = achados;
    cob
}

/// Palavras novas para a mesma busca: sinônimos e a outra grafia («relatórios» → «reports»).
fn reescrever(cfg: &Config, msg: &str) -> Res<(Vec<String>, f64)> {
    let prompt = format!(
        "Uma busca por texto num quadro de cards, nas conversas e no GitHub não achou nada com as \
         palavras da mensagem abaixo. Escreva 4 palavras ou nomes curtos, em minúsculas, que o \
         título ou o corpo do que ele procura provavelmente tem (sinônimos, o termo em inglês, a \
         sigla, o nome do sistema), diferentes das que a mensagem já usa. Responda só as palavras, \
         separadas por espaço.\n\nMensagem: {msg}"
    );
    let (text, cost) = modelo(cfg, "haiku", "low", &prompt, 0.05, 40)?;
    let v: Vec<String> = norm(&text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .take(4)
        .map(String::from)
        .collect();
    Ok((v, cost))
}

/// Uma chamada de modelo pequena e sem ferramentas: o `claude -p` da conta, na pasta de dados.
fn modelo(
    cfg: &Config,
    model: &str,
    effort: &str,
    prompt: &str,
    cap: f64,
    secs: u64,
) -> Res<(String, f64)> {
    let kind = Kind {
        model,
        effort,
        cap_usd: cap,
        deadline: Duration::from_secs(secs),
        task: None,
        connector: "",
    };
    let o = worker::run(cfg, &kind, prompt, &json!({"ferramentas": []}))?;
    if o.text.trim().is_empty() {
        // Vazio nunca é resposta: o motivo vai adiante, e o procedimento decide o que fazer.
        let motivo = o.error.clone().unwrap_or_else(|| {
            if o.capped {
                format!("passou do teto de US$ {cap}")
            } else if o.stopped {
                "parado".into()
            } else {
                "sem texto".into()
            }
        });
        uso(cfg, model, o.cost);
        return Err(format!("o modelo {model} não respondeu: {motivo}").into());
    }
    uso(cfg, model, o.cost);
    let _ = std::fs::write(cfg.data_dir.join("roteiro/ultima.txt"), &o.text);
    Ok((o.text, o.cost))
}

/// Uma linha por chamada em `<LEME_DATA>/roteiro/chamadas.jsonl` (o benchmark mede o custo de fora,
/// pelas sessões do Claude Code; isto é só para quem lê o log).
fn uso(cfg: &Config, model: &str, cost: f64) {
    use std::io::Write;
    let p = cfg.data_dir.join("roteiro");
    let _ = std::fs::create_dir_all(&p);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p.join("chamadas.jsonl"))
    {
        let _ = writeln!(
            f,
            "{}",
            json!({"at": crate::time::now_ms(), "modelo": model, "usd": cost})
        );
    }
}

// ───────────────────────────── a resposta ─────────────────────────────

const PERSONA: &str = "Você é o leme: um assistente de trabalho que fala com o operador, em português do \
Brasil. Responda curto e direto: de 1 a 3 frases, sem títulos, sem listas (só com pedido de \
relatório), sem «Resposta direta», sem contar o que procurou. Use só os ACHADOS abaixo; cada afirmação \
sobre card, PR, conversa ou dado precisa de um achado que a sustente, e você diz quais pelos números \
dos achados em \"usou\". O que você lembra sem achado vai em \"lembranca\" e sai marcado como não \
conferido. Nunca invente número, nome, SQL nem link. Se os achados não respondem, diga o que falta \
em \"falta\" (uma frase) em vez de chutar.";

#[derive(Deserialize, Default, Debug)]
pub struct Composto {
    #[serde(default)]
    resposta: String,
    #[serde(default)]
    usou: Vec<usize>,
    #[serde(default)]
    lembranca: String,
    #[serde(default)]
    falta: String,
}

fn json_de(text: &str) -> Option<Composto> {
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str(text.get(a..=b)?).ok()
}

/// O texto dos achados que vai ao modelo: um bloco por achado, com o número.
fn achados_texto(cob: &Cobertura) -> String {
    let mut s = String::new();
    for a in &cob.achados {
        s += &format!("ACHADO {} (fonte: {})\n{}\n\n", a.n, a.fonte, a.texto);
    }
    s += &format!(
        "COBERTURA: procurei em {}",
        if cob.cobertas.is_empty() {
            "nada".into()
        } else {
            cob.cobertas.join(", ")
        }
    );
    if !cob.faltaram.is_empty() {
        s += &format!("; não alcancei: {}", cob.faltaram.join("; "));
    }
    s
}

/// A chamada que redige: modelo e esforço vêm do procedimento, não do operador.
fn compor(
    cfg: &Config,
    modelo_: (&str, &str),
    instrucao: &str,
    msg: &str,
    estado: &Estado,
    evid: &str,
) -> Res<(Composto, f64)> {
    let prompt = format!(
        "{PERSONA}\n\n{instrucao}\n\n{}\n{evid}\n\nMENSAGEM DO OPERADOR: {msg}\n\n\
         Responda SOMENTE um JSON: {{\"resposta\": \"…\", \"usou\": [números dos achados], \
         \"lembranca\": \"o que disse sem achado, ou vazio\", \"falta\": \"o que impede de responder, \
         ou vazio\"}}",
        estado.texto()
    );
    let (text, cost) = modelo(cfg, modelo_.0, modelo_.1, &prompt, 0.8, 240)?;
    match json_de(&text) {
        Some(c) => Ok((c, cost)),
        // O modelo respondeu em prosa: a prosa é a resposta, e nada conta como fonte.
        None => Ok((
            Composto {
                resposta: text,
                ..Composto::default()
            },
            cost,
        )),
    }
}

/// Tira o que a conta do operador força (o estilo «Resposta direta», títulos em negrito).
pub fn limpar(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.retain(|l| {
        let t = l.trim().trim_matches('*').trim().to_lowercase();
        !matches!(
            t.as_str(),
            "resposta direta" | "o que encontrei" | "próximo passo" | "proximo passo"
        )
    });
    lines.join("\n").trim().to_string()
}

/// Confere a resposta contra os achados e escreve a linha de fontes. Número de card ou de PR que
/// nenhum achado traz vira «não conferido».
pub fn conferir(c: &Composto, cob: &Cobertura, estado: &Estado) -> (String, Vec<String>) {
    let mut fontes: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for n in &c.usou {
        if let Some(a) = cob.achados.iter().find(|a| a.n == *n) {
            let f = a.fonte.to_string();
            if !fontes.contains(&f) {
                fontes.push(f);
            }
            ids.extend(a.ids.iter().cloned());
        }
    }
    for e in &estado.entidades {
        ids.push(e.id.clone());
    }
    let mut texto = limpar(&c.resposta);
    let sem_fonte: Vec<String> = ids_de(&texto)
        .into_iter()
        .filter(|i| !i.starts_with("http") && !ids.iter().any(|x| x.contains(i.as_str())))
        .collect();
    if !sem_fonte.is_empty() {
        texto += &format!(
            "\n\n(não conferi {} em nenhuma fonte desta busca: tome como lembrança)",
            sem_fonte.join(", ")
        );
    }
    if !c.lembranca.trim().is_empty() {
        texto += &format!("\n\nLembrança, não conferida: {}", c.lembranca.trim());
    }
    if !fontes.is_empty() {
        texto += &format!("\n\nFontes: {}", fontes.join(", "));
    }
    (texto, fontes)
}

/// O «não achei» do código: só depois do procedimento esgotado, dizendo onde procurou.
fn nao_achei(cob: &Cobertura, o_que: &str) -> String {
    let onde = if cob.cobertas.is_empty() {
        "em nenhuma fonte".to_string()
    } else {
        cob.cobertas.join(", ")
    };
    let mut s = format!(
        "Não achei {o_que}. Procurei em {onde}, em {} rodada(s) de busca",
        cob.rodadas.max(1)
    );
    if !cob.faltaram.is_empty() {
        s += &format!("; não consegui alcançar: {}", cob.faltaram.join("; "));
    }
    s + ". Se você me passar o número ou o link, leio na hora."
}

// ───────────────────────────── o turno ─────────────────────────────

/// O que o núcleo entrega a um turno do roteiro.
pub struct Turno<'a> {
    pub cfg: &'a Config,
    pub ws: &'a str,
    pub body: &'a str,
    pub file: &'a Path,
    pub stop: &'a AtomicBool,
}

/// Roda o turno inteiro: a intenção, o procedimento, a conferência. Devolve o mesmo `TurnOut` do
/// cérebro, então o resto do motor (a linha do fim, o log, a rodada) não muda.
pub fn turno(t: &Turno, on: &mut dyn FnMut(Event)) -> Res<TurnOut> {
    let (cfg, t0) = (t.cfg, Instant::now());
    let mut estado = carregar(cfg, t.ws);
    let quer = intencao(t.body, &estado);
    let mut cost = 0.0;
    let mut cob = Cobertura::default();
    let mut tools: Vec<String> = Vec::new();
    let mut said: Vec<String> = Vec::new();
    let mut model = String::from("sonnet");
    // Cada passo que o núcleo dá vira uma linha do pensamento na hora, e entra na conta do fim.
    let mut tap = |e: Event| {
        if let Event::Tool(n, i) = &e {
            tools.push(crate::chat::key(n, i));
            said.push(crate::chat::said(n, i));
        }
        on(e);
    };

    let texto = match quer {
        Intencao::Conversa => {
            let (c, k) = compor(
                cfg,
                ("haiku", "low"),
                "Conversa curta: responda no tom, sem inventar fatos.",
                t.body,
                &estado,
                "",
            )?;
            cost += k;
            model = "haiku".into();
            limpar(&c.resposta)
        }
        Intencao::Achar(tipo) => {
            cob = encontrar(cfg, tipo, t.body, &estado, &mut tap, t.stop);
            cost += cob.cost;
            if cob.terceiros {
                let _ = actions::contaminate_at(t.file);
            }
            let _ = memory::used_at(t.file, &cob.memos);
            if !suficiente(tipo, &cob.achados) {
                nao_achei(&cob, &format!("{} pelo que você descreveu", rotulo(tipo)))
            } else {
                let (c, k) = compor(
                    cfg,
                    ("sonnet", "medium"),
                    "O operador pediu para achar algo e dar o estado dele. Diga o que é, onde está \
                     (quadro e coluna, ou o estado do PR), com o número e o link, e o que falta, usando só os achados.",
                    t.body,
                    &estado,
                    &achados_texto(&cob),
                )?;
                cost += k;
                let (txt, fontes) = conferir(&c, &cob, &estado);
                estado.lembrar(t.body, &txt, &fontes);
                txt
            }
        }
        Intencao::Responder | Intencao::Livre => {
            cob = encontrar(cfg, "qualquer", t.body, &estado, &mut tap, t.stop);
            cost += cob.cost;
            let _ = memory::used_at(t.file, &cob.memos);
            let mut extra = String::new();
            let mut evid = achados_texto(&cob);
            let mut resposta = None;
            for passo in 0..2 {
                let (c, k) = compor(
                    cfg,
                    if matches!(quer, Intencao::Livre) || passo > 0 {
                        ("opus", "medium")
                    } else {
                        ("sonnet", "medium")
                    },
                    "Responda a pergunta usando só os achados. Se ela pede código, consulta ou dado que os achados não trazem, deixe a resposta vazia e diga em \"falta\" exatamente o que precisa ser lido no código.",
                    t.body,
                    &estado,
                    &format!("{evid}{extra}"),
                )?;
                cost += k;
                model = if passo > 0 { "opus".into() } else { model };
                if c.falta.trim().is_empty() || !c.resposta.trim().is_empty() && passo > 0 {
                    resposta = Some(c);
                    break;
                }
                if passo == 1 {
                    resposta = Some(c);
                    break;
                }
                // Sobe de nível: o que falta se lê no código, num trabalhador de pesquisa, e a
                // resposta é refeita com o que ele trouxe.
                let (pergunta, nome) = (format!("{}\n\n{}", t.body, c.falta), "aprofundar");
                let in_ = json!({"pergunta": pergunta});
                tap(Event::Tool(&format!("mcp__leme__{nome}"), &in_));
                match research::ask(cfg, &pergunta, &[], false, None) {
                    Ok((txt, step)) => {
                        cost += step["cost"].as_f64().unwrap_or(0.0);
                        let _ = actions::push_at(t.file, "passos", &step);
                        if step["terceiros"] == true || step["web"] == true {
                            let _ = actions::contaminate_at(t.file);
                        }
                        let n = cob.achados.len() + 1;
                        cob.achados.push(Achado {
                            n,
                            fonte: "código",
                            ids: ids_de(&txt),
                            texto: context::cut(&txt, 6000),
                        });
                        extra = format!(
                            "\n\nACHADO {n} (fonte: código)\n{}",
                            context::cut(&txt, 6000)
                        );
                        cob.cobertas.push("código".into());
                        evid = achados_texto(&cob);
                    }
                    Err(e) => {
                        cob.faltaram.push(format!("código: {e}"));
                        resposta = Some(c);
                        break;
                    }
                }
            }
            let c = resposta.unwrap_or_default();
            if c.resposta.trim().is_empty() {
                nao_achei(&cob, "o que você pediu")
            } else {
                let (txt, fontes) = conferir(&c, &cob, &estado);
                estado.lembrar(t.body, &txt, &fontes);
                txt
            }
        }
        Intencao::Longo => {
            let in_ = json!({"pergunta": t.body});
            tap(Event::Tool("mcp__leme__aprofundar", &in_));
            let turn = actions::read_at(t.file).unwrap_or_default();
            research::start(cfg, t.body, None, &[], false, &turn)?;
            let r = "Comecei a pesquisa no código; ela roda no painel e o resultado chega numa próxima mensagem desta frente.".to_string();
            estado.lembrar(t.body, &r, &[]);
            r
        }
        Intencao::Card => card(t, &mut estado, &mut cost, &mut cob, &mut tap, &mut model)?,
    };
    if matches!(quer, Intencao::Conversa) {
        estado.turnos += 1;
    }
    let _ = guardar(cfg, t.ws, &estado);
    tap(Event::Text(&texto));
    Ok(TurnOut {
        text: texto,
        tools,
        said,
        cost,
        total: cost,
        secs: t0.elapsed().as_secs_f64(),
        models: vec![model],
        ..TurnOut::default()
    })
}

fn rotulo(tipo: &str) -> &'static str {
    match tipo {
        "card" => "o card",
        "pr" => "o PR",
        "fio" => "a conversa",
        "decisao" => "a decisão",
        _ => "isso",
    }
}

/// O card completo: o problema mapeado no código (a causa raiz), o quadro escolhido pelos quadros
/// de agora e pela memória, e o texto escrito com o que foi achado. Sai como cartão + Enter.
fn card(
    t: &Turno,
    estado: &mut Estado,
    cost: &mut f64,
    cob: &mut Cobertura,
    tap: &mut dyn FnMut(Event),
    model: &mut String,
) -> Res<String> {
    let cfg = t.cfg;
    if !cards::enabled(cfg) {
        return Ok("Não consigo propor card: o cards.toml não tem o conector de criar.".into());
    }
    *cob = encontrar(cfg, "fio", t.body, estado, tap, t.stop);
    *cost += cob.cost;
    let _ = memory::used_at(t.file, &cob.memos);
    // Mapear antes de propor: com sinal de código ou de erro, a causa raiz se acha no repositório.
    let m = norm(t.body);
    let mut mapa = String::new();
    if tem(
        &m,
        &[
            "erro",
            "bug",
            "problema",
            "nao funciona",
            "lent",
            "tela",
            "falha",
            "quebr",
            "api",
            "portal",
        ],
    ) {
        let pergunta = format!(
            "Ache a causa raiz do problema abaixo no código (o arquivo, a função e por que acontece), ou, se for uma funcionalidade, o ponto exato do código onde ela entra. Cite arquivo e linha. Não proponha card.\n\n{}\n\n{}",
            t.body,
            achados_texto(cob)
        );
        tap(Event::Tool(
            "mcp__leme__aprofundar",
            &json!({"pergunta": pergunta}),
        ));
        match research::ask(cfg, &pergunta, &[], false, None) {
            Ok((txt, step)) => {
                *cost += step["cost"].as_f64().unwrap_or(0.0);
                let _ = actions::push_at(t.file, "passos", &step);
                mapa = context::cut(&txt, 6000);
            }
            Err(e) => cob.faltaram.push(format!("código: {e}")),
        }
    }
    // Os quadros de agora, para o slug.
    tap(Event::Tool(
        "mcp__leme__ler_cards",
        &json!({"pedido": "quadros"}),
    ));
    let quadros = cards::read(
        cfg,
        "Liste os quadros que existem, cada um com o slug exato (sem espaço) e o nome.",
    )
    .unwrap_or_else(|e| format!("(não consegui listar os quadros: {e})"));
    let _ = actions::contaminate_at(t.file);
    let evid = format!(
        "{}\n\nCAUSA RAIZ / MAPA DO CÓDIGO:\n{}\n\nQUADROS:\n{}",
        achados_texto(cob),
        if mapa.is_empty() {
            "(não mapeado)"
        } else {
            &mapa
        },
        context::cut(&quadros, 4000)
    );
    *model = "opus".into();
    let mut erro = String::new();
    for _ in 0..2 {
        let prompt = format!(
            "{PERSONA}\n\nMonte o card pedido. O corpo é completo e autossuficiente: o problema ou a funcionalidade, a causa raiz com arquivo e função (se mapeada; senão diga que não foi mapeada), o que fazer, como confirmar que ficou pronto, e as fontes (card, PR, conversa). Escolha o quadro pelos QUADROS e pela memória, com o slug exato. Responda SOMENTE um JSON: {{\"quadro\": \"slug\", \"coluna\": \"\", \"texto\": \"título na primeira linha, depois o corpo\", \"motivo\": \"por que este quadro e qual era a alternativa\", \"alternativa\": \"slug ou vazio\", \"resumo\": \"uma frase\"}}.{erro}\n\n{}\n{evid}\n\nMENSAGEM DO OPERADOR: {}",
            estado.texto(),
            t.body
        );
        let (txt, k) = modelo(cfg, "opus", "medium", &prompt, 1.0, 300)?;
        *cost += k;
        let (Some(a), Some(b)) = (txt.find('{'), txt.rfind('}')) else {
            erro = "\n\nSua resposta anterior não era um JSON.".into();
            continue;
        };
        let Ok(args) = serde_json::from_str::<Value>(&txt[a..=b]) else {
            erro = "\n\nSua resposta anterior não era um JSON válido.".into();
            continue;
        };
        match cards::proposal(cfg, &args) {
            Ok(p) => {
                let c = db::open(&cfg.db_path())?;
                let turn = actions::read_at(t.file).ok_or("o turno fechou")?;
                let id = actions::propose_in(
                    &turn,
                    &c,
                    cfg,
                    "card",
                    &p,
                    args["motivo"].as_str().unwrap_or_default(),
                    true,
                )?;
                tap(Event::Tool("mcp__leme__propor_card", &json!({"id": id})));
                let resumo = args["resumo"].as_str().unwrap_or("o card");
                let r = format!(
                    "Montei o card no quadro «{}»: {resumo} Está no cartão, esperando o seu Enter.{}",
                    p["quadro"].as_str().unwrap_or("?"),
                    if mapa.is_empty() {
                        " Não consegui mapear a causa no código, e o card diz isso."
                    } else {
                        " A causa raiz está no corpo dele."
                    }
                );
                estado.lembrar(t.body, &r, &[]);
                return Ok(r);
            }
            Err(e) => erro = format!("\n\nO card anterior foi recusado: {e}. Corrija."),
        }
    }
    Ok(format!("Não consegui montar o card: {erro}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg(dir: &Path) -> Config {
        Config {
            claude_dir: dir.into(),
            conf_dir: dir.join("config"),
            data_dir: dir.into(),
            rank: recall::Rank {
                s_days: 14.0,
                floor: 0.0,
            },
            tz_hours: 0,
            repos: vec![],
            extractor: crate::entities::Extractor::new(&toml::Table::new(), &[], Path::new("/h"))
                .unwrap(),
            model: "sonnet".into(),
            effort: "low".into(),
            deep: Default::default(),
            strong: Default::default(),
            tasks: vec![],
            cards: Default::default(),
            links: Vec::new(),
        }
    }

    #[test]
    fn the_intent_comes_from_rules_and_a_follow_up_inherits() {
        let e = Estado::default();
        assert_eq!(
            intencao(
                "Temos um card implementando as API no portal, encontre e me fale o estado dela",
                &e
            ),
            Intencao::Achar("card")
        );
        assert_eq!(
            intencao("cria um card para o erro da tela de pedidos", &e),
            Intencao::Card
        );
        assert_eq!(intencao("oi", &e), Intencao::Conversa);
        assert_eq!(
            intencao("como funciona a consulta de pedidos?", &e),
            Intencao::Responder
        );
        assert_eq!(
            intencao("investiga a causa raiz disso", &e),
            Intencao::Longo
        );
        let mut s = Estado::default();
        s.lembrar("acha o card das APIs", "é o card 18072", &[]);
        assert_eq!(intencao("e o outro?", &s), Intencao::Responder);
        assert_eq!(
            intencao("e o outro card, onde está?", &s),
            Intencao::Achar("card")
        );
    }

    #[test]
    fn the_search_goes_from_precise_to_wide_without_noise() {
        let w = palavras(
            "Temos um card implementando as API no portal para cadastrar e relatórios pela nossa api de supertoken, encontre e me fale o estado",
        );
        assert!(w.contains(&"supertoken".to_string()) && w.contains(&"relatorios".to_string()));
        assert!(!w.contains(&"encontre".to_string()));
        let v = variantes(&w);
        assert_eq!(v[0], w.join(" "));
        assert!(v.len() >= 3);
    }

    #[test]
    fn the_state_keeps_entities_and_open_questions_across_turns() {
        let mut s = Estado::default();
        s.lembrar(
            "olha o card 18072 e o PR 12",
            "O card 18072 está pronto.",
            &["cards".into()],
        );
        assert!(
            s.entidades
                .iter()
                .any(|e| e.tipo == "card" && e.id == "18072")
        );
        assert!(s.entidades.iter().any(|e| e.tipo == "pr" && e.id == "12"));
        s.lembrar("e o chamado 7788?", "Não achei o chamado.", &[]);
        assert_eq!(s.abertas.len(), 1);
        for i in 0..10 {
            s.lembrar(&format!("card {}", 20000 + i), "ok", &[]);
        }
        assert!(s.entidades.len() <= MAX_ENT && s.resultados.len() <= MAX_RES);
        assert!(s.texto().contains("20009"));
    }

    #[test]
    fn a_number_no_source_carries_is_marked_and_the_account_style_is_cut() {
        let cob = Cobertura {
            achados: vec![Achado {
                n: 1,
                fonte: "cards",
                texto: "card 18072".into(),
                ids: vec!["18072".into(), "https://x.test/c/18072".into()],
            }],
            ..Cobertura::default()
        };
        let c = Composto {
            resposta: "**Resposta direta**\nÉ o card 18072, e o 99999 também.".into(),
            usou: vec![1],
            ..Composto::default()
        };
        let (txt, fontes) = conferir(&c, &cob, &Estado::default());
        assert!(!txt.contains("Resposta direta"));
        assert!(txt.contains("não conferi 99999") && !txt.contains("não conferi 18072"));
        assert!(txt.contains("Fontes: cards") && fontes == ["cards"]);
        assert!(
            nao_achei(
                &Cobertura {
                    cobertas: vec!["memória".into()],
                    faltaram: vec!["cards: caiu".into()],
                    rodadas: 2,
                    ..Cobertura::default()
                },
                "o card"
            )
            .contains("cards: caiu")
        );
    }

    #[test]
    fn the_sessions_root_is_configurable_and_searched_without_a_model() {
        let dir = std::env::temp_dir().join(format!("leme-roteiro-{}", std::process::id()));
        let proj = dir.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(
            proj.join("s1.jsonl"),
            "{\"m\":\"nada\"}\n{\"tool\":\"create_card\",\"texto\":\"API de relatorios com supertoken, card 18072\"}\n",
        )
        .unwrap();
        // Sem tocar no ambiente do processo (os outros testes rodam juntos), chama a busca direto.
        let cfg = test_cfg(&dir);
        let mut cob = Cobertura::default();
        let mut out = Vec::new();
        let root_backup = std::env::var_os("LEME_SESSOES");
        // SAFETY: este é o único teste que lê `LEME_SESSOES`.
        unsafe { std::env::set_var("LEME_SESSOES", &dir) };
        sessoes(
            &cfg,
            &["supertoken".into(), "relatorios".into()],
            &mut cob,
            &mut out,
        );
        unsafe {
            match root_backup {
                Some(v) => std::env::set_var("LEME_SESSOES", v),
                None => std::env::remove_var("LEME_SESSOES"),
            }
        }
        assert_eq!(out.len(), 1);
        assert!(out[0].ids.contains(&"18072".to_string()));
        assert_eq!(cob.cobertas, ["sessões"]);
    }
}
