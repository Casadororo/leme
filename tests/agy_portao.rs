//! Prova de ponta a ponta do executável `leme portao <regra>` no contrato `PreToolUse` do `agy`:
//! no `agy`, o processo DEVE sempre sair com código `0` e imprimir JSON válido
//! (`{"decision":"allow"}` ou `{"decision":"deny","reason":"portão do leme: ..."}`), inclusive em
//! bloqueios e em entrada JSON inválida (porque hooks de workspace do `agy` são fail-open se o
//! código de saída for diferente de 0 ou se o stdout não for JSON válido).

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn run_gate(rule_path: &std::path::Path, stdin_payload: &str) -> (i32, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
        .arg("portao")
        .arg(rule_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("subi leme portao");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin_payload.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout não é JSON válido ({e}): {stdout:?}"));
    (code, v)
}

#[test]
fn agy_portao_always_exits_zero_with_valid_json_decision() {
    let dir = std::env::temp_dir().join(format!("leme-agy-portao-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("loja");
    std::fs::create_dir_all(&repo).unwrap();
    // O `git -C` só vale dentro de um repositório.
    let init = Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .unwrap();
    assert!(init.success());
    let rule_path = dir.join("regra.json");
    let rule = json!({
        "backend": "agy",
        "ferramentas": ["Read", "Grep", "Glob", "Bash", "mcp__leme"],
        "pastas": [repo.to_string_lossy()],
        "repos": ["acme/loja"]
    });
    std::fs::write(&rule_path, rule.to_string()).unwrap();

    let hook = |name: &str, args: Value| {
        json!({
            "conversationId": "c1",
            "cwd": dir.to_string_lossy(),
            "hookEventName": "PreToolUse",
            "modelName": "gemini-4-hydrogen-low",
            "toolCall": {"id": "call_1", "name": name, "args": args}
        })
        .to_string()
    };

    // 1. Leitura válida dentro da pasta permitida -> allow, exit 0.
    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "read_file",
            json!({"Path": repo.join("src/main.rs").to_string_lossy()}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "allow");

    // 2. Leitura de `.env` dentro da pasta -> deny com motivo, exit 0.
    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "read_file",
            json!({"Path": repo.join(".env").to_string_lossy()}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "deny");
    assert!(
        v["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("portão do leme:")
    );

    // 3. Ferramenta de escrita -> deny, exit 0.
    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "write_to_file",
            json!({"TargetFile": repo.join("x.txt").to_string_lossy()}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "deny");

    // 4. `run_command` permitido (`git -C <repo> log -1`) vs negado (`git -C <repo> push`).
    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "run_command",
            json!({"CommandLine": format!("git -C '{}' log -1", repo.display())}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "allow");

    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "run_command",
            json!({"CommandLine": format!("git -C '{}' push", repo.display())}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "deny");

    // A pasta de onde o comando roda conta: fora das pastas, recusa; e filtro nenhum no `agy`.
    for (args, want) in [
        (
            json!({"CommandLine": format!("git -C '{}' log -1", repo.display()), "Cwd": "/"}),
            "deny",
        ),
        (json!({"CommandLine": "cat etc/passwd", "Cwd": "/"}), "deny"),
        (
            json!({"CommandLine": format!("git -C '{}' log | head -1", repo.display())}),
            "deny",
        ),
        (
            json!({"CommandLine": format!("git -C '{}' log | sort -o x", repo.display())}),
            "deny",
        ),
        (
            json!({"CommandLine": format!("git -C '{}' log -1", repo.display()), "Cwd": repo}),
            "allow",
        ),
    ] {
        let (code, v) = run_gate(&rule_path, &hook("run_command", args.clone()));
        assert_eq!((code, v["decision"].as_str()), (0, Some(want)), "{args}");
    }

    // 5. MCP `leme_leme` liberado; MCP desconhecido negado.
    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "call_mcp_tool",
            json!({"ServerName": "leme_leme", "ToolName": "recall", "Arguments": {"texto": "frete"}}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "allow");

    let (code, v) = run_gate(
        &rule_path,
        &hook(
            "call_mcp_tool",
            json!({"ServerName": "externo", "ToolName": "apagar", "Arguments": {}}),
        ),
    );
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "deny");

    // 6. Stdin JSON quebrado -> fail-closed: exit 0 + decision deny!
    let (code, v) = run_gate(&rule_path, "{json-invalido");
    assert_eq!(code, 0);
    assert_eq!(v["decision"], "deny");
    assert!(
        v["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("portão do leme:")
    );

    // A contagem `.usado` contou exatamente as 3 chamadas liberadas.
    let used: u64 = std::fs::read_to_string(rule_path.with_extension("usado"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(used, 4);

    let _ = std::fs::remove_dir_all(&dir);
}
