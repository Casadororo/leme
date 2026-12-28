//! O `gh` que o leme põe na frente do verdadeiro na sessão de uma melhoria dele (`src/improve.rs`), com o binário
//! de verdade: o que veio da conversa não chega ao `gh`, e o resto chega igual, com a entrada e o código dele.
#![cfg(unix)]

use serde_json::json;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

#[test]
fn the_real_gh_only_gets_what_may_leave() {
    let dir = std::env::temp_dir().join(format!("leme-sigilo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (hooks, bin) = (dir.join("ganchos"), dir.join("bin"));
    for d in [&hooks, &bin] {
        std::fs::create_dir_all(d).unwrap();
    }
    let git = |args: &[&str]| {
        let who = ["-c", "user.name=x", "-c", "user.email=x@example.test"];
        let run = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(who)
            .args(args)
            .output();
        assert!(run.unwrap().status.success(), "{args:?}");
    };
    std::fs::write(dir.join("a.md"), "a lista recolhe\n").unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "a.md"],
        &["commit", "-qm", "init"],
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    ] {
        git(args);
    }
    let seen = dir.join("visto");
    let gh = bin.join("gh");
    std::fs::write(
        &gh,
        format!(
            "#!/bin/sh\n{{ printf '%s|' \"$@\"; cat; }} >'{}'\nexit 7\n",
            seen.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(dir.join("cena.md"), "Operador: o caso da Quimbaya").unwrap();
    std::fs::write(dir.join("brief.md"), "A lista recolhe").unwrap();
    std::fs::write(dir.join("contrato.json"), "{}").unwrap();
    let rule = dir.join("regra.json");
    let body = json!({"clone": dir, "frase": "A lista recolhe", "cena": dir.join("cena.md"),
        "briefing": dir.join("brief.md"), "contrato": dir.join("contrato.json"), "vista": "", "repos": [], "proprio": "dona/remo",
        "ganchos": hooks, "proibidos": dir.join("nada"), "imagens": dir.join("nada")});
    std::fs::write(&rule, body.to_string()).unwrap();
    let run = |what: &str, args: &[&str], typed: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
            .args(["contrato", what])
            .arg(&rule)
            .args(args)
            .env(
                "PATH",
                format!("{}:{}:/usr/bin:/bin", hooks.display(), bin.display()),
            )
            .env("CLAUDE_ENV_FILE", dir.join("ambiente.sh"))
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
        child.wait().unwrap().code()
    };
    let comment = ["pr", "comment", "1", "--body-file", "-"];
    assert_eq!(run("sair", &comment, "da quimbaya"), Some(2));
    assert!(!seen.exists(), "a recusa não chega ao gh");
    assert_eq!(
        run("sair", &comment, "a lista"),
        Some(7),
        "o código é o do gh"
    );
    let got = std::fs::read_to_string(&seen).unwrap();
    assert_eq!(got, "pr|comment|1|--body-file|-|a lista");
    // Quem só lê recebe a entrada direto.
    assert_eq!(run("sair", &["pr", "view", "quimbaya"], "x"), Some(7));
    // O começo da sessão deixa o arquivo que põe o `gh` do leme na frente.
    assert_eq!(run("ligar", &[], r#"{"session_id": "s1"}"#), Some(0));
    let env = std::fs::read_to_string(dir.join("ambiente.sh")).unwrap();
    assert!(
        env.contains("export PATH=") && env.contains("ligado-s1"),
        "{env}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
