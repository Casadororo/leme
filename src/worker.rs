//! Trabalhadores estreitos: um `claude -p` por ação, sem memória, com só as ferramentas da ação
//! liberadas (`--allowedTools`; o resto é negado por `--permission-prompts none`). Cada chamada passa
//! ainda pelo portão do núcleo, um hook `PreToolUse` que roda `leme portao <regra>` e bloqueia o que
//! a regra não permite. A regra diz tudo do trabalhador: as ferramentas (as embutidas, como Read, e as
//! dos conectores, `mcp__…`), as pastas que ele lê e, se houver, a entrada aprovada. Um trabalhador
//! com conector sobe só com os servidores das suas ferramentas: os outros da conta vão negados no
//! `--settings` (`connectors.rs`).

use crate::Res;
use crate::brain::{command, deny_secrets, run_dir, start};
use crate::config::Config;
use crate::time;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Começo da mensagem do portão quando bloqueia: aparece no resultado da ferramenta.
pub const BLOCKED: &str = "portão do leme:";
/// Depois do interrupt, quanto o trabalhador tem para devolver o resultado antes de morrer.
const GRACE: Duration = Duration::from_secs(10);

/// Um tipo de trabalhador: o modelo, o esforço, o teto de custo de cada chamada e o prazo.
pub struct Kind<'a> {
    pub model: &'a str,
    pub effort: &'a str,
    pub cap_usd: f64,
    pub deadline: Duration,
    /// A tarefa em segundo plano que ele roda (`tarefas/<id>.json`): o andamento vai ao lado dela
    /// (`<id>.andamento.json`), e não ao do turno, que já fechou.
    pub task: Option<&'a Path>,
}

#[derive(Default, Debug)]
pub struct WorkerOut {
    pub text: String,
    /// O texto de cada resultado de ferramenta, na ordem.
    pub results: Vec<String>,
    /// As ferramentas que o trabalhador pediu, na ordem.
    pub tools: Vec<String>,
    pub cost: f64,
    pub secs: f64,
    pub error: Option<String>,
    /// Quantas chamadas o portão liberou.
    pub allowed: u64,
    /// Passou do teto de custo e parou.
    pub capped: bool,
    /// O operador o parou (`/parar`, Ctrl+C).
    pub stopped: bool,
}

/// Fica dentro de uma das pastas: absoluto, sem `..` e com uma delas como prefixo.
fn inside(path: &str, dirs: &[Value]) -> bool {
    let p = Path::new(path);
    p.is_absolute()
        && !p.components().any(|c| c == Component::ParentDir)
        && dirs
            .iter()
            .filter_map(Value::as_str)
            .any(|d| p.starts_with(d))
}

