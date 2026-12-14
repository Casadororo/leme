//! Trabalhadores estreitos: um `claude -p` por ação, sem memória e sem ferramenta embutida, com só
//! as ferramentas da ação liberadas (`--allowedTools`; o resto é negado por `--permission-prompts
//! none`). Cada chamada passa ainda pelo portão do núcleo, um hook `PreToolUse` que roda
//! `leme portao <regra>` e bloqueia o que a regra não permite.

use crate::Res;
use crate::brain::{command, run_dir, start};
use crate::config::Config;
use crate::time;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(180);
/// Começo da mensagem do portão quando bloqueia: aparece no resultado da ferramenta.
pub const BLOCKED: &str = "portão do leme:";

#[derive(Default, Debug)]
pub struct WorkerOut {
    pub text: String,
    /// O texto de cada resultado de ferramenta, na ordem.
    pub results: Vec<String>,
    pub cost: f64,
    pub error: Option<String>,
    /// Quantas chamadas o portão liberou.
    pub allowed: u64,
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

/// Roda o pedido com a regra dada. A regra, a contagem e o log do portão ficam em `run/`.
pub fn run(cfg: &Config, model: &str, prompt: &str, rule: &Value) -> Res<WorkerOut> {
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
    let settings = json!({"hooks": {"PreToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": hook}]}]}});
    let settings_path = stem.with_extension("settings.json");
    std::fs::write(&settings_path, settings.to_string())?;
    let tools: Vec<&str> = rule["ferramentas"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();

    let mut cmd = command(cfg, &dir);
    cmd.args([
        "--restricted",
        "--tools",
        "",
        "--permission-prompts",
        "none",
    ])
    .args(["--allowedTools", &tools.join(",")])
    .arg("--settings")
    .arg(&settings_path)
    .args([
        "--model",
        model,
        "--effort",
        "low",
        "--max-budget-usd",
        "0.25",
    ])
    // O trabalhador precisa dos conectores da conta (o Slack); o cérebro que o pediu não tem.
    .env_remove("ENABLE_CLAUDEAI_MCP_SERVERS");
    let (mut child, mut stdin, rx) = start(cmd)?;
    let msg = json!({"type": "user", "message": {"role": "user", "content": prompt}});
    writeln!(stdin, "{msg}")?;
    stdin.flush()?;
    let t0 = Instant::now();
    let mut out = WorkerOut::default();
    loop {
        let v = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < DEADLINE => continue,
            Err(RecvTimeoutError::Timeout) => {
                out.error = Some("o trabalhador passou do prazo".into());
                break;
            }
            Err(RecvTimeoutError::Disconnected) => {
                out.error = Some("o trabalhador saiu sem resultado".into());
                break;
            }
        };
        let blocks = v["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        match v["type"].as_str() {
            Some("user") => {
                for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
                    out.results.push(match &b["content"] {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            }
            Some("assistant") => {
                for t in blocks.iter().filter_map(|b| b["text"].as_str()) {
                    out.text.push_str(t);
                }
            }
            Some("result") => {
                out.cost = v["total_cost_usd"].as_f64().unwrap_or(0.0);
                if v["is_error"] == true {
                    out.error = Some(v["result"].as_str().unwrap_or("erro no trabalhador").into());
                }
                break;
            }
            _ => {}
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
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
        let read = json!({"ferramentas": ["mcp__s__slack_read_channel"]});
        assert_eq!(
            gate(&read, 9, "mcp__s__slack_read_channel", &json!({})),
            Ok(())
        );
    }
}
