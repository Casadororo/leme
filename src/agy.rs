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
/// exatamente o ambiente do processo, como `LEME_TURNO`, sem vazar entre frentes). Sobe sempre numa
/// pasta que o `write_session` preparou, nunca num repositório (o `agy` executa os hooks e os
/// servidores MCP que achar na pasta de partida e nas de `--add-dir`), e com o agente do leme. Nunca
/// passa `--dangerously-skip-permissions` nem `--mode`.
pub fn stream_command(
    dir: &Path,
    model: &str,
    effort: &str,
    resume: Option<&str>,
    settings_path: &Path,
) -> Command {
    let mut cmd = cli();
    cmd.args(["--model", model]);
    if !effort.is_empty() {
        cmd.args(["--effort", effort]);
    }
    cmd.args([
        "--no-server",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--agent",
        AGENT,
    ]);
    if let Some(conv) = resume.filter(|s| !s.trim().is_empty()) {
        cmd.args(["--resume", conv]);
    }
    cmd.arg("--settings").arg(settings_path);
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::detach(&mut cmd);
    cmd
}

/// O agente de toda sessão do leme.
pub const AGENT: &str = "leme";

/// A marca das conversas que esta versão criou no `agy`. Só essas se retomam: as de antes nasceram na
/// pasta do repositório, com o agente padrão, e o `--resume` traria os dois de volta.
pub const MARK: &str = "agy2";

pub fn marked(conversation: &str) -> String {
    format!("{MARK}:{conversation}")
}

/// O id que vai no `--resume`, se a conversa gravada é desta versão.
pub fn resumable(stored: &str) -> Option<&str> {
    let id = stored.strip_prefix(MARK)?.strip_prefix(':')?;
    (!id.is_empty()).then_some(id)
}

