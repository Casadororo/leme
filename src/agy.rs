//! Integração com o CLI oficial `agy` (Google Antigravity CLI, modelos Gemini), sem modificá-lo:
//! protocolo `stream-json` NDJSON, plugin de workspace (`.agents/plugins/leme/`), normalização de
//! ferramentas para o portão (`PreToolUse`) e proteção contra leitura de segredos.

use crate::Res;
use crate::config::Config;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// O binário `agy` (ou o de `LEME_AGY`, nos testes e no demo), sem abrir janela no Windows.
pub fn cli() -> Command {
    let prog = std::env::var("LEME_AGY").unwrap_or_else(|_| "agy".into());
    let mut cmd = crate::platform::program(&prog);
    crate::platform::detach(&mut cmd);
    cmd
}

/// Monta um comando `agy` em modo `stream-json` multi-turno, com `--no-server` (para herdar
/// exatamente o ambiente do processo, como `LEME_TURNO`, sem vazar entre frentes) e `--mode auto`.
/// Nunca passa `--dangerously-skip-permissions`.
pub fn stream_command(
    dir: &Path,
    model: &str,
    effort: &str,
    resume: Option<&str>,
    add_dirs: &[PathBuf],
    settings_path: Option<&Path>,
    sandbox: bool,
) -> Command {
    let mut cmd = cli();
    cmd.args(["--model", model]);
    if !effort.is_empty() {
        cmd.args(["--effort", effort]);
    }
    cmd.args([
        "--mode",
        "auto",
        "--no-server",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ]);
    if let Some(conv) = resume.filter(|s| !s.trim().is_empty()) {
        cmd.args(["--resume", conv]);
    }
    if sandbox {
        cmd.arg("--sandbox");
    }
    if let Some(settings) = settings_path {
        cmd.arg("--settings").arg(settings);
    }
    for d in add_dirs {
        cmd.arg("--add-dir").arg(d);
    }
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::detach(&mut cmd);
    cmd
}

/// Mensagem de usuário no formato NDJSON de entrada do `agy` (usa `"event"`, não `"type"`).
pub fn user_msg(text: &str) -> Value {
    json!({"event": "user", "message": {"role": "user", "content": text}})
}

/// Gera o plugin de workspace do cérebro em `<run_dir>/.agents/plugins/leme/`:
/// `plugin.json`, `rules/AGENTS.md` (persona), `mcp_config.json` (`leme mcp`) e `hooks.json`
/// (`PreToolUse` `"*"` → `leme portao <regra>`).
pub fn write_brain_plugin(run_dir: &Path, exe: &Path, rule_path: &Path, persona: &str) -> Res<()> {
    let plugin = run_dir.join(".agents").join("plugins").join("leme");
    std::fs::create_dir_all(plugin.join("rules"))?;
    std::fs::write(
        plugin.join("plugin.json"),
        json!({"name": "leme"}).to_string(),
    )?;
    std::fs::write(plugin.join("rules").join("AGENTS.md"), persona)?;

    let mut mcp_env = serde_json::Map::new();
    for k in [
        "LEME_DATA",
        "LEME_CONFIG",
        "LEME_BACKEND",
        "LEME_AGY",
        "LEME_GH",
    ] {
        if let Ok(v) = std::env::var(k) {
            mcp_env.insert(k.into(), Value::String(v));
        }
    }
    let mut server = json!({
        "command": exe,
        "args": ["mcp"],
    });
    if !mcp_env.is_empty() {
        server["env"] = Value::Object(mcp_env);
    }
    let mcp = json!({"mcpServers": {"leme": server}});
    std::fs::write(plugin.join("mcp_config.json"), mcp.to_string())?;

    let hook = crate::platform::hook_command(exe, rule_path);
    let hooks = json!({
        "leme-gate": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{"type": "command", "command": hook}]
            }]
        }
    });
    std::fs::write(plugin.join("hooks.json"), hooks.to_string())?;
    Ok(())
}

/// Gera um plugin leve só com o hook `PreToolUse` (`*` → `leme portao <regra>`) para trabalhadores
/// estreitos (em `run/w-<id>/`) e sessões de análise (em `sessoes/<id>/gate/`, passado por
/// `--add-dir` sem tocar na pasta do repositório).
pub fn write_gate_plugin(
    ws_dir: &Path,
    plugin_name: &str,
    exe: &Path,
    rule_path: &Path,
) -> Res<()> {
    let plugin = ws_dir.join(".agents").join("plugins").join(plugin_name);
    std::fs::create_dir_all(&plugin)?;
    std::fs::write(
        plugin.join("plugin.json"),
        json!({"name": plugin_name}).to_string(),
    )?;
    let hook = crate::platform::hook_command(exe, rule_path);
    let hooks = json!({
        format!("{plugin_name}-gate"): {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{"type": "command", "command": hook}]
            }]
        }
    });
    std::fs::write(plugin.join("hooks.json"), hooks.to_string())?;
    Ok(())
}

