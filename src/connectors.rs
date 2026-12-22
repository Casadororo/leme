//! Os servidores MCP da conta (os conectores do claude.ai e os locais), para o trabalhador que usa um
//! conector subir só com ele: o `worker::run` nega todos os outros no `--settings`. Sem isso, o
//! leitor do Slack subia com todos os conectores da conta (medido: 1.057 ferramentas e ~978 mil tokens
//! gravados no cache na primeira chamada, US$ 0,98). A lista fica em `run/conectores.json`, só nos
//! dados: o núcleo a refaz ao subir (`claude mcp list`), cada trabalhador soma a ela os nomes do
//! `init` dele, e o trabalhador que não acha nela o seu conector espera a lista ser refeita, uma vez.
//!
//! Dentro do servidor liberado, as ferramentas que a regra não pede também vão negadas: um conector
//! pode ter centenas (medido: ~270 num de cards). Os nomes inteiros vêm do `tools` do `init` das
//! rodadas anteriores, em `run/ferramentas.json`; na primeira vez com um conector, `learn_tools` as
//! aprende do `mcp_status` de um `claude` de passagem, sem chamar o modelo.
//!
//! Estar na lista não é estar conectado: o `claude -p` com entrada em stream começa o primeiro turno
//! sem esperar os servidores (em 16/12, o leitor de cards rodou sem o conector, que levou ~2 s para
//! subir). O `worker::run` só manda o pedido com os servidores dele conectados (`not_connected`).

use crate::Res;
use crate::config::Config;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

/// Quanto o `claude mcp list` pode levar: ele confere a saúde de cada servidor (medido: 13 a 22 s).
const LIST_DEADLINE: Duration = Duration::from_secs(90);

/// Os servidores da conta, pelo nome que o Claude Code dá (`claude.ai Slack`).
const SERVERS: &str = "conectores.json";
/// As ferramentas dos conectores, pelo nome inteiro (`mcp__<servidor>__<ferramenta>`).
const TOOLS: &str = "ferramentas.json";

fn path(data_dir: &Path, file: &str) -> PathBuf {
    data_dir.join("run").join(file)
}

fn load(data_dir: &Path, file: &str) -> Option<Vec<String>> {
    serde_json::from_str(&std::fs::read_to_string(path(data_dir, file)).ok()?).ok()
}

/// O servidor de uma ferramenta de conector: `mcp__<servidor>__<ferramenta>` → `<servidor>`.
fn server_of(tool: &str) -> Option<&str> {
    tool.strip_prefix("mcp__")?.split("__").next()
}

/// Os servidores das ferramentas de conector, sem repetir.
pub fn servers_of<'a>(tools: &[&'a str]) -> Vec<&'a str> {
    let mut out: Vec<&str> = tools.iter().filter_map(|t| server_of(t)).collect();
    out.dedup();
    out
}

/// O primeiro servidor pedido que não está conectado numa lista de estados (`[{name, status}]`, a do
/// `init` e a do `mcp_status`): o nome como o Claude Code o dá e o estado (`pending`, `failed`,
/// `needs-auth`, `disabled`; `ausente` se não está na lista).
pub fn not_connected(list: &Value, need: &[&str]) -> Option<(String, String)> {
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    need.iter().find_map(|n| {
        let s = list
            .iter()
            .find(|s| s["name"].as_str().is_some_and(|name| normalize(name) == *n));
        let status = s.and_then(|s| s["status"].as_str()).unwrap_or("ausente");
        let name = s.and_then(|s| s["name"].as_str()).unwrap_or(n);
        (status != "connected").then(|| (name.to_string(), status.to_string()))
    })
}

