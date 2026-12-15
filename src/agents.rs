//! As sessões do Claude Code, para o painel da direita do app e o `/agentes`: o que o
//! `claude agents --json --all` (o comando documentado do CLI) lista, com o estado de cada uma no
//! vocabulário do desenho e a última mensagem do Claude, lida do fim do transcript. Nenhuma chamada
//! ao modelo: o `leme serve` repete a leitura a cada `EVERY` e manda à tela só quando algo mudou.
//!
//! O CLI dá o `state` das sessões em background (`working`, `blocked`, `done`, `failed`, `stopped`)
//! e, com o processo vivo, o `status` (`busy`, `waiting` com o `waitingFor`, `idle`). A sessão
//! interativa só tem o `status`.

use crate::Res;
use crate::config::Config;
use crate::tasks::{STATES, Task};
use crate::{brain, fronts, ingest, redact, time};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// De quanto em quanto tempo o painel relê as sessões (medido: a listagem leva ~50 ms).
const EVERY: Duration = Duration::from_secs(3);
/// O fim do transcript onde se procura a última mensagem.
const TAIL: u64 = 1 << 20;
/// A última mensagem no painel, em caracteres.
const LAST_CHARS: usize = 600;
// ponytail: as 100 primeiras pela ordem do painel; quem acumula centenas de sessões terminadas
// limpa com `claude rm`, ou o painel pede paginar.
const MAX: usize = 100;

/// Uma sessão do Claude Code, como o CLI a lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    /// O id curto que `claude attach`, `logs`, `stop` e `rm` aceitam; na interativa, que não tem,
    /// o começo do id da sessão.
    pub id: String,
    pub session: String,
    pub name: String,
    /// A pasta, e o nome curto dela (o do `repos.toml`, ou o da pasta).
    pub cwd: String,
    pub place: String,
    /// `background` ou `interactive`.
    pub kind: String,
    /// Um dos estados do desenho (`state`).
    pub state: String,
    /// O que o CLI disse, para quem quer o detalhe: `working · idle`, `blocked`, `waiting: permission prompt`.
    pub raw: String,
    pub started_at: i64,
    /// `há 12 min`, desde o começo da sessão.
    pub since: String,
    /// A última mensagem do Claude na sessão, redigida.
    pub last: Option<String>,
}

/// O estado do desenho a partir do `state` e do `status` do CLI. Pedir o operador (`blocked`, ou um
/// prompt aberto) vem antes de tudo; um `state` que o CLI ainda não tinha vale pelo processo.
pub fn state(state: Option<&str>, status: Option<&str>) -> &'static str {
    match (state, status) {
        (Some("blocked"), _) | (_, Some("waiting")) => "atenção",
        (Some("done"), _) => "feito",
        (Some("failed"), _) => "falhou",
        (Some("stopped"), _) => "cancelado",
        (_, Some("busy")) => "rodando",
        // Entre os passos de um trabalho que ela mesma toca (um monitor, uma espera).
        (Some("working"), Some("idle")) => "esperando",
        // A interativa parada no prompt, ou uma em background cujo processo sumiu sem terminar.
        _ => "inativo",
    }
}

/// O cabeçalho do painel: só o que está rodando ou pede atenção.
pub fn head(agents: &[Agent]) -> String {
    let n = |s: &str| agents.iter().filter(|a| a.state == s).count();
    let parts: Vec<String> = [("rodando", n("rodando")), ("atenção", n("atenção"))]
        .into_iter()
        .filter(|(_, k)| *k > 0)
        .map(|(s, k)| format!("{k} {s}"))
        .collect();
    if parts.is_empty() {
        "nada rodando".into()
    } else {
        parts.join(" · ")
    }
}

/// A sessão como tarefa do painel: o clique mostra a pasta, o estado como o CLI deu, o id e a última
/// mensagem.
pub fn task(a: &Agent) -> Task {
    let how = if a.kind == "interactive" {
        "no terminal"
    } else {
        "em background"
    };
    Task {
        id: format!("sessao:{}", a.session),
        kind: "sessão".into(),
        title: a.name.clone(),
        ws: None,
        state: a.state.clone(),
        place: a.place.clone(),
        started_at: a.started_at,
        ended_at: None,
        since: a.since.clone(),
        progress: None,
        summary: None,
        detail: vec![
            format!("pasta {}", a.cwd),
            format!("começou {} · {how} · {} · {}", a.since, a.raw, a.id),
        ],
        text: a.last.clone(),
        open: None,
    }
}

/// O erro de ler as sessões, como uma tarefa que some quando a leitura volta a dar certo.
pub fn error_task(e: &str) -> Task {
    Task {
        id: "sessao:erro".into(),
        kind: "sessão".into(),
        title: "não li as sessões do Claude Code".into(),
        ws: None,
        state: "falhou".into(),
        place: "claude agents --json".into(),
        started_at: 0,
        ended_at: None,
        since: String::new(),
        progress: None,
        summary: Some(e.into()),
        detail: vec![],
        text: None,
        open: None,
    }
}

/// A linha de uma sessão no `/agentes`.
pub fn line(a: &Agent) -> String {
    format!(
        "{} · {} · {} · {} · {}",
        a.state, a.name, a.place, a.since, a.id
    )
}