/// Escreve um arquivo `--settings` de sessão para o `agy` autorizando na camada de permissão do
/// modo headless apenas o que o portão `PreToolUse` já vai validar (nunca libera escrita nem
/// `--dangerously-skip-permissions`).
pub fn write_settings(path: &Path, allow: &[String]) -> Res<()> {
    let v = json!({"permissions": {"allow": allow}});
    std::fs::write(path, v.to_string())?;
    Ok(())
}

/// Confere se um caminho aponta para um arquivo de segredo listado em `brain::SECRETS`
/// (`.env*`, `*.pem`, `*.key`, `id_rsa*`, `id_ed25519*`, `*credentials*`, `*secret*`,
/// `.kamal/secrets*`, `tmp/local_secret.txt`).
pub fn is_secret_path(path: &str) -> bool {
    let norm = path.replace('\\', "/").to_ascii_lowercase();
    let norm = norm.trim_end_matches('/');
    if norm.is_empty() {
        return false;
    }
    if norm.ends_with("/tmp/local_secret.txt") || norm == "tmp/local_secret.txt" {
        return true;
    }
    if norm.contains("/.kamal/secrets") || norm.starts_with(".kamal/secrets") {
        return true;
    }
    let name = norm.rsplit('/').next().unwrap_or(norm);
    name.starts_with(".env")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.contains("credentials")
        || name.contains("secret")
        || norm
            .split('/')
            .any(|seg| seg.contains("credentials") || seg.contains("secret"))
}

/// Confere se um comando de shell menciona diretamente algum arquivo de segredo (usado no modo
/// `segredos` das análises na pasta, onde o repositório tem permissões normais mas segredos
/// continuam proibidos).
pub fn command_mentions_secret(cmd: &str) -> bool {
    cmd.split_whitespace().any(|tok| {
        let clean = tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ';' | '(' | ')' | ','));
        let val = clean.split_once('=').map_or(clean, |(_, v)| v);
        is_secret_path(val)
    })
}

/// Normaliza uma chamada de ferramenta do `agy` para o nome e o formato de entrada canônicos do
/// núcleo (`Read`, `Grep`, `Glob`, `Bash`, `WebSearch`, `WebFetch`, `mcp__<srv>__<tool>`).
/// Ferramentas de escrita, navegador e subagentes mantêm o nome original para que a allowlist do
/// portão sempre as recuse.
pub fn normalize_tool(raw_name: &str, raw_args: &Value) -> (String, Value) {
    match raw_name {
        "read_file" | "view_file" => {
            let p = raw_args["Path"]
                .as_str()
                .or_else(|| raw_args["AbsolutePath"].as_str())
                .or_else(|| raw_args["file_path"].as_str())
                .unwrap_or_default();
            ("Read".into(), json!({"file_path": p}))
        }
        "grep_search" => {
            let path = raw_args["SearchPath"]
                .as_str()
                .or_else(|| raw_args["path"].as_str())
                .unwrap_or_default();
            let pattern = raw_args["Query"]
                .as_str()
                .or_else(|| raw_args["pattern"].as_str())
                .unwrap_or_default();
            let mut input = json!({"path": path, "pattern": pattern});
            if let Some(inc) = raw_args.get("Includes").filter(|v| !v.is_null()) {
                input["includes"] = inc.clone();
            }
            ("Grep".into(), input)
        }
        "find_by_name" => {
            let path = raw_args["SearchDirectory"]
                .as_str()
                .or_else(|| raw_args["path"].as_str())
                .unwrap_or_default();
            let pattern = raw_args["Pattern"]
                .as_str()
                .or_else(|| raw_args["pattern"].as_str())
                .unwrap_or_default();
            ("Glob".into(), json!({"path": path, "pattern": pattern}))
        }
        "list_dir" => {
            let path = raw_args["DirectoryPath"]
                .as_str()
                .or_else(|| raw_args["path"].as_str())
                .unwrap_or_default();
            ("Glob".into(), json!({"path": path}))
        }
        "run_command" => {
            let cmd = raw_args["CommandLine"]
                .as_str()
                .or_else(|| raw_args["command"].as_str())
                .unwrap_or_default();
            ("Bash".into(), json!({"command": cmd}))
        }
        "search_web" => {
            let q = raw_args["query"]
                .as_str()
                .or_else(|| raw_args["Query"].as_str())
                .unwrap_or_default();
            ("WebSearch".into(), json!({"query": q}))
        }
        "read_url_content" => {
            let u = raw_args["Url"]
                .as_str()
                .or_else(|| raw_args["url"].as_str())
                .unwrap_or_default();
            ("WebFetch".into(), json!({"url": u}))
        }
        "call_mcp_tool" => {
            let srv = raw_args["ServerName"].as_str().unwrap_or_default();
            let tool = raw_args["ToolName"].as_str().unwrap_or_default();
            let args = match raw_args.get("Arguments") {
                Some(v) if !v.is_null() => v.clone(),
                _ => json!({}),
            };
            let canonical_srv = match srv {
                "leme" | "leme_leme" => "leme".to_string(),
                other => crate::connectors::normalize(other),
            };
            let full = if canonical_srv.is_empty() || tool.is_empty() {
                "call_mcp_tool".to_string()
            } else {
                format!("mcp__{canonical_srv}__{tool}")
            };
            (full, args)
        }
        other => (other.to_string(), raw_args.clone()),
    }
}

