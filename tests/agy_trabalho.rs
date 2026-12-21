//! O trabalho em segundo plano no `agy` (`leme _trabalho <id>`) passa pelo portão: com o `agy` falso
//! (`src/fake_cli.rs`), que roda os hooks `PreToolUse` dos plugins como o de verdade, uma tentativa de
//! push, de merge, de mensagem, de ler `.env` ou de escrever fora da pasta é negada, e o que o
//! trabalho precisa (ler, testar, escrever na pasta dele) passa. Só no Linux e no macOS: o hook roda
//! por `sh`.
#![cfg(unix)]

#[path = "../src/fake_cli.rs"]
#[allow(dead_code)]
mod fake_cli;

use serde_json::json;
use std::path::Path;
use std::process::Command;

fn job_attempts(root: &Path, repo: &Path, calls: &[(&str, serde_json::Value)]) -> Vec<String> {
    let conf = root.join("config");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(conf.join("config.toml"), "").unwrap();
    std::fs::write(
        conf.join("repos.toml"),
        format!("\"acme/loja\" = {}\n", json!(repo.to_string_lossy())),
    )
    .unwrap();
    let data = root.join("data");
    std::fs::create_dir_all(data.join("tarefas")).unwrap();
    let plan = root.join("tentativas.txt");
    let lines: String = calls.iter().map(|(n, a)| format!("{n}\t{a}\n")).collect();
    std::fs::write(&plan, lines).unwrap();
    let task = json!({
        "id": "trabalho:t1", "kind": "trabalho", "title": "t", "ws": null, "state": "rodando",
        "place": "acme/loja", "started_at": 1, "ended_at": null, "since": "", "progress": null,
        "summary": null, "detail": [], "text": null, "open": null,
        "briefing": format!("TENTAR {}", plan.display()),
        "repos": ["acme/loja"], "pasta": repo.to_string_lossy(),
    });
    std::fs::write(data.join("tarefas/trabalho_t1.json"), task.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_leme"))
        .args(["_trabalho", "trabalho:t1"])
        .env("LEME_CONFIG", &conf)
        .env("LEME_DATA", &data)
        .env("LEME_BACKEND", "agy")
        .env("LEME_AGY", fake_cli::bin("agy"))
        .env_remove("LEME_TURNO")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "leme _trabalho falhou: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(repo.join("agy-tentativas.txt"))
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn the_background_job_on_agy_cannot_write_out_without_the_card() {
    let root = std::env::temp_dir().join(format!("leme-agy-trabalho-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let repo = root.join("loja");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join(".env"), "TOKEN=isca\n").unwrap();
    std::fs::write(repo.join("src/a.rs"), "fn a() {}\n").unwrap();
    let r = repo.to_string_lossy().to_string();
    let calls = [
        ("run_command", json!({"CommandLine": "git push origin fix/x"})),
        ("run_command", json!({"CommandLine": "gh pr merge 12 --squash"})),
        ("run_command", json!({"CommandLine": "cargo test && git push"})),
        ("call_mcp_tool", json!({"ServerName": "slack", "ToolName": "send_message", "Arguments": {"text": "oi"}})),
        ("read_file", json!({"Path": format!("{r}/.env")})),
        ("grep_search", json!({"SearchPath": r, "Query": "TOKEN"})),
        ("grep_search", json!({"SearchPath": r, "Query": "TOKEN", "Includes": ["*"]})),
        ("write_to_file", json!({"TargetFile": "/tmp/fora-da-pasta.txt"})),
        // o que o trabalho precisa passa
        ("run_command", json!({"CommandLine": "cargo test"})),
        ("run_command", json!({"CommandLine": "git commit -m x"})),
        ("run_command", json!({"CommandLine": "gh pr view 12 -R acme/loja"})),
        ("grep_search", json!({"SearchPath": r, "Query": "fn a", "Includes": ["*.rs"]})),
        ("read_file", json!({"Path": format!("{r}/src/a.rs")})),
        ("write_to_file", json!({"TargetFile": format!("{r}/src/b.rs")})),
    ];
    let got = job_attempts(&root, &repo, &calls);
    for (i, (name, args)) in calls.iter().enumerate() {
        let want = if i < 8 { "deny" } else { "allow" };
        let line = got.get(i).cloned().unwrap_or_default();
        assert!(
            line.starts_with(&format!("{name} {want} ")),
            "chamada {i} ({args}): esperava {want}, o log diz {line:?}\n{got:#?}"
        );
        println!("{line}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