/// O nome do servidor como ele aparece nas ferramentas (`mcp__<nome>__…`): o que não é letra,
/// número, `_` ou `-` vira `_`; nos conectores do claude.ai, cada sequência de `_` vira uma só, sem
/// `_` nas pontas (`claude.ai GitHub · URL` → `claude_ai_GitHub_URL`).
pub fn normalize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
            _ => '_',
        })
        .collect();
    if !name.starts_with("claude.ai ") {
        return s;
    }
    s.split('_')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// A negação de um trabalhador: `mcp__<servidor>` para cada servidor da lista, menos os que ele usa.
pub fn deny(names: &[String], keep: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = names
        .iter()
        .map(|n| normalize(n))
        .filter(|n| !keep.contains(&n.as_str()))
        .map(|n| format!("mcp__{n}"))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Os nomes da saída do `claude mcp list`, uma linha por servidor: `<nome>: <comando ou URL> - <estado>`.
pub fn parse_list(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.split_once(": "))
        .map(|(n, _)| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

pub fn cached(cfg: &Config) -> Option<Vec<String>> {
    load(&cfg.data_dir, SERVERS)
}

/// Grava a lista inteira de uma vez (escreve ao lado e renomeia), para quem lê nunca pegar meio
/// arquivo. Cada gravação tem o seu arquivo ao lado: com um nome só por processo, o turno e a ação
/// aprovada, gravando juntos, tiravam o arquivo um do outro, e a ação falhava com «No such file or
/// directory» sem ter saído.
fn save(data_dir: &Path, file: &str, names: &[String]) -> Res<()> {
    let mut names = names.to_vec();
    names.sort();
    names.dedup();
    let p = path(data_dir, file);
    std::fs::create_dir_all(p.parent().ok_or("sem pasta")?)?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = p.with_extension(format!("{}-{n}.novo", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string(&names)?)?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// Refaz a lista com `<cli> mcp list`, com a conta, a pasta e os conectores da conta dos
/// trabalhadores (o `leme mcp` herda do cérebro `ENABLE_CLAUDEAI_MCP_SERVERS=false`).
fn list(backend: crate::config::Backend, account: &Path, data_dir: &Path) -> Res<Vec<String>> {
    let dir = data_dir.join("run");
    std::fs::create_dir_all(&dir)?;
    let (mut cmd, prog_label) = match backend {
        crate::config::Backend::Claude => {
            let mut c = crate::brain::claude_at(account);
            c.env_remove("ENABLE_CLAUDEAI_MCP_SERVERS")
                .env("DISABLE_AUTOUPDATER", "1");
            (c, "claude mcp list")
        }
        crate::config::Backend::Agy => (crate::agy::cli(), "agy mcp list"),
    };
    crate::platform::detach(&mut cmd);
    let mut child = cmd
        .args(["mcp", "list"])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não subi o {prog_label}: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("sem stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = tx.send(s);
    });
    let Ok(out) = rx.recv_timeout(LIST_DEADLINE) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("o {prog_label} passou de {} s", LIST_DEADLINE.as_secs()).into());
    };
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("o {prog_label} falhou ({status})").into());
    }
    let names = if out.contains("No MCP servers configured") {
        Vec::new()
    } else {
        parse_list(&out)
    };
    save(data_dir, SERVERS, &names)?;
    Ok(names)
}

pub fn refresh(cfg: &Config) -> Res<Vec<String>> {
    list(cfg.backend, &cfg.claude_dir, &cfg.data_dir)
}

/// Ao subir o núcleo: refaz a lista em segundo plano. Se falhar, o trabalhador que precisar dela
/// tenta de novo e diz o erro.
pub fn refresh_later(cfg: &Config) {
    let (backend, account, data) = (cfg.backend, cfg.claude_dir.clone(), cfg.data_dir.clone());
    std::thread::spawn(move || {
        let _ = list(backend, &account, &data);
    });
}