/// Ferramentas de escrita do `agy` (usado só para rotular passos na análise na pasta, nunca para
/// liberar no portão).
pub fn is_write_tool(raw_name: &str) -> bool {
    matches!(
        raw_name,
        "write_to_file"
            | "write_file"
            | "edit_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "sed_file"
            | "notebook_edit"
    )
}

/// Eventos normalizados vindos do stdout NDJSON do `agy --output-format stream-json`.
#[derive(Debug, Clone, PartialEq)]
pub enum AgyEvent {
    Init {
        conversation_id: String,
        model: String,
    },
    Delta {
        step_index: u64,
        text: String,
        done: bool,
        usage: Value,
    },
    ToolActive {
        step_index: u64,
        raw_name: String,
        canonical_name: String,
        input: Value,
    },
    ToolDone {
        step_index: u64,
        raw_name: String,
        canonical_name: String,
        output: String,
        is_error: bool,
        error: Option<String>,
    },
    Result {
        conversation_id: String,
        ok: bool,
        response: String,
        error: Option<String>,
        usage: Value,
    },
}

/// Copia `cache_read_tokens` para `cache_read_input_tokens` quando ausente, para a telemetria de
/// cache do núcleo funcionar igual nos dois backends.
pub fn normalize_usage(u: &Value) -> Value {
    let mut out = u.clone();
    if let Some(obj) = out.as_object_mut()
        && !obj.contains_key("cache_read_input_tokens")
        && let Some(v) = obj.get("cache_read_tokens").cloned()
    {
        obj.insert("cache_read_input_tokens".into(), v);
    }
    out
}