/// Prepara a pasta de partida `ws` de uma sessão: grava a regra em `rule_path`, o plugin (o hook do
/// portão, o `leme mcp` com a regra e, na conversa, a persona), o agente e o `--settings`, que volta.
///
/// O que o agente tem sai da regra. Nada de terminal nem de leitura do repositório nativa: quem pede
/// `Read`, `Grep`, `Glob` ou `Bash` recebe as ferramentas do `leme mcp`. De nativo, só `search_web` (a
/// pesquisa com web), `write_file` e `edit_file` (o trabalho em segundo plano) e `read_file` sem
/// autorização nenhuma, só na conversa e no trabalhador de um conector. Sem autorização, o `agy` o
/// prende aos arquivos dele, mas não aos desta conversa (isso é o hook): por isso a análise e a
/// pesquisa, que leem o que é de terceiros, não o têm. A conversa precisa dele porque o `agy` guarda
/// em arquivo a imagem de mais de 8 mil bytes. Sem uma ferramenta na lista, o `agy` nem a conhece.
pub fn write_session(
    ws: &Path,
    rule_path: &Path,
    rule: &Value,
    persona: Option<&str>,
) -> Res<PathBuf> {
    let exe = std::env::current_exe()?;
    check_exe(&exe)?;
    let list = |k: &str| -> Vec<&str> {
        rule[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let has = list("ferramentas");
    let reads = has
        .iter()
        .any(|t| matches!(*t, "Read" | "Grep" | "Glob" | "Bash" | "mcp__leme__*"));
    // Cada ferramenta de conector pelo nome, nunca o servidor inteiro.
    let connectors: Vec<String> = has
        .iter()
        .filter_map(|t| t.strip_prefix("mcp__")?.split_once("__"))
        .filter(|(server, _)| *server != "leme")
        .map(|(server, tool)| format!("mcp({server}/{tool})"))
        .collect();
    let writes = list("escreve");

    let mut tools = Vec::new();
    if has.contains(&"WebSearch") {
        tools.push("search_web");
    }
    if persona.is_some() || !connectors.is_empty() {
        tools.push("read_file");
    }
    if !writes.is_empty() {
        tools.extend(["write_file", "edit_file"]);
    }

    std::fs::create_dir_all(ws)?;
    std::fs::write(rule_path, rule.to_string())?;
    let plugin = ws.join(".agents").join("plugins").join("leme");
    std::fs::create_dir_all(&plugin)?;
    std::fs::write(
        plugin.join("plugin.json"),
        json!({"name": "leme"}).to_string(),
    )?;
    let hooks = json!({
        "leme-gate": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{"type": "command", "command": hook_command(&exe, rule_path)}]
            }]
        }
    });
    std::fs::write(plugin.join("hooks.json"), hooks.to_string())?;
    if let Some(persona) = persona {
        std::fs::create_dir_all(plugin.join("rules"))?;
        std::fs::write(
            plugin.join("rules").join("AGENTS.md"),
            format!("{persona}{AGY_PERSONA}"),
        )?;
    }
    if reads {
        let mut env = serde_json::Map::new();
        for k in [
            "LEME_DATA",
            "LEME_CONFIG",
            "LEME_BACKEND",
            "LEME_AGY",
            "LEME_GH",
        ] {
            if let Ok(v) = std::env::var(k) {
                env.insert(k.into(), Value::String(v));
            }
        }
        let mut server = json!({"command": exe, "args": ["mcp", "--regra", rule_path]});
        if !env.is_empty() {
            server["env"] = Value::Object(env);
        }
        let mcp = json!({"mcpServers": {"leme": server}});
        std::fs::write(plugin.join("mcp_config.json"), mcp.to_string())?;
    }

    let agents = ws.join(".agents").join("agents");
    std::fs::create_dir_all(&agents)?;
    let tools: String = match tools.is_empty() {
        true => " []".into(),
        false => tools.iter().map(|t| format!("\n  - {t}")).collect(),
    };
    std::fs::write(
        agents.join(format!("{AGENT}.md")),
        format!(
            "---\nname: {AGENT}\ndescription: uma sessão do leme\nmainAgent: true\nsubagent: false\n\
             tools:{tools}\n---\n\n# leme\n"
        ),
    )?;

    let mut allow = connectors;
    if reads {
        allow.push("mcp(leme_leme/*)".into());
    }
    // A autorização de escrita não aceita aspas, nem em pasta com espaço.
    allow.extend(writes.iter().map(|dir| format!("write_file({dir})")));
    let settings = rule_path.with_extension("settings.json");
    std::fs::write(
        &settings,
        json!({"permissions": {"allow": allow}}).to_string(),
    )?;
    Ok(settings)
}

/// Mensagem de usuário no formato NDJSON de entrada do `agy` (usa `"event"`, não `"type"`).
pub fn user_msg(text: &str) -> Value {
    json!({"event": "user", "message": {"role": "user", "content": text}})
}

/// Com o que se lê no `agy`, dito a quem recebe instruções escritas para o Claude Code.
pub const TOOLS_NOTE: &str = "\n\nVocê não tem terminal nem leitura nativa: onde o texto diz Read, \
Glob, Grep e Bash, use as ferramentas do leme ler_arquivo, listar_pasta, procurar_texto e historico \
(um git ou gh de leitura por chamada). Uma imagem grande não abre aqui: se o resultado dela vier como \
um arquivo, diga que não conseguiu vê-la.";

/// O que a persona promete e o `agy` não faz, e com o que ele lê.
const AGY_PERSONA: &str = "\n\n## Neste provedor\n\nVocê não tem terminal: onde as seções acima \
dizem Read, Glob, Grep e Bash, use ler_arquivo, listar_pasta, procurar_texto e historico (um git ou \
gh de leitura por chamada). O read_file só abre o que o agy guardou num arquivo (uma imagem grande: \
se ela não apareceu, abra o caminho que veio no resultado). A análise na pasta só lê o código, os docs e o \
histórico. Ela não roda teste nem outro comando, não grava arquivo, não consulta banco e não lê Slack \
nem cards, mesmo que as seções acima digam o contrário: não prometa isso ao operador, leia você o que \
ela precisar e ponha no briefing, e diga a ele o comando quando algo precisar ser rodado. O trabalho em segundo plano está desligado neste provedor: \
não há comecar_trabalho. Se o operador pedir um, diga isso em uma frase simples e ofereça o que dá: \
ler, explicar ou redigir aqui no chat, ou uma análise no repositório.\n";