/// Lê a lista do CLI. As sessões que sobem da pasta `run/` do leme são os cérebros e trabalhadores
/// dele, não do operador, e ficam de fora.
pub fn list(cfg: &Config, last: &mut Last) -> Res<Vec<Agent>> {
    let out = brain::claude(cfg)
        .args(["agents", "--json", "--all"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("não rodei o claude: {e}"))?;
    if !out.status.success() {
        return Err("o claude agents --json falhou (versão antiga do Claude Code?)".into());
    }
    let raw: Vec<Value> = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("o claude agents --json mudou de formato: {e}"))?;
    Ok(parse(cfg, &raw, time::now_ms(), last))
}

fn parse(cfg: &Config, raw: &[Value], now: i64, last: &mut Last) -> Vec<Agent> {
    let run = cfg.data_dir.join("run");
    let mut out: Vec<Agent> = raw
        .iter()
        .filter_map(|v| {
            let s = |k: &str| v[k].as_str();
            let cwd = s("cwd")?;
            if Path::new(cwd).starts_with(&run) {
                return None;
            }
            let session = s("sessionId").unwrap_or_default();
            let st = state(s("state"), s("status"));
            let raw = match (s("state"), s("status"), s("waitingFor")) {
                (st, Some("waiting"), Some(w)) => {
                    format!(
                        "{}waiting: {w}",
                        st.map_or(String::new(), |s| format!("{s} · "))
                    )
                }
                (Some(a), Some(b), _) => format!("{a} · {b}"),
                (a, b, _) => a.or(b).unwrap_or("?").to_string(),
            };
            let started_at = v["startedAt"].as_i64().unwrap_or(0);
            Some(Agent {
                id: s("id")
                    .map(String::from)
                    .unwrap_or_else(|| session.chars().take(8).collect()),
                session: session.into(),
                name: s("name").unwrap_or("(sem nome)").into(),
                cwd: cwd.into(),
                place: cfg.project_name(cwd),
                kind: s("kind").unwrap_or("?").into(),
                state: st.into(),
                raw,
                started_at,
                since: fronts::ago(now - started_at),
                last: last.get(&cfg.claude_dir, cwd, session),
            })
        })
        .collect();
    let rank = |a: &Agent| STATES.iter().position(|s| *s == a.state);
    out.sort_by_key(|a| (rank(a), std::cmp::Reverse(a.started_at)));
    out.truncate(MAX);
    out
}

/// A última mensagem de cada sessão, relida só quando o transcript cresce.
#[derive(Default)]
pub struct Last {
    seen: HashMap<String, (PathBuf, u64, Option<String>)>,
}

impl Last {
    fn get(&mut self, claude_dir: &Path, cwd: &str, session: &str) -> Option<String> {
        if session.is_empty() {
            return None;
        }
        let path = match self.seen.get(session) {
            Some((p, ..)) => p.clone(),
            None => transcript(claude_dir, cwd, session)?,
        };
        let len = std::fs::metadata(&path).ok()?.len();
        if let Some((_, l, text)) = self.seen.get(session)
            && *l == len
        {
            return text.clone();
        }
        let text = last_reply(&path, len);
        self.seen.insert(session.into(), (path, len, text.clone()));
        text
    }
}

/// O transcript da sessão: `projects/<pasta com tudo que não é letra ou número trocado por ->/<id>.jsonl`;
/// se a sessão mudou de pasta (um worktree), procura nas outras.
fn transcript(claude_dir: &Path, cwd: &str, session: &str) -> Option<PathBuf> {
    let projects = claude_dir.join("projects");
    let file = format!("{session}.jsonl");
    let slug: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let guess = projects.join(slug).join(&file);
    if guess.is_file() {
        return Some(guess);
    }
    std::fs::read_dir(&projects)
        .ok()?
        .flatten()
        .map(|d| d.path().join(&file))
        .find(|p| p.is_file())
}

/// A última prosa do Claude no fim do arquivo (como o ingest a lê: sem ferramenta, sem sidechain).
fn last_reply(path: &Path, len: u64) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let from = len.saturating_sub(TAIL);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(TAIL).read_to_end(&mut buf).ok()?;
    // A primeira linha do pedaço, cortada no meio, não se lê como JSON e fica de fora sozinha.
    let text = buf
        .rsplit(|b| *b == b'\n')
        .filter_map(ingest::prose)
        .find(|p| matches!(p.kind, ingest::Kind::Reply))?
        .text;
    let text = redact::redact(text.trim()).into_owned();
    Some(match text.char_indices().nth(LAST_CHARS) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    })
}