/// Soma às listas o que o `init` de um trabalhador traz: os servidores (`mcp_servers: [{name}]`,
/// inclusive os negados) e as ferramentas de conector que ele carregou (`tools`). Só soma: o `init`
/// não traz o que foi negado, e negar o que não existe mais não custa nada.
pub fn add_from_init(cfg: &Config, init: &Value) {
    let servers = init["mcp_servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str());
    let tools = init["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|t| t.starts_with("mcp__"));
    merge(cfg, SERVERS, servers.collect());
    merge(cfg, TOOLS, tools.collect());
}

/// Soma nomes a uma das listas, sem repetir, e grava se algo entrou.
fn merge(cfg: &Config, file: &str, new: Vec<&str>) {
    let mut names = load(&cfg.data_dir, file).unwrap_or_default();
    let before = names.len();
    names.extend(new.into_iter().map(String::from));
    names.sort();
    names.dedup();
    if names.len() != before {
        let _ = save(&cfg.data_dir, file, &names);
    }
}

/// Aprende as ferramentas dos servidores pedidos, sem chamar o modelo: um `claude` de passagem dá,
/// no `mcp_status`, as ferramentas de cada servidor que conecta (medido: ~3 s). Sem essa lista a
/// negação não tira as ferramentas que ninguém pediu, e o conector de cards sozinho põe 278 delas no
/// contexto de cada chamada (350 mil tokens, ~US$ 1,40 só no primeiro turno com o Sonnet).
fn learn_tools(cfg: &Config, need: &[&str]) {
    let dir = cfg.data_dir.join("run");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut cmd = crate::brain::command(cfg, &dir);
    cmd.args(["--tools", "Read"])
        .env_remove("ENABLE_CLAUDEAI_MCP_SERVERS");
    let Ok((mut child, mut stdin, rx)) = crate::brain::start(cmd) else {
        return;
    };
    let t0 = std::time::Instant::now();
    let (mut asked, mut polled) = (0, None::<std::time::Instant>);
    while t0.elapsed() < crate::brain::CONNECT_WAIT {
        if polled.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            asked += 1;
            let ask = json!({"type": "control_request", "request_id": format!("leme-t{asked}"),
                "request": {"subtype": "mcp_status"}});
            if writeln!(stdin, "{ask}")
                .and_then(|()| stdin.flush())
                .is_err()
            {
                break;
            }
            polled = Some(std::time::Instant::now());
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(v) if v["type"] == "control_response" => {
                let servers = &v["response"]["response"]["mcpServers"];
                if not_connected(servers, need).is_some() {
                    continue;
                }
                let tools: Vec<String> = servers
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|s| {
                        let server = normalize(s["name"].as_str().unwrap_or_default());
                        s["tools"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|t| t["name"].as_str())
                            .map(move |t| format!("mcp__{server}__{t}"))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                merge(cfg, TOOLS, tools.iter().map(String::as_str).collect());
                break;
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Os servidores da conta que quem usa estas ferramentas não precisa, para o `deniedMcpServers` do
/// `--settings`: negados assim, nem conectam, e as instruções deles não entram no contexto (a
/// negação em `permissions` só tira as ferramentas). O `leme` fica: é o do próprio núcleo.
pub fn unused_servers(cfg: &Config, tools: &[&str]) -> Vec<Value> {
    let need = servers_of(tools);
    cached(cfg)
        .unwrap_or_default()
        .iter()
        .filter(|n| n.as_str() != "leme" && !need.contains(&normalize(n).as_str()))
        .map(|n| json!({"serverName": n}))
        .collect()
}

/// A negação para um trabalhador com estas ferramentas: os outros servidores e, nos dele, as
/// ferramentas que ele não pede. Sem lista, ou sem um dos servidores pedidos nela, espera o
/// `claude mcp list`; se o servidor ainda faltar, o trabalhador não sobe, porque subir sem filtro
/// carrega todos os conectores da conta.
pub fn deny_for(cfg: &Config, tools: &[&str]) -> Res<Vec<String>> {
    let need = servers_of(tools);
    let missing = |names: &[String]| {
        need.iter()
            .find(|n| !names.iter().any(|s| normalize(s) == **n))
            .map(|n| n.to_string())
    };
    let names = match cached(cfg) {
        Some(names) if missing(&names).is_none() => names,
        _ => refresh(cfg)?,
    };
    if let Some(n) = missing(&names) {
        return Err(format!(
            "o conector «{n}» não está na lista de servidores do Claude Code (claude mcp list): \
             confira se ele está ligado na conta"
        )
        .into());
    }
    let mut out = deny(&names, &need);
    // Sem as ferramentas de algum servidor pedido, a negação não as tira do contexto: aprende-as.
    let known = |tools: &[String]| {
        need.iter()
            .all(|n| tools.iter().any(|t| server_of(t) == Some(n)))
    };
    if cfg.backend == crate::config::Backend::Claude
        && !known(&load(&cfg.data_dir, TOOLS).unwrap_or_default())
    {
        learn_tools(cfg, &need);
    }
    out.extend(
        load(&cfg.data_dir, TOOLS)
            .unwrap_or_default()
            .into_iter()
            .filter(|t| {
                server_of(t).is_some_and(|s| need.contains(&s)) && !tools.contains(&t.as_str())
            }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::tests::use_fake_claude;
    use crate::fronts::tests::config;
    use serde_json::json;

    /// O turno e a ação aprovada ao lado dele refazem a lista ao mesmo tempo: nenhum dos dois falha, e
    /// quem lê no meio sempre acha uma lista inteira.
    #[test]
    fn two_threads_save_the_list_at_the_same_time() {
        let cfg = config("conectores-juntos");
        let dir = &cfg.data_dir;
        save(dir, SERVERS, &["claude.ai Slack".into()]).unwrap();
        std::thread::scope(|s| {
            for t in 0..4 {
                s.spawn(move || {
                    for _ in 0..200 {
                        save(dir, SERVERS, &["claude.ai Slack".into(), format!("s{t}")]).unwrap();
                        assert_eq!(load(dir, SERVERS).map(|l| l.len()), Some(2));
                    }
                });
            }
        });
        let left = std::fs::read_dir(dir.join("run")).unwrap().count();
        assert_eq!(left, 1, "sobrou arquivo temporário");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Os nomes como o `init` e o `claude mcp list` os dão viram os das ferramentas, e a negação leva
    /// todos menos o do trabalhador.
    #[test]
    fn the_deny_list_comes_from_the_server_names() {
        for (name, tool) in [
            ("claude.ai Slack", "claude_ai_Slack"),
            ("claude.ai GitHub · URL", "claude_ai_GitHub_URL"),
            ("claude.ai Notas (2)", "claude_ai_Notas_2"),
            ("claude.ai Windsor.ai", "claude_ai_Windsor_ai"),
            ("claude.ai monday.com", "claude_ai_monday_com"),
            ("chrome-devtools", "chrome-devtools"),
            ("ferramentas_locais", "ferramentas_locais"),
        ] {
            assert_eq!(normalize(name), tool, "{name}");
        }
        let names: Vec<String> = ["claude.ai Slack", "claude.ai Notas (2)", "chrome-devtools"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            deny(&names, &["claude_ai_Slack"]),
            ["mcp__chrome-devtools", "mcp__claude_ai_Notas_2"]
        );
        let out = "Checking MCP server health…\n\nclaude.ai Slack: https://mcp.example/slack - ✔ \
                   Connected\nclaude.ai Asana: https://mcp.example/asana - ✘ Failed to connect — \
                   HTTP 410: erro\nlocal: npx local --x - - Not checked (folder not trusted)\n";
        assert_eq!(
            parse_list(out),
            ["claude.ai Slack", "claude.ai Asana", "local"]
        );
    }

    /// Sem cache, o trabalhador espera o `claude mcp list` uma vez e grava a lista; com ela, não
    /// chama de novo; o `init` soma nomes novos; um conector que não está na lista não sobe.
    #[test]
    fn without_a_cache_the_worker_waits_for_the_list_once() {
        use_fake_claude();
        let cfg = config("conectores");
        let calls = || {
            std::fs::read_to_string(cfg.data_dir.join("run/mcp-list.txt"))
                .unwrap_or_default()
                .lines()
                .count()
        };
        assert!(cached(&cfg).is_none());
        let slack = ["mcp__claude_ai_Slack__slack_read_channel"];
        let denied = deny_for(&cfg, &slack).unwrap();
        assert_eq!(
            denied,
            [
                "mcp__cartoes",
                "mcp__claude_ai_Notas_2",
                "mcp__ferramentas-locais",
                // O `mcp_status` do `claude` de passagem ensinou as ferramentas do Slack.
                "mcp__claude_ai_Slack__slack_send_message"
            ]
        );
        assert_eq!(calls(), 1);
        assert_eq!(deny_for(&cfg, &slack).unwrap(), denied);
        assert_eq!(calls(), 1, "com a lista no cache, não chama de novo");

        // O `init` soma um servidor novo e as ferramentas que carregou: as do Slack que o
        // trabalhador não pede vão negadas pelo nome inteiro, a pedida não.
        add_from_init(
            &cfg,
            &json!({"mcp_servers": [{"name": "claude.ai Slack"}, {"name": "claude.ai Novo"}],
                "tools": ["Read", "mcp__claude_ai_Slack__slack_read_channel",
                    "mcp__claude_ai_Slack__slack_send_message", "mcp__claude_ai_Novo__x"]}),
        );
        let denied = deny_for(&cfg, &slack).unwrap();
        assert!(denied.contains(&"mcp__claude_ai_Novo".into()), "{denied:?}");
        assert!(denied.contains(&"mcp__claude_ai_Slack__slack_send_message".into()));
        assert!(
            !denied
                .iter()
                .any(|d| d.ends_with("slack_read_channel") || d.ends_with("Novo__x"))
        );
        assert_eq!(calls(), 1);

        let err = deny_for(&cfg, &["mcp__claude_ai_Outro__x"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("«claude_ai_Outro»"), "{err}");
        assert_eq!(calls(), 2, "faltou o conector: refaz a lista uma vez");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn agy_mcp_list_handles_no_servers_cleanly() {
        crate::brain::tests::use_fake_agy();
        let mut cfg = config("conectores-agy");
        cfg.backend = crate::config::Backend::Agy;
        let names = refresh(&cfg).unwrap();
        assert!(names.is_empty(), "{names:?}");
        assert_eq!(cached(&cfg), Some(Vec::new()));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Sem `ferramentas.json`, o `mcp_status` de um `claude` de passagem dá as ferramentas do
    /// conector, e a negação tira as que o trabalhador não pede, já na primeira vez.
    #[test]
    fn the_tools_of_a_connector_are_learned_from_mcp_status() {
        use_fake_claude();
        let cfg = config("conectores-aprende");
        assert!(load(&cfg.data_dir, TOOLS).is_none());
        let denied = deny_for(&cfg, &["mcp__claude_ai_Slack__slack_read_channel"]).unwrap();
        assert!(denied.contains(&"mcp__claude_ai_Slack__slack_send_message".into()));
        assert!(!denied.iter().any(|d| d.ends_with("slack_read_channel")));
        assert!(load(&cfg.data_dir, TOOLS).is_some_and(|t| t.len() == 2));
        // Os conectores que ninguém usa são negados pelo nome: nem conectam.
        let unused = unused_servers(&cfg, &["mcp__claude_ai_Slack__slack_read_channel"]);
        assert!(unused.contains(&json!({"serverName": "cartoes"})));
        assert!(!unused.contains(&json!({"serverName": "claude.ai Slack"})));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