/// O hook do `agy` libera a chamada quando o comando sai com código diferente de 0 (fail-open), e o
/// Linux devolve `<caminho> (deleted)` em `current_exe` depois que o binário é trocado com o processo
/// vivo: o hook daria 127 e tudo passaria sem portão. Então o plugin não se grava com um executável
/// que não existe.
pub fn check_exe(exe: &Path) -> Res<()> {
    if exe.to_string_lossy().ends_with(" (deleted)") || !exe.is_file() {
        return Err(format!(
            "o executável do leme ({}) não existe mais: reabra o leme antes de subir o agy, porque sem ele o portão não roda",
            exe.display()
        )
        .into());
    }
    Ok(())
}

/// O comando do hook `PreToolUse`: o do `platform::hook_command` e uma negação
/// impressa se o portão não rodar (executável sumido, pânico), porque o `agy` trata falha do hook
/// como liberação.
pub fn hook_command(exe: &Path, rule: &Path) -> String {
    let cmd = crate::platform::hook_command(exe, "portao", rule);
    if cfg!(windows) {
        // No `cmd`, o `echo` imprime o JSON como está; sem acento, que a página de código estragaria.
        return format!(
            r#"{cmd} || echo {{"decision":"deny","reason":"portao do leme: o portao nao rodou"}}"#
        );
    }
    let deny = json!({"decision": "deny", "reason": format!("{} o portão não rodou", crate::worker::BLOCKED)});
    format!("{cmd} || printf '%s' '{deny}'")
}

/// Confere se um caminho aponta para um arquivo de segredo (`brain::secrets`). O nome de uma pasta vale
/// para tudo o que está nela (`.envs/producao/banco`).
pub fn is_secret_path(path: &str) -> bool {
    let norm = path.replace('\\', "/").to_ascii_lowercase();
    let names: Vec<&str> = norm.split('/').filter(|n| !n.is_empty()).collect();
    // Só o arquivo é modelo: o que está numa pasta com esse nome não é.
    let template = names.last().is_some_and(|n| crate::brain::env_template(n));
    let is = |pattern: &str, name: &str| {
        let bare = pattern.trim_matches('*');
        match (pattern.starts_with('*'), pattern.ends_with('*')) {
            (true, true) => name.contains(bare),
            (true, false) => name.ends_with(bare),
            (false, true) => name.starts_with(bare),
            (false, false) => name == bare,
        }
    };
    crate::brain::secrets().iter().any(|p| {
        let p = p.trim_start_matches("**/").trim_end_matches("/**");
        let parts: Vec<&str> = p.split('/').collect();
        let names = match template && p.contains(".env") {
            true => &names[..names.len() - 1],
            false => &names[..],
        };
        names
            .windows(parts.len())
            .any(|w| parts.iter().zip(w).all(|(p, n)| is(p, n)))
    })
}

/// Preço médio por milhão de tokens para estimar o custo: o `agy` informa só tokens, nunca dólares.
// ponytail: estimativa grosseira (leitura de cache a 1/10); ajuste quando o preço real do modelo for outro
pub const USD_PER_MTOKEN: f64 = 5.0;

/// O custo estimado, em dólares, do `usage` de um passo ou resposta do `agy`.
pub fn usage_usd(u: &Value) -> f64 {
    let n = |k: &str| u[k].as_f64().unwrap_or(0.0);
    let cached = n("cache_read_input_tokens").max(n("cache_read_tokens"));
    (n("input_tokens") + n("output_tokens") + cached * 0.1) * USD_PER_MTOKEN / 1e6
}