/// A regra do portão: `ferramentas` (nomes completos) e, se houver, a `entrada` que a chamada tem de
/// repetir, uma vez só.
pub fn gate(rule: &Value, used: u64, tool: &str, input: &Value) -> Result<(), String> {
    let tools = rule["ferramentas"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if !tools.iter().any(|t| t == tool) {
        return Err(format!("{BLOCKED} {tool} não é deste trabalhador"));
    }
    if let Some(dirs) = rule["pastas"].as_array() {
        // O caminho que a ferramenta lê: o arquivo do Read, a pasta do Grep e do Glob e o padrão do
        // Glob quando ele é absoluto. Sem caminho, ela lê a pasta de onde o trabalhador sobe.
        let glob = input["pattern"]
            .as_str()
            .filter(|p| tool == "Glob" && p.starts_with('/'));
        for p in [input["file_path"].as_str(), input["path"].as_str(), glob]
            .into_iter()
            .flatten()
        {
            if !inside(p, dirs) {
                return Err(format!(
                    "{BLOCKED} {p} fica fora das pastas deste trabalhador"
                ));
            }
        }
    }
    let Some(want) = rule["entrada"].as_object() else {
        return Ok(());
    };
    if used > 0 {
        return Err(format!("{BLOCKED} esta ação já rodou uma vez"));
    }
    let got = input
        .as_object()
        .ok_or(format!("{BLOCKED} entrada inválida"))?;
    for (k, v) in want {
        if got.get(k) != Some(v) {
            return Err(format!("{BLOCKED} «{k}» não é o aprovado"));
        }
    }
    // Campo a mais só se não faz nada (falso, nulo ou vazio).
    for (k, v) in got {
        if !want.contains_key(k) && !matches!(v, Value::Null | Value::Bool(false)) && v != "" {
            return Err(format!("{BLOCKED} «{k}» não foi aprovado"));
        }
    }
    Ok(())
}

/// `leme portao <regra>`: o hook lê a chamada no stdin. Libera (0) ou bloqueia (2, com o motivo no
/// stderr, que o Claude Code devolve ao modelo). Cada decisão vai para `<regra>.log`.
pub fn gate_main(rule_path: &Path) -> i32 {
    let mut stdin = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin);
    let call: Value = serde_json::from_str(&stdin).unwrap_or_default();
    let tool = call["tool_name"].as_str().unwrap_or_default();
    let rule: Value = std::fs::read_to_string(rule_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let used_path = rule_path.with_extension("usado");
    let used: u64 = std::fs::read_to_string(&used_path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let decision = gate(&rule, used, tool, &call["tool_input"]);
    if decision.is_ok() {
        let _ = std::fs::write(&used_path, (used + 1).to_string());
    }
    if let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(rule_path.with_extension("log"))
    {
        let _ = writeln!(
            log,
            "{}",
            json!({"tool": tool, "ok": decision.is_ok(), "erro": decision.as_ref().err()})
        );
    }
    match decision {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

/// Pede a cada trabalhador vivo que pare (`/parar`, Ctrl+C): ele manda o interrupt documentado e
/// devolve o que tinha. Devolve quantos estavam vivos.
pub fn stop_all(run: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(run) else {
        return 0;
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vivo"))
        .filter(|p| std::fs::write(p.with_extension("parar"), "").is_ok())
        .count()
}

/// Roda o pedido com a regra dada. A regra, a contagem e o log do portão ficam em `run/`, de onde o
/// trabalhador sobe; `<regra>.vivo` marca que ele está rodando, e `<regra>.parar` pede que pare.
pub fn run(cfg: &Config, kind: &Kind, prompt: &str, rule: &Value) -> Res<WorkerOut> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = run_dir(cfg)?;
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let stem = dir.join(format!(
        "portao-{}-{}-{n}",
        time::now_ms(),
        std::process::id()
    ));
    let rule_path = stem.with_extension("json");
    std::fs::write(&rule_path, rule.to_string())?;
    let hook = format!(
        "'{}' portao '{}'",
        std::env::current_exe()?.display(),
        rule_path.display()
    );
    let list = |k: &str| -> Vec<&str> {
        rule[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let tools = list("ferramentas");
    let builtin: Vec<&str> = tools
        .iter()
        .copied()
        .filter(|t| !t.starts_with("mcp__"))
        .collect();
    let dirs = list("pastas");
    let uses_connector = builtin.len() < tools.len();
    let mut deny = deny_secrets()["permissions"]["deny"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if uses_connector {
        let servers = crate::connectors::deny_for(cfg, &tools)?;
        deny.extend(servers.into_iter().map(Value::from));
    }
    let settings = json!({
        "hooks": {"PreToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": hook}]}]},
        "permissions": {"deny": deny},
    });
    let settings_path = stem.with_extension("settings.json");
    std::fs::write(&settings_path, settings.to_string())?;

    let mut cmd = command(cfg, &dir);
    cmd.args([
        "--restricted",
        "--tools",
        &builtin.join(","),
        "--permission-prompts",
        "none",
    ])
    .args(["--allowedTools", &tools.join(",")])
    .arg("--settings")
    .arg(&settings_path);
    // `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a `run/` e estas.
    if !dirs.is_empty() {
        cmd.arg("--add-dir").args(&dirs);
    }
    cmd.args(["--model", kind.model, "--effort", kind.effort])
        .args(["--max-budget-usd", &kind.cap_usd.to_string()]);
    if uses_connector {
        // O trabalhador precisa de um conector da conta (o Slack); o cérebro que o pediu não tem. Os
        // outros servidores vão negados no `--settings`.
        cmd.env_remove("ENABLE_CLAUDEAI_MCP_SERVERS");
    } else {
        // Nenhuma ferramenta de conector: nenhum servidor MCP.
        cmd.arg("--strict-mcp-config")
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
    }
    let (alive, stop) = (stem.with_extension("vivo"), stem.with_extension("parar"));
    std::fs::write(&alive, "")?;
    // O andamento, para a conversa mostrar que ele está trabalhando: trocado inteiro a cada
    // ferramenta (escreve ao lado e renomeia), para quem lê nunca pegar meio arquivo.
    let progress = kind.task.map_or_else(
        || crate::actions::progress_path(cfg),
        |t| t.with_extension("andamento.json"),
    );
    let since = time::now_ms();
    let report = |tools: &[String]| {
        let tmp = progress.with_extension("novo");
        let v = json!({"model": kind.model, "since": since, "tools": tools});
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &progress);
        }
    };
    report(&[]);
    let (mut child, mut stdin, rx) = start(cmd)?;
    let msg = json!({"type": "user", "message": {"role": "user", "content": prompt}});
    writeln!(stdin, "{msg}")?;
    stdin.flush()?;
    let t0 = Instant::now();
    let mut out = WorkerOut::default();
    let mut asked: Option<Instant> = None;
    // A tarefa em segundo plano também para pelo arquivo dela: o núcleo que a subiu pede, ou ele
    // fechou (`research::run_task`).
    let task_stop = kind.task.map(|t| t.with_extension("parar"));
    loop {
        if asked.is_none() && (stop.exists() || task_stop.as_ref().is_some_and(|s| s.exists())) {
            let ask = json!({"type": "control_request", "request_id": "leme-parar",
                "request": {"subtype": "interrupt"}});
            let _ = writeln!(stdin, "{ask}").and_then(|()| stdin.flush());
            out.stopped = true;
            asked = Some(Instant::now());
        }
        let v = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) if asked.is_some_and(|t| t.elapsed() > GRACE) => break,
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < kind.deadline => continue,
            Err(RecvTimeoutError::Timeout) => {
                out.error = Some("o trabalhador passou do prazo".into());
                break;
            }
            Err(RecvTimeoutError::Disconnected) => {
                if !out.stopped {
                    out.error = Some("o trabalhador saiu sem resultado".into());
                }
                break;
            }
        };
        let blocks = v["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        match v["type"].as_str() {
            // O `init` lista os servidores da conta, inclusive os negados: a lista fica em dia.
            Some("system") if v["subtype"] == "init" => crate::connectors::add_from_init(cfg, &v),
            Some("user") => {
                for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
                    out.results.push(match &b["content"] {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            }
            Some("assistant") => {
                for b in &blocks {
                    if let Some(t) = b["text"].as_str() {
                        if !out.text.is_empty() {
                            out.text.push_str("\n\n");
                        }
                        out.text.push_str(t);
                    } else if b["type"] == "tool_use" {
                        out.tools.push(b["name"].as_str().unwrap_or("?").into());
                        report(&out.tools);
                    }
                }
            }
            Some("result") => {
                out.cost = v["total_cost_usd"].as_f64().unwrap_or(0.0);
                if v["subtype"] == "error_max_budget_usd" {
                    out.capped = true;
                } else if v["is_error"] == true && !out.stopped {
                    let why = v["result"].as_str().or(v["errors"][0].as_str());
                    out.error = Some(why.unwrap_or("erro no trabalhador").into());
                }
                break;
            }
            _ => {}
        }
    }
    out.secs = t0.elapsed().as_secs_f64();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&alive);
    let _ = std::fs::remove_file(&stop);
    let _ = std::fs::remove_file(&progress);
    out.allowed = std::fs::read_to_string(rule_path.with_extension("usado"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_lets_through_only_the_approved_call_once() {
        let send = "mcp__s__slack_send_message";
        let rule = json!({"ferramentas": [send], "entrada": {"channel_id": "C1", "message": "oi"}});
        let ok = json!({"channel_id": "C1", "message": "oi", "reply_broadcast": false});
        assert_eq!(gate(&rule, 0, send, &ok), Ok(()));
        assert!(gate(&rule, 1, send, &ok).unwrap_err().contains("já rodou"));
        let changed = json!({"channel_id": "C1", "message": "oi!"});
        assert!(
            gate(&rule, 0, send, &changed)
                .unwrap_err()
                .contains("«message»")
        );
        let broadcast = json!({"channel_id": "C1", "message": "oi", "reply_broadcast": true});
        assert!(
            gate(&rule, 0, send, &broadcast)
                .unwrap_err()
                .contains("«reply_broadcast»")
        );
        assert!(
            gate(&rule, 0, "mcp__g__send_email", &ok)
                .unwrap_err()
                .starts_with(BLOCKED)
        );
        // O de pesquisa: só leitura, e só dentro das pastas.
        let research =
            json!({"ferramentas": ["Read", "Grep", "Glob"], "pastas": ["/src/loja", "/src/leme"]});
        let ok = |tool: &str, input: Value| gate(&research, 7, tool, &input);
        assert_eq!(
            ok("Read", json!({"file_path": "/src/loja/app/frete.rb"})),
            Ok(())
        );
        assert_eq!(
            ok(
                "Grep",
                json!({"pattern": "/api/frete", "path": "/src/leme"})
            ),
            Ok(())
        );
        assert_eq!(ok("Glob", json!({"pattern": "**/*.md"})), Ok(()));
        for (tool, input) in [
            ("Read", json!({"file_path": "/etc/hostname"})),
            ("Read", json!({"file_path": "/src/loja/../../etc/hostname"})),
            ("Read", json!({"file_path": "src/loja/app.rb"})),
            ("Read", json!({"file_path": "/src/loja-admin/x.rb"})),
            ("Grep", json!({"pattern": "senha", "path": "/home"})),
            ("Glob", json!({"pattern": "/home/**/.ssh/*"})),
        ] {
            let err = ok(tool, input.clone()).unwrap_err();
            assert!(err.contains("fora das pastas"), "{tool} {input}: {err}");
        }
        assert!(
            ok("Bash", json!({"command": "ls"}))
                .unwrap_err()
                .contains("não é deste")
        );
        assert!(
            ok("WebFetch", json!({"url": "https://x"}))
                .unwrap_err()
                .contains("não é deste")
        );
        let read = json!({"ferramentas": ["mcp__s__slack_read_channel"]});
        assert_eq!(
            gate(&read, 9, "mcp__s__slack_read_channel", &json!({})),
            Ok(())
        );
    }
}