/// Enquanto `quit` não liga, relê as sessões e chama `send` com a lista (ou o erro) quando muda.
pub fn watch(cfg: &Config, quit: &AtomicBool, mut send: impl FnMut(Result<Vec<Agent>, String>)) {
    let mut last = Last::default();
    let mut before = None;
    let mut at: Option<Instant> = None;
    while !quit.load(Ordering::SeqCst) {
        if at.is_none_or(|t| t.elapsed() >= EVERY) {
            at = Some(Instant::now());
            let now = list(cfg, &mut last).map_err(|e| e.to_string());
            if before.as_ref() != Some(&now) {
                send(now.clone());
                before = Some(now);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;
    use serde_json::json;

    /// Cada combinação que o CLI dá vira um estado do desenho; o que pede o operador vem antes.
    #[test]
    fn maps_the_cli_states_to_the_design() {
        for (st, status, want) in [
            (Some("working"), Some("busy"), "rodando"),
            (None, Some("busy"), "rodando"),
            (Some("blocked"), None, "atenção"),
            (Some("blocked"), Some("idle"), "atenção"),
            (Some("working"), Some("waiting"), "atenção"),
            (None, Some("waiting"), "atenção"),
            (Some("working"), Some("idle"), "esperando"),
            (Some("done"), None, "feito"),
            (Some("done"), Some("idle"), "feito"),
            (Some("failed"), None, "falhou"),
            (Some("stopped"), None, "cancelado"),
            (Some("working"), None, "inativo"),
            (None, Some("idle"), "inativo"),
            (Some("novo"), Some("busy"), "rodando"),
            (None, None, "inativo"),
        ] {
            assert_eq!(state(st, status), want, "{st:?} {status:?}");
        }
    }

    /// A lista: sem os cérebros do leme, na ordem do painel, com o cabeçalho e a última mensagem do
    /// transcript (redigida, do fim do arquivo, mesmo depois que a sessão mudou de pasta).
    #[test]
    fn lists_sorts_and_reads_the_last_message() {
        let mut cfg = config("agentes");
        cfg.repos = vec![("acme/loja".into(), PathBuf::from("/src/loja"))];
        cfg.claude_dir = cfg.data_dir.join("claude");
        let projects = cfg.claude_dir.join("projects");
        let msg = |t: &str, text: &str| {
            json!({"type": t, "timestamp": "2026-12-15T12:00:00Z", "sessionId": "s1",
                "message": {"content": [{"type": "text", "text": text}]}})
            .to_string()
        };
        let tool = json!({"type": "assistant", "timestamp": "2026-12-15T12:00:01Z",
            "message": {"content": [{"type": "tool_use", "name": "Bash"}]}});
        std::fs::create_dir_all(projects.join("-src-loja")).unwrap();
        let senha = format!("senha={}", "hunter2");
        std::fs::write(
            projects.join("-src-loja/s1.jsonl"),
            [
                msg("user", "corrige o frete"),
                msg("assistant", "primeiro"),
                msg(
                    "assistant",
                    &format!("Corrigi o frete; {senha} ficou fora."),
                ),
                tool.to_string(),
                String::new(),
            ]
            .join("\n"),
        )
        .unwrap();
        // A sessão s2 começou em outra pasta.
        std::fs::create_dir_all(projects.join("-src-outra")).unwrap();
        std::fs::write(
            projects.join("-src-outra/s2.jsonl"),
            msg("assistant", "x".repeat(700).as_str()),
        )
        .unwrap();
        let run = cfg.data_dir.join("run");
        let now = 10 * 60_000;
        let raw = json!([
            {"id": "aaaa1111", "cwd": "/src/loja", "kind": "background", "startedAt": 0,
             "sessionId": "s1", "name": "frete", "state": "done"},
            {"pid": 1, "id": "bbbb2222", "cwd": "/src/loja/.claude/worktrees/x", "kind": "background",
             "startedAt": now - 60_000, "sessionId": "s2", "name": "dedup", "state": "working", "status": "busy"},
            {"pid": 2, "cwd": run.join("x").to_string_lossy(), "kind": "interactive", "startedAt": 0,
             "sessionId": "cerebro", "status": "idle"},
            {"pid": 3, "cwd": "/home/eu", "kind": "interactive", "startedAt": 5,
             "sessionId": "c3d4e5f6-0000", "status": "waiting", "waitingFor": "permission prompt"},
        ]);
        let mut last = Last::default();
        let list = parse(&cfg, raw.as_array().unwrap(), now, &mut last);
        assert_eq!(
            list.iter()
                .map(|a| (
                    a.id.as_str(),
                    a.state.as_str(),
                    a.place.as_str(),
                    a.raw.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("c3d4e5f6", "atenção", "eu", "waiting: permission prompt"),
                ("bbbb2222", "rodando", "loja", "working · busy"),
                ("aaaa1111", "feito", "loja", "done"),
            ]
        );
        assert_eq!(head(&list), "1 rodando · 1 atenção");
        assert_eq!(head(&list[2..]), "nada rodando");
        assert_eq!(list[1].since, "há 1 min");
        assert_eq!(
            line(&list[2]),
            "feito · frete · loja · há 10 min · aaaa1111"
        );
        let first = list[2].last.as_deref().unwrap();
        assert!(first.starts_with("Corrigi o frete; senha="), "{first}");
        assert!(!first.contains("hunter2"), "{first}");
        let long = list[1].last.as_deref().unwrap();
        assert_eq!(long.chars().count(), LAST_CHARS + 1);
        assert!(long.ends_with('…'));
        assert_eq!(list[0].last, None);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