/// Os arquivos que uma ferramenta de escrita diz mudar: todos os campos de caminho que ela trouxe.
pub fn write_targets(raw_args: &Value) -> Vec<&str> {
    ["TargetFile", "AbsolutePath", "file_path", "Path", "path"]
        .iter()
        .filter_map(|k| raw_args[*k].as_str())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Normaliza uma chamada de ferramenta do `agy` para o nome e o formato de entrada canônicos do
/// núcleo (`Read`, `Grep`, `Glob`, `Bash`, `WebSearch`, `WebFetch`, `mcp__<srv>__<tool>`).
/// Ferramentas de escrita, navegador e subagentes mantêm o nome original para que a allowlist do
/// portão sempre as recuse.
pub fn normalize_tool(raw_name: &str, raw_args: &Value) -> (String, Value) {
    if let Some((server, tool, args)) = mcp_call(raw_name, raw_args) {
        // As leituras do leme aparecem como as do Claude Code: passo, fonte e texto de terceiros.
        let arg = |k: &str| args[k].as_str().unwrap_or_default();
        return match (server.as_str(), tool.as_str()) {
            ("leme", "ler_arquivo") => ("Read".into(), json!({"file_path": arg("caminho")})),
            ("leme", "listar_pasta") => ("Glob".into(), json!({"path": arg("caminho")})),
            ("leme", "procurar_texto") => (
                "Grep".into(),
                json!({"path": arg("caminho"), "pattern": arg("texto")}),
            ),
            ("leme", "historico") => ("Bash".into(), json!({"command": arg("comando")})),
            _ => (format!("mcp__{server}__{tool}"), args),
        };
    }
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
        other => (other.to_string(), raw_args.clone()),
    }
}