/// Analisa uma linha JSON do `agy --output-format stream-json`.
pub fn parse_event(v: &Value) -> Option<AgyEvent> {
    match v["event"].as_str()? {
        "init" => {
            let conversation_id = v["conversation_id"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let model = v["init"]["model"].as_str().unwrap_or_default().to_string();
            Some(AgyEvent::Init {
                conversation_id,
                model,
            })
        }
        "step_update" => {
            let su = &v["step_update"];
            let step_index = su["step_index"].as_u64().unwrap_or(0);
            let state = su["state"].as_str().unwrap_or_default();
            match su["step_type"].as_str()? {
                "agent_response" => {
                    let text = su["text_delta"].as_str().unwrap_or_default().to_string();
                    let done = state == "DONE";
                    let usage = if su["usage"].is_object() {
                        normalize_usage(&su["usage"])
                    } else {
                        Value::Null
                    };
                    if text.is_empty() && !done && usage.is_null() {
                        return None;
                    }
                    Some(AgyEvent::Delta {
                        step_index,
                        text,
                        done,
                        usage,
                    })
                }
                "tool" => {
                    let info = &su["tool_info"];
                    let raw_name = su["tool_name"]
                        .as_str()
                        .or_else(|| info["name"].as_str())
                        .unwrap_or("?");
                    let params = &info["parameters"];
                    let (canonical_name, input) = normalize_tool(raw_name, params);
                    match state {
                        "ACTIVE" => Some(AgyEvent::ToolActive {
                            step_index,
                            raw_name: raw_name.to_string(),
                            canonical_name,
                            input,
                        }),
                        "DONE" | "ERROR" => {
                            let err_msg = info["error"]["message"]
                                .as_str()
                                .map(String::from)
                                .or_else(|| {
                                    (state == "ERROR").then(|| "erro na ferramenta".into())
                                });
                            let is_error = state == "ERROR" || err_msg.is_some();
                            let output = match info["output"].as_str() {
                                Some(s) => s.to_string(),
                                None if !info["output"].is_null() => info["output"].to_string(),
                                None => err_msg.clone().unwrap_or_default(),
                            };
                            Some(AgyEvent::ToolDone {
                                step_index,
                                raw_name: raw_name.to_string(),
                                canonical_name,
                                output,
                                is_error,
                                error: err_msg,
                            })
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        "result" => {
            let r = &v["result"];
            let conversation_id = r["conversation_id"]
                .as_str()
                .or_else(|| v["conversation_id"].as_str())
                .unwrap_or_default()
                .to_string();
            let status = r["status"].as_str().unwrap_or("SUCCESS");
            let denied = r["denied_actions"]
                .as_array()
                .is_some_and(|a| !a.is_empty());
            let ok = status == "SUCCESS" && !denied;
            let response = r["response"].as_str().unwrap_or_default().to_string();
            let error = r["error"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .or_else(|| {
                    denied.then(|| "uma ferramenta foi recusada pelas permissões do agy".into())
                })
                .or_else(|| (!ok).then(|| format!("erro no agy ({status})")));
            let usage = if r["usage"].is_object() {
                normalize_usage(&r["usage"])
            } else {
                Value::Null
            };
            Some(AgyEvent::Result {
                conversation_id,
                ok,
                response,
                error,
                usage,
            })
        }
        _ => None,
    }
}

/// Nota acrescentada à mensagem no modo `agy` quando há imagens anexadas: o `agy` lê arquivos de
/// imagem nativamente via `read_file`, e a pasta `<dados>/imagens` entra em `--add-dir` e na regra
/// do portão.
pub fn image_prompt_note(cfg: &Config, ids: &[String]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let dir = cfg.data_dir.join(crate::images::DIR);
    let lines: Vec<String> = ids
        .iter()
        .map(|id| format!("- {}", dir.join(id).display()))
        .collect();
    format!(
        "\n\n[leme · imagens anexadas: use read_file para ver cada uma:\n{}]",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_secret_paths_and_commands() {
        for secret in [
            "/repo/.env",
            "/repo/.env.local",
            r"C:\repo\config\.env.production",
            "/repo/cert.pem",
            "/repo/priv.key",
            "/home/u/.ssh/id_rsa",
            "/home/u/.ssh/id_ed25519.pub",
            "/repo/google_credentials.json",
            "/repo/my_secret_file.txt",
            "/repo/.kamal/secrets",
            "/repo/.kamal/secrets.common",
            "/repo/tmp/local_secret.txt",
            "/repo/secrets/app.yaml",
        ] {
            assert!(is_secret_path(secret), "deveria bloquear: {secret}");
        }
        for safe in [
            "/repo/src/main.rs",
            "/repo/README.md",
            r"C:\repo\src\config.rs",
            "/repo/data/imagens/123-0.png",
        ] {
            assert!(!is_secret_path(safe), "não deveria bloquear: {safe}");
        }
        assert!(command_mentions_secret("cat /repo/.env"));
        assert!(command_mentions_secret("type .env.local"));
        assert!(!command_mentions_secret("cargo test --locked"));
    }

    #[test]
    fn normalizes_agy_tools_and_preserves_denied_ones() {
        assert_eq!(
            normalize_tool("read_file", &json!({"Path": "/a/b.rs"})),
            ("Read".into(), json!({"file_path": "/a/b.rs"}))
        );
        assert_eq!(
            normalize_tool("view_file", &json!({"AbsolutePath": "/a/b.rs"})),
            ("Read".into(), json!({"file_path": "/a/b.rs"}))
        );
        assert_eq!(
            normalize_tool(
                "grep_search",
                &json!({"SearchPath": "/a", "Query": "fn main"})
            ),
            ("Grep".into(), json!({"path": "/a", "pattern": "fn main"}))
        );
        assert_eq!(
            normalize_tool(
                "find_by_name",
                &json!({"SearchDirectory": "/a", "Pattern": "*.rs"})
            ),
            ("Glob".into(), json!({"path": "/a", "pattern": "*.rs"}))
        );
        assert_eq!(
            normalize_tool("list_dir", &json!({"DirectoryPath": "/a"})),
            ("Glob".into(), json!({"path": "/a"}))
        );
        assert_eq!(
            normalize_tool("run_command", &json!({"CommandLine": "git -C /a log -1"})),
            ("Bash".into(), json!({"command": "git -C /a log -1"}))
        );
        assert_eq!(
            normalize_tool("search_web", &json!({"query": "rust 2024"})),
            ("WebSearch".into(), json!({"query": "rust 2024"}))
        );
        assert_eq!(
            normalize_tool("read_url_content", &json!({"Url": "https://example.test"})),
            ("WebFetch".into(), json!({"url": "https://example.test"}))
        );
        assert_eq!(
            normalize_tool(
                "call_mcp_tool",
                &json!({"ServerName": "leme_leme", "ToolName": "recall", "Arguments": {"texto": "frete"}})
            ),
            ("mcp__leme__recall".into(), json!({"texto": "frete"}))
        );
        assert_eq!(
            normalize_tool(
                "call_mcp_tool",
                &json!({"ServerName": "cartoes", "ToolName": "criar_card", "Arguments": {"board": "x"}})
            ),
            ("mcp__cartoes__criar_card".into(), json!({"board": "x"}))
        );
        // Ferramentas proibidas mantêm o nome original para a allowlist negar.
        assert_eq!(
            normalize_tool("write_to_file", &json!({"TargetFile": "/a/x"})).0,
            "write_to_file"
        );
        assert_eq!(
            normalize_tool("browser_click_element", &json!({})).0,
            "browser_click_element"
        );
    }

    #[test]
    fn parses_agy_stream_json_events() {
        let init = parse_event(&json!({
            "event": "init",
            "conversation_id": "conv-1",
            "init": {"model": "gemini-4-carbon-medium"}
        }));
        assert_eq!(
            init,
            Some(AgyEvent::Init {
                conversation_id: "conv-1".into(),
                model: "gemini-4-carbon-medium".into()
            })
        );

        let delta = parse_event(&json!({
            "event": "step_update",
            "step_update": {
                "step_index": 1,
                "state": "DONE",
                "step_type": "agent_response",
                "text_delta": "Olá!",
                "usage": {"input_tokens": 100, "cache_read_tokens": 80, "output_tokens": 5}
            }
        }));
        match delta {
            Some(AgyEvent::Delta {
                step_index: 1,
                text,
                done: true,
                usage,
            }) => {
                assert_eq!(text, "Olá!");
                assert_eq!(usage["cache_read_input_tokens"], 80);
            }
            other => panic!("esperava Delta, veio {other:?}"),
        }

        let tool_active = parse_event(&json!({
            "event": "step_update",
            "step_update": {
                "step_index": 2,
                "state": "ACTIVE",
                "step_type": "tool",
                "tool_name": "call_mcp_tool",
                "tool_info": {
                    "name": "call_mcp_tool",
                    "parameters": {"ServerName": "leme_leme", "ToolName": "tarefa", "Arguments": {}}
                }
            }
        }));
        assert_eq!(
            tool_active,
            Some(AgyEvent::ToolActive {
                step_index: 2,
                raw_name: "call_mcp_tool".into(),
                canonical_name: "mcp__leme__tarefa".into(),
                input: json!({}),
            })
        );

        let tool_err = parse_event(&json!({
            "event": "step_update",
            "step_update": {
                "step_index": 2,
                "state": "ERROR",
                "step_type": "tool",
                "tool_name": "call_mcp_tool",
                "tool_info": {
                    "name": "call_mcp_tool",
                    "parameters": {"ServerName": "leme_leme", "ToolName": "tarefa", "Arguments": {}},
                    "error": {"type": "TOOL_ERROR", "message": "falhou"}
                }
            }
        }));
        assert_eq!(
            tool_err,
            Some(AgyEvent::ToolDone {
                step_index: 2,
                raw_name: "call_mcp_tool".into(),
                canonical_name: "mcp__leme__tarefa".into(),
                output: "falhou".into(),
                is_error: true,
                error: Some("falhou".into()),
            })
        );

        let res = parse_event(&json!({
            "event": "result",
            "result": {
                "conversation_id": "conv-1",
                "status": "SUCCESS",
                "response": "Pronto.",
                "usage": {"input_tokens": 100, "cache_read_tokens": 50}
            }
        }));
        match res {
            Some(AgyEvent::Result {
                conversation_id,
                ok: true,
                response,
                error: None,
                usage,
            }) => {
                assert_eq!(conversation_id, "conv-1");
                assert_eq!(response, "Pronto.");
                assert_eq!(usage["cache_read_input_tokens"], 50);
            }
            other => panic!("esperava Result, veio {other:?}"),
        }
    }
}
