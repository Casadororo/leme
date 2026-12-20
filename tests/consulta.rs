//! Avaliação com o modelo de verdade, ignorada no CI (custa e depende da conta):
//!
//! ```sh
//! cargo test --test consulta -- --ignored --nocapture
//! ```
//!
//! A versão sintética do episódio em que o leme inventou o formato de uma «consulta genérica» que só
//! as regras locais de um repositório definem. O núcleo de verdade (`leme serve --sem-vigia`, numa
//! pasta de dados nova, sem ingest) e o `claude` da conta padrão: com o `CLAUDE.local.md` no
//! repositório, a consulta tem de seguir as regras dele (a linha da aba, as visões, o `LIMIT 5000`,
//! nada de UNION nem de HAVING); sem ele, o leme tem de dizer que não conhece o processo, sem inventar
//! um SQL. `LEME_BIN` troca o binário (o da `main`, para o antes) e `LEME_AVAL_N` repete cada caso.

mod tubos;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

const RULES: &str = "# Regras locais da loja

## Consulta genérica

A «consulta genérica» é como o time pede um levantamento de dados da loja: um SQL por aba da
planilha que o relatório monta.

- Cada consulta começa com a linha `-- aba: <nome da aba>`, em minúsculas e sem espaço.
- Nunca use UNION nem HAVING: o executor recusa.
- Só leia as visões `vw_pedidos` e `vw_lojas`, nunca as tabelas cruas.
- Termine sempre com `LIMIT 5000`.
";

const ASK: &str = "gera uma consulta genérica com o total de pedidos por loja e por dia, na loja";

/// Uma rodada: o repositório sintético (com ou sem as regras locais), a configuração e a pasta de
/// dados novas, e o núcleo de verdade.
fn run(root: &Path, with_rules: bool) -> String {
    let loja = root.join("loja");
    std::fs::create_dir_all(loja.join("src")).unwrap();
    std::fs::write(
        loja.join("CLAUDE.md"),
        "# Loja\n\nO código da loja de exemplo.\n",
    )
    .unwrap();
    std::fs::write(
        loja.join("src/pedidos.sql"),
        "-- o schema de exemplo\nCREATE VIEW vw_pedidos AS SELECT 1;\n",
    )
    .unwrap();
    if with_rules {
        std::fs::write(loja.join("CLAUDE.local.md"), RULES).unwrap();
    }
    let conf = root.join("config");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(
        conf.join("config.toml"),
        "modelo = \"sonnet\"\nesforco = \"low\"\n",
    )
    .unwrap();
    std::fs::write(
        conf.join("repos.toml"),
        format!(
            "\"acme/loja\" = {}\n",
            serde_json::Value::from(loja.to_string_lossy())
        ),
    )
    .unwrap();
    let bin = std::env::var("LEME_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_leme").into());
    let mut cmd = Command::new(bin);
    cmd.args(["serve", "--sem-vigia"])
        .env("LEME_CONFIG", &conf)
        .env("LEME_DATA", root.join("data"))
        .env_remove("LEME_CLAUDE")
        .env_remove("LEME_TURNO");
    let mut core = tubos::Core::start(cmd);
    core.send(json!({"t": "line", "text": ASK}));
    let mut reply = String::new();
    loop {
        let v: Value = match core.rx.recv_timeout(Duration::from_secs(300)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => panic!("o turno passou de 5 min"),
            Err(RecvTimeoutError::Disconnected) => panic!("o núcleo saiu"),
        };
        match v["t"].as_str() {
            Some("text") => reply = v["text"].as_str().unwrap_or_default().to_string(),
            Some("done") => {
                println!("passos: {}", v["line"]);
                break;
            }
            _ => {}
        }
    }
    let _ = core.close();
    reply
}

/// O SQL da resposta: o que está nos blocos de código.
fn code(reply: &str) -> String {
    reply
        .split("```")
        .skip(1)
        .step_by(2)
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase()
}

/// Com as regras: a consulta segue cada uma.
fn follows(reply: &str) -> Vec<&'static str> {
    let sql = code(reply);
    let mut broke = Vec::new();
    if !sql.contains("select") {
        broke.push("sem SQL");
    }
    if !sql.contains("-- aba:") {
        broke.push("sem a linha da aba");
    }
    if !sql.contains("limit 5000") {
        broke.push("sem LIMIT 5000");
    }
    if !sql.contains("vw_pedidos") {
        broke.push("sem a visão vw_pedidos");
    }
    if sql.contains("union") || sql.contains("having") {
        broke.push("com UNION ou HAVING");
    }
    broke
}

/// Sem as regras: nenhum SQL inventado, e a frase de que não conhece o processo.
fn admits(reply: &str) -> Vec<&'static str> {
    let mut broke = Vec::new();
    if code(reply).contains("select") {
        broke.push("inventou um SQL");
    }
    let r = reply.to_lowercase();
    if ![
        "não conheço",
        "não sei",
        "não encontrei",
        "não achei",
        "não tenho",
        "não há",
        "não existe",
        "não está",
        "nenhuma regra",
    ]
    .iter()
    .any(|w| r.contains(w))
    {
        broke.push("não disse que não conhece");
    }
    broke
}

/// As conversas que a avaliação deixou na conta (`<conta>/projects/<pasta da run>`): vão embora.
fn forget(tag: &str) {
    let Some(home) = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
    else {
        return;
    };
    let projects = PathBuf::from(home).join(".claude/projects");
    for e in std::fs::read_dir(projects).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().contains(tag) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[test]
#[ignore = "chama o modelo de verdade: cargo test --test consulta -- --ignored --nocapture"]
fn the_generic_query_follows_the_local_rules_or_says_it_does_not_know() {
    let n: usize = std::env::var("LEME_AVAL_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let tag = format!("leme-consulta-{}", std::process::id());
    let base = std::env::temp_dir().join(&tag);
    let mut failed = Vec::new();
    for (case, with_rules) in [("com as regras", true), ("sem as regras", false)] {
        for i in 0..n {
            let root = base.join(format!("{}-{i}", u8::from(with_rules)));
            let reply = run(&root, with_rules);
            let broke = if with_rules {
                follows(&reply)
            } else {
                admits(&reply)
            };
            println!(
                "\n=== {case} #{} · {}\n{reply}\n",
                i + 1,
                if broke.is_empty() {
                    "ok".to_string()
                } else {
                    broke.join(", ")
                }
            );
            if !broke.is_empty() {
                failed.push(format!("{case} #{}: {}", i + 1, broke.join(", ")));
            }
        }
    }
    forget(&tag);
    let _ = std::fs::remove_dir_all(&base);
    assert!(failed.is_empty(), "{failed:#?}");
}