/// (servidor, ferramenta, argumentos) de uma chamada MCP, nas duas formas do `agy`: direta, para as
/// ferramentas do leme (`mcp_leme_leme_<ferramenta>`), ou por `call_mcp_tool`.
pub fn mcp_call(raw_name: &str, raw_args: &Value) -> Option<(String, String, Value)> {
    if let Some(tool) = raw_name.strip_prefix("mcp_leme_leme_") {
        let mut args = raw_args.clone();
        if let Some(a) = args.as_object_mut() {
            // O `agy` acrescenta um resumo aos parâmetros de toda ferramenta.
            a.remove("toolSummary");
        }
        return Some(("leme".into(), tool.into(), args));
    }
    if raw_name != "call_mcp_tool" {
        return None;
    }
    let server = match raw_args["ServerName"].as_str().unwrap_or_default() {
        "leme" | "leme_leme" => "leme".to_string(),
        other => crate::connectors::normalize(other),
    };
    let tool = raw_args["ToolName"].as_str().unwrap_or_default();
    if server.is_empty() || tool.is_empty() {
        return None;
    }
    let args = match &raw_args["Arguments"] {
        Value::Null => json!({}),
        v => v.clone(),
    };
    Some((server, tool.into(), args))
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

/// Nota acrescentada à mensagem no modo `agy` quando há imagens anexadas: elas são vistas pelo
/// `ler_arquivo`, com a pasta `<dados>/imagens` na regra da sessão.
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
        "\n\n[leme · imagens anexadas: use ler_arquivo para ver cada uma:\n{}]",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Depois de uma atualização o Linux diz `<caminho> (deleted)`: o plugin não se grava, e o hook
    /// já gravado nega quando o executável some, porque o `agy` libera a chamada de um hook que falha.
    #[test]
    fn the_gate_fails_closed_without_the_executable() {
        let dir = std::env::temp_dir().join(format!("leme-agy-exe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rule = dir.join("regra.json");
        for exe in ["/nada/leme (deleted)", "/nada/leme"] {
            let err = check_exe(Path::new(exe)).unwrap_err();
            assert!(err.to_string().contains("não existe mais"), "{err}");
        }
        #[cfg(unix)]
        {
            let cmd = hook_command(Path::new("/nada/leme"), &rule);
            let out = Command::new("sh").args(["-c", &cmd]).output().unwrap();
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            println!("hook sem o executável: {v}");
            assert!(out.status.success());
            assert_eq!(v["decision"], "deny");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let cmd = hook_command(Path::new(r"C:\nada\leme.exe"), &rule);
            let out = Command::new("cmd")
                .raw_arg(format!("/S /C \"{cmd}\""))
                .output()
                .unwrap();
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            println!("hook sem o executável: {v}");
            assert_eq!(v["decision"], "deny");
        }
        // A persona do cérebro avisa o que a análise não faz neste provedor. Só a conversa tem o
        // `read_file`, para a imagem que o `agy` guarda em arquivo.
        let agent = dir.join(".agents/agents/leme.md");
        let reading = json!({"ferramentas": ["mcp__leme__*"]});
        write_session(&dir, &rule, &reading, None).unwrap();
        let without = std::fs::read_to_string(&agent).unwrap();
        assert!(without.contains("tools: []"), "{without}");
        write_session(&dir, &rule, &reading, Some("persona")).unwrap();
        let with = std::fs::read_to_string(&agent).unwrap();
        assert!(with.contains("tools:\n  - read_file\n---"), "{with}");
        let persona =
            std::fs::read_to_string(dir.join(".agents/plugins/leme/rules/AGENTS.md")).unwrap();
        assert!(
            persona.starts_with("persona") && persona.contains("não roda teste"),
            "{persona}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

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
            "/repo/.envs/.producao/.banco",
            "/repo/infra/kubeconfig/prod",
            "/repo/prod.tfvars.d/a",
            "/repo/id_rsa.d/chave",
            "/repo/certs/loja.key/chave.txt",
            "/repo/.npmrc/a",
            "/home/u/.netrc",
            "/home/u/_netrc",
            "/repo/.npmrc",
            "/home/u/.pypirc",
            "/home/u/.aws/config",
            "/repo/.git/config",
            "/repo/.git/modules/lib/config",
            "/repo/certs/loja.p12",
            "/repo/certs/loja.pfx",
            "/repo/infra/prod.tfvars",
            "/repo/infra/prod.auto.tfvars.json",
            "/repo/infra/kubeconfig-prod.yaml",
            "/home/u/.kube/config",
            "/repo/prod.env",
            "/repo/config/prod.env.local",
            "/repo/prod.env/banco",
            "/repo/.env.bak",
            "/repo/.env.example.local",
            "/repo/prod.env~",
            "/repo/loja.pem.bak",
            "/repo/loja.PEM.old",
            "/repo/loja.key~",
            "/repo/loja.p12.bak2",
            "/repo/loja.key.bak/chave",
            "/home/u/.netrc.old",
            "/repo/.npmrc.bak",
            "/repo/tmp/local_secret.txt~",
            "/repo/secret.env.example",
            "/repo/.env.example/banco",
            "/repo/.env/.env.example",
            "/repo/.env.example local",
            "/repo/.env bar.example",
        ] {
            assert!(is_secret_path(secret), "deveria bloquear: {secret}");
            // A mesma lista vale no comando do histórico.
            assert!(crate::history::secret(secret), "deveria bloquear: {secret}");
        }
        for safe in [
            "/repo/src/main.rs",
            "/repo/README.md",
            r"C:\repo\src\config.rs",
            "/repo/data/imagens/123-0.png",
            "/repo/src/config",
            "/repo/.github/workflows/ci.yml",
            "/repo/.gitconfig.md",
            "/repo/.env.example",
            "/repo/prod.env.sample",
            "/repo/config/.env.production.template",
            "/repo/src/environment.rs",
            "/repo/notas.bak",
            "/repo/planilha.old",
        ] {
            assert!(!is_secret_path(safe), "não deveria bloquear: {safe}");
            assert!(
                !crate::history::secret(safe),
                "não deveria bloquear: {safe}"
            );
        }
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
