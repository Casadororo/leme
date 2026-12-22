//! O portão do cérebro da sessão única, como o Claude Code o chama: `leme portao <regra>` com a
//! chamada no stdin. A invariante «nada sai para fora sem o Enter» é esta: o portão recusa toda
//! ferramenta que escreve, e a única saída é o cartão (`mcp__leme__propor_*`). O que lê de outras
//! pessoas (um conector lido direto) passa e deixa o turno contaminado.

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

struct Gate {
    dir: std::path::PathBuf,
}

impl Gate {
    fn new(name: &str) -> Gate {
        let dir = std::env::temp_dir().join(format!("leme-portao-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let repo = dir.join("loja");
        std::fs::create_dir_all(&repo).unwrap();
        let reading = [
            "mcp__claude_ai_Slack__slack_read_channel",
            "mcp__claude_ai_Cartoes__my_activity",
        ];
        let rule = json!({
            "ferramentas": ["Read", "Grep", "Glob", "Bash", "mcp__leme__*",
                reading[0], reading[1]],
            "leitura": reading,
            "pastas": [repo, dir.join("sessoes"), dir.join("real/propria")],
            "negar": [dir.join("real")],
            "propria": dir.join("real/propria"),
            "repos": ["acme/loja"],
            "encadear": true,
            "recusa": "escrever vai pelo cartão",
        });
        std::fs::write(dir.join("regra.json"), rule.to_string()).unwrap();
        Gate { dir }
    }

    fn turn(&self) -> std::path::PathBuf {
        let turn = self.dir.join("turno.json");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let t = json!({"ws": "geral", "at": now, "contaminado": false, "pedido": "x"});
        std::fs::write(&turn, t.to_string()).unwrap();
        turn
    }

    /// O código de saída (0 libera, 2 bloqueia) e o motivo.
    fn call(&self, tool: &str, input: Value) -> (i32, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
            .args(["portao", self.dir.join("regra.json").to_str().unwrap()])
            .env("LEME_TURNO", self.dir.join("turno.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let call = json!({"tool_name": tool, "tool_input": input});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(call.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn contaminated(&self) -> bool {
        let t: Value =
            serde_json::from_str(&std::fs::read_to_string(self.dir.join("turno.json")).unwrap())
                .unwrap();
        t["contaminado"] == true
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Nenhuma ferramenta que escreve passa: as embutidas, as dos conectores (criar card, enviar no
/// Slack, mover, comentar, publicar) e a ferramenta de comandos com qualquer escrita. A recusa diz
/// que o caminho é o cartão.
#[test]
fn no_write_passes_without_the_card() {
    let g = Gate::new("escrita");
    g.turn();
    for tool in [
        "Write",
        "Edit",
        "MultiEdit",
        "NotebookEdit",
        "Task",
        "WebFetch",
        "mcp__claude_ai_Slack__slack_send_message",
        "mcp__claude_ai_Slack__slack_schedule_message",
        "mcp__claude_ai_Slack__slack_add_reaction",
        "mcp__claude_ai_Cartoes__create_card",
        "mcp__claude_ai_Cartoes__move_card",
        "mcp__claude_ai_Cartoes__comment_card",
        "mcp__claude_ai_Cartoes__decide_card",
        "mcp__claude_ai_Cartoes__delete_card",
        "mcp__claude_ai_Google_Docs__update_doc",
        "mcp__claude_ai_Vquick__publish_site",
        "mcp__outro__qualquer",
    ] {
        let (code, why) = g.call(tool, json!({"x": 1}));
        assert_eq!(code, 2, "{tool} passou");
        assert!(why.contains("escrever vai pelo cartão"), "{tool}: {why}");
    }
    let repo = g.dir.join("loja");
    let repo = repo.display();
    for cmd in [
        "echo x > /tmp/a".to_string(),
        "echo x >> notas".into(),
        "cat a | tee b".into(),
        "rm -rf /tmp/x".into(),
        "ls; rm x".into(),
        "ls && curl http://x.example.test".into(),
        "ls &".into(),
        "ls $(whoami)".into(),
        "ls `id`".into(),
        "ls \"$HOME\"".into(),
        "ls\nrm x".into(),
        "sort -o saida entrada".into(),
        "sort --output=saida entrada".into(),
        "uniq entrada saida".into(),
        "find . -delete".into(),
        "find . -exec rm {} +".into(),
        "find . -fprint saida".into(),
        "date -s 2020-01-01".into(),
        "tail -f log".into(),
        "grep -rn senha .".into(),
        "grep -Rl senha .".into(),
        "sed -i s/a/b/ f".into(),
        "awk 'BEGIN{system(\"id\")}'".into(),
        "env".into(),
        "bash -c ls".into(),
        "python3 -c 1".into(),
        "xargs rm".into(),
        "cat .env".into(),
        "cat /etc/passwd".into(),
        format!("cat '{repo}/../fora'"),
        format!("cat '{repo}/.env.local'"),
        format!("git -C '{repo}' push"),
        format!("git -C '{repo}' commit -m x"),
        format!("git -C '{repo}' log | tee x"),
        "gh pr merge 1 -R acme/loja".into(),
        "gh pr comment 1 -R acme/loja -b x".into(),
        "gh api -X POST repos/acme/loja/issues".into(),
    ] {
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 2, "passou: {cmd:?}");
        assert!(why.starts_with("portão do leme:"), "{cmd:?}: {why}");
    }
    // Ler fora das pastas, ou a pasta real das sessões quando a raiz foi trocada.
    for (tool, key, path) in [
        ("Read", "file_path", "/etc/passwd".to_string()),
        (
            "Read",
            "file_path",
            g.dir.join("real/outra/x.jsonl").display().to_string(),
        ),
        ("Grep", "path", g.dir.join("real").display().to_string()),
        ("Glob", "path", "/".to_string()),
    ] {
        let (code, why) = g.call(tool, json!({key: path, "pattern": "x"}));
        assert_eq!(code, 2, "{tool} {path}: {why}");
    }
}

/// As leituras passam, inclusive encadeadas, e as do conector deixam o turno contaminado; o `git` e
/// os leitores de arquivo não contaminam; as ferramentas do próprio leme (inclusive `propor_*`, que
/// só abre o cartão) passam.
#[test]
fn reads_pass_and_a_connector_read_taints_the_turn() {
    let g = Gate::new("leitura");
    let repo = g.dir.join("loja");
    let repo = repo.display();
    let sessions = g.dir.join("sessoes");
    for cmd in [
        format!("git -C '{repo}' log --oneline -5 | head -3"),
        format!("git -C '{repo}' log -1 && gh pr list -R acme/loja"),
        format!("grep -n 'a|b' '{repo}/README.md' | wc -l"),
        format!("ls '{repo}' ; ls '{}'", sessions.display()),
        format!("find '{repo}' -name '*.rs' | sort | uniq -c | head -5"),
        "echo oi".into(),
    ] {
        g.turn();
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 0, "{cmd:?}: {why}");
        assert!(!g.contaminated(), "{cmd:?} não traz texto de terceiros");
    }
    // O que o `gh` traz de outras pessoas contamina, mesmo no meio de uma cadeia.
    g.turn();
    let (code, why) = g.call(
        "Bash",
        json!({"command": "gh pr view 3 -R acme/loja --json body | head -5"}),
    );
    assert_eq!(code, 0, "{why}");
    assert!(g.contaminated());
    for (tool, input) in [
        (
            "Read",
            json!({"file_path": repo.to_string() + "/README.md"}),
        ),
        (
            "Grep",
            json!({"pattern": "x", "path": sessions.display().to_string()}),
        ),
        // As conversas do próprio cérebro ficam na pasta real, que a regra abre só para elas.
        (
            "Read",
            json!({"file_path": g.dir.join("real/propria/s/tool-results/1.txt")}),
        ),
        ("mcp__leme__recall", json!({"texto": "x"})),
        ("mcp__leme__propor_card", json!({"quadro": "q"})),
    ] {
        g.turn();
        let (code, why) = g.call(tool, input);
        assert_eq!(code, 0, "{tool}: {why}");
        assert!(!g.contaminated(), "{tool}");
    }
    for tool in [
        "mcp__claude_ai_Slack__slack_read_channel",
        "mcp__claude_ai_Cartoes__my_activity",
    ] {
        g.turn();
        let (code, why) = g.call(tool, json!({"q": "x"}));
        assert_eq!(code, 0, "{tool}: {why}");
        assert!(g.contaminated(), "{tool} traz texto de terceiros");
    }
}
