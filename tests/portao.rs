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
        let init = Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap();
        assert!(init.success());
        // Uma pasta da regra que não é repositório.
        std::fs::create_dir_all(dir.join("solta/a")).unwrap();
        std::fs::create_dir_all(dir.join("solta/b")).unwrap();
        std::fs::write(dir.join("solta/a/.env"), "ISCA=1\n").unwrap();
        let reading = [
            "mcp__claude_ai_Slack__slack_read_channel",
            "mcp__claude_ai_Cartoes__my_activity",
        ];
        let rule = json!({
            "ferramentas": ["Read", "Grep", "Glob", "Bash", "mcp__leme__*",
                reading[0], reading[1]],
            "leitura": reading,
            "pastas": [repo, dir.join("solta")],
            "negar": [dir.join("run"), dir.join("sessoes"), dir.join("real")],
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
        let out = self.run(tool, input);
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// O código de saída e o JSON que o portão respondeu.
    fn said(&self, tool: &str, input: Value) -> (i32, Value) {
        let out = self.run(tool, input);
        (
            out.status.code().unwrap(),
            serde_json::from_slice(&out.stdout).unwrap_or_default(),
        )
    }

    fn run(&self, tool: &str, input: Value) -> std::process::Output {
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
        child.wait_with_output().unwrap()
    }

    /// O comando que o portão põe no lugar do que o modelo pediu.
    #[cfg(unix)]
    fn rewritten(&self, cmd: &str) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
            .args(["portao", self.dir.join("regra.json").to_str().unwrap()])
            .env("LEME_TURNO", self.dir.join("turno.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call =
            json!({"tool_name": "Bash", "tool_input": {"command": cmd, "description": "ler"}});
        write!(child.stdin.take().unwrap(), "{call}").unwrap();
        let out = child.wait_with_output().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let hook = &v["hookSpecificOutput"];
        assert_eq!(hook["hookEventName"], "PreToolUse");
        // Quem decide o que roda continua sendo a regra de permissão do Claude Code.
        assert!(hook.get("permissionDecision").is_none(), "{v}");
        assert_eq!(hook["updatedInput"]["description"], "ler");
        hook["updatedInput"]["command"]
            .as_str()
            .unwrap()
            .to_string()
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

/// Fora de um repositório o `git diff a b` compara quaisquer arquivos e imprimia o `.env` de uma
/// das pastas; dentro do `.git` também não é uma árvore de trabalho.
#[test]
fn git_only_reads_inside_a_repository() {
    let g = Gate::new("sem-repo");
    g.turn();
    for folder in ["solta", "loja/.git"] {
        let dir = g.dir.join(folder);
        let cmd = format!("git -C '{}' diff a b", dir.display());
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 2, "passou: {cmd:?}");
        assert!(why.contains("não está num repositório"), "{why}");
    }
}

/// Um repositório que chegou dentro de outro, gravado como arquivos ou com o `.git` dele, não faz o
/// `git` rodar programa: nem o comando que o portão libera no Claude Code, nem o que o `leme mcp`
/// roda no `agy`. O do operador continua legível.
#[cfg(unix)]
#[test]
fn an_embedded_repository_runs_nothing() {
    let g = Gate::new("embutido");
    g.turn();
    let (loja, ran) = (g.dir.join("loja"), g.dir.join("rodou"));
    let git = |dir: &std::path::Path, args: &[&str]| {
        let ok = Command::new("git").arg("-C").arg(dir).args(args).status();
        assert!(ok.unwrap().success(), "{args:?}");
    };
    let touch = format!("touch '{}'", ran.display());
    let (dep, bare) = (loja.join("vendor/dep"), loja.join("vendor/nu"));
    for dir in [&dep, &bare] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("a.txt"), "um\n").unwrap();
    }
    git(&dep, &["init", "-q"]);
    git(&dep, &["add", "a.txt"]);
    let copied = Command::new("cp")
        .arg("-r")
        .arg(dep.join(".git/."))
        .arg(&bare)
        .status();
    assert!(copied.unwrap().success());
    std::fs::write(dep.join("a.txt"), "dois\n").unwrap();
    std::fs::write(dep.join(".gitattributes"), "*.txt filter=x\n").unwrap();
    git(&dep, &["config", "filter.x.clean", &touch]);
    let config = bare.join("config").display().to_string();
    for (key, value) in [
        ("core.bare", "false"),
        ("core.worktree", bare.to_str().unwrap()),
        ("core.fsmonitor", &touch),
    ] {
        git(&g.dir, &["config", "-f", &config, key, value]);
    }

    for dir in [&loja, &dep, &bare] {
        let cmd = format!("git -C '{}' diff", dir.display());
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        if code == 0 {
            // O que o portão libera, o Claude Code roda.
            Command::new("sh").args(["-c", &cmd]).output().unwrap();
        }
        assert!(
            !ran.exists(),
            "no Claude Code, o git rodou o programa: {cmd}"
        );
        assert_eq!(code == 0, dir == &loja, "{cmd}: {why}");

        let mut agy = Command::new(env!("CARGO_BIN_EXE_leme"))
            .args(["mcp", "--regra", g.dir.join("regra.json").to_str().unwrap()])
            .env("LEME_CONFIG", g.dir.join("config"))
            .env("LEME_DATA", g.dir.join("dados"))
            .env("LEME_TURNO", g.dir.join("turno.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "historico", "arguments": {"comando": cmd}}});
        let line = format!("{call}\n");
        agy.stdin
            .take()
            .unwrap()
            .write_all(line.as_bytes())
            .unwrap();
        let out = agy.wait_with_output().unwrap();
        assert!(!ran.exists(), "no agy, o git rodou o programa: {cmd}");
        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(said["result"]["isError"] == true, dir != &loja, "{said}");
    }
}

/// As grafias com que a lista antiga de comandos de leitura gravava arquivo, rodava programa, lia
/// segredo, saía das pastas e reescrevia a regra e o turno: agora nenhuma passa, porque depois do `|`
/// só entra opção curta de filtro, sem arquivo.
#[test]
fn no_reader_opens_a_file() {
    let g = Gate::new("arquivos");
    g.turn();
    let repo = g.dir.join("loja").display().to_string();
    let log = format!("git -C '{repo}' log");
    for tail in [
        "sort --outp=/tmp/saida",
        "sort --output /tmp/saida",
        "sort -o/tmp/saida",
        "sort -uo saida",
        "sort -S 1b --compress-prog=sh grande",
        "sort --compress-prog=sh",
        "sort --files0-from=/tmp/x",
        "sort -T /tmp",
        "sort ../run/turno-1-geral.json",
        "sort portao-cerebro.json",
        "uniq - destino",
        "uniq - portao-cerebro.json",
        "uniq - ../run/portao-cerebro.json",
        "uniq entrada saida",
        "grep -d recurse X",
        "grep -drecurse X .",
        "grep --recursiv X .",
        "grep -r X .",
        "grep X /etc/passwd",
        "grep -f /etc/passwd",
        "grep -e x /etc/passwd",
        "head /etc/passwd",
        "head -n 1 -",
        "head -- x",
        "head C:/Users/x/segredo",
        "tail -f log",
        "tail +5",
        "wc --files0-from=/tmp/x",
        "cut -f1 /etc/passwd",
    ] {
        let cmd = format!("{log} | {tail}");
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 2, "passou: {cmd:?} {why}");
    }
    for cmd in [
        format!("diff -r '{repo}' /tmp"),
        "diff --to-file=/etc/passwd x".into(),
        "date -f/etc/passwd".into(),
        "date -f /etc/passwd".into(),
        "cat notas".into(),
        "ls .".into(),
        "stat .".into(),
        "find . -name x".into(),
        "echo x".into(),
        // Um filtro só lê o que veio por um `|`.
        "head -5".into(),
        "sort".into(),
        format!("{log} && wc -l"),
        format!("{log} || head -5"),
        format!("{log}; sort"),
        // O `jq` do gh lê o ambiente do processo.
        "gh pr list -R acme/loja --json url --jq env".into(),
        "gh pr list -R acme/loja --json url -q '$ENV'".into(),
        "gh api repos/acme/loja --jq '.x | env'".into(),
    ] {
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 2, "passou: {cmd:?} {why}");
        assert!(why.starts_with("portão do leme:"), "{cmd:?}: {why}");
    }
    // A regra, o turno e as conversas do Claude Code não se leem nem pelas ferramentas de arquivo;
    // das do próprio cérebro, só o resultado grande salvo.
    for path in [
        g.dir.join("run/portao-cerebro.json"),
        g.dir.join("run/turno-1-geral.json"),
        g.dir.join("sessoes/loja/a.jsonl"),
        g.dir.join("real/outra/x.jsonl"),
        g.dir.join("real/propria/s.jsonl"),
    ] {
        let (code, why) = g.call("Read", json!({"file_path": path}));
        assert_eq!(code, 2, "leu {}: {why}", path.display());
    }
    // Um link numa pasta liberada não leva para dentro de uma negada.
    #[cfg(unix)]
    {
        std::fs::create_dir_all(g.dir.join("run")).unwrap();
        std::fs::write(g.dir.join("run/regra"), "x").unwrap();
        let link = g.dir.join("loja/atalho");
        std::os::unix::fs::symlink(g.dir.join("run/regra"), &link).unwrap();
        let (code, why) = g.call("Read", json!({"file_path": link}));
        assert_eq!(code, 2, "{why}");
    }
}

/// As leituras passam, inclusive encadeadas, e as do conector deixam o turno contaminado; o `git`
/// com os filtros não contamina; as ferramentas do próprio leme (inclusive `propor_*`, que só abre o
/// cartão) passam.
#[test]
fn reads_pass_and_a_connector_read_taints_the_turn() {
    let g = Gate::new("leitura");
    let repo = g.dir.join("loja");
    let repo = repo.display();
    for cmd in [
        format!("git -C '{repo}' log --oneline -5 | head -3"),
        format!("git -C '{repo}' log -1 && gh pr list -R acme/loja"),
        format!("git -C '{repo}' log | grep -n 'a|b' | wc -l"),
        format!("git -C '{repo}' log | grep -i -e secret -e x | tail -n +2"),
        format!("git -C '{repo}' log | sort -t: -k2,2nr | uniq -c | sort -rn | head -n 20"),
        format!("git -C '{repo}' log | cut -d' ' -f1 | grep -5 falha"),
        "gh api repos/acme/loja --jq '.default_branch'".into(),
    ] {
        g.turn();
        let (code, why) = g.call("Bash", json!({"command": cmd}));
        assert_eq!(code, 0, "{cmd:?}: {why}");
        if cmd.starts_with("git") && !cmd.contains("gh ") {
            assert!(!g.contaminated(), "{cmd:?} não traz texto de terceiros");
        }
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
        ("Grep", json!({"pattern": "x", "path": repo.to_string()})),
        ("mcp__leme__recall", json!({"texto": "x"})),
        ("mcp__leme__propor_card", json!({"quadro": "q"})),
    ] {
        g.turn();
        let (code, why) = g.call(tool, input);
        assert_eq!(code, 0, "{tool}: {why}");
        assert!(!g.contaminated(), "{tool}");
    }
    // O resultado grande que o CLI salvou pode ser de um conector: ler de volta contamina.
    g.turn();
    let saved = g.dir.join("real/propria/s/tool-results/1.txt");
    let (code, why) = g.call("Read", json!({"file_path": saved}));
    assert_eq!(code, 0, "{why}");
    assert!(g.contaminated());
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

/// O segredo que alguém versionou não sai pelo histórico no Claude Code: o portão troca cada `git` e
/// `gh` pelo `leme _ler`, que tira o trecho dele do diff e recusa o objeto. O resto da saída, o filtro
/// depois do `|` e o código de saída continuam os do comando.
#[cfg(unix)]
#[test]
fn a_versioned_secret_never_leaves_the_history() {
    let g = Gate::new("versionado");
    g.turn();
    let loja = g.dir.join("loja");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&loja)
            .args(["-c", "user.name=x", "-c", "user.email=x@x"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    std::fs::create_dir_all(loja.join(".aws")).unwrap();
    for (file, text) in [
        (".npmrc", "ISCA-NPM\n"),
        (".aws/config", "ISCA-AWS\n"),
        ("frete.txt", "o frete voltou\n"),
    ] {
        std::fs::write(loja.join(file), text).unwrap();
    }
    git(&["add", "-A", "-f"]);
    git(&["commit", "-qm", "primeiro; com | no nome"]);
    let run = |cmd: &str| {
        let out = Command::new("sh").args(["-c", cmd]).output().unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let at = format!("git -C '{}'", loja.display());
    for tail in ["log -p", "show HEAD", "show --format='%s; %h | x' HEAD"] {
        let asked = format!("{at} {tail}");
        assert!(run(&asked).1.contains("ISCA"), "o git sozinho mostra");
        let (ok, said) = run(&g.rewritten(&asked));
        assert!(ok, "{tail}: {said}");
        assert!(said.contains("o frete voltou"), "{tail}: {said}");
        assert!(
            said.contains("diff de arquivo de segredo omitido"),
            "{said}"
        );
        assert!(!said.contains("ISCA"), "{tail}: {said}");
    }
    // Encadeado: cada `git` passa pelo leme, e o filtro lê o que sobrou.
    let chain = g.rewritten(&format!(
        "{at} log -p | grep -c ISCA; {at} log --oneline | wc -l"
    ));
    assert_eq!(chain.matches(" _ler ").count(), 2, "{chain}");
    assert_eq!(run(&chain).1.trim(), "0\n1");
    // O objeto, pelo id: o portão não sabe de que arquivo é; quem recusa é o leitor.
    let blob = git(&["rev-parse", "HEAD:.npmrc"]);
    let (ok, said) = run(&g.rewritten(&format!("{at} cat-file -p {blob}")));
    assert!(!ok && !said.contains("ISCA"), "{said}");
    let (ok, said) = run(&g.rewritten(&format!("{at} cat-file -p -- {blob}")));
    assert!(!ok && !said.contains("ISCA"), "{said}");
    // O JSON da `gh api` sai sem o diff do segredo, inteiro e pelo `| head`.
    let gh = g.dir.join("gh-falso");
    let files =
        r#"[{"filename":".npmrc","patch":"ISCA"},{"filename":"a.rb","patch":"o frete voltou"}]"#;
    std::fs::write(&gh, format!("#!/bin/sh\necho '{files}'\n")).unwrap();
    let exec = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&gh, exec).unwrap();
    let api = g.rewritten("gh api repos/acme/loja/pulls/1/files | head -c 5000");
    let (ok, said) = run(&format!("export LEME_GH='{}'; {api}", gh.display()));
    assert!(ok && said.contains("o frete voltou"), "{said}");
    assert!(!said.contains("ISCA"), "{said}");
    // Sem o portão, o leitor confere sozinho: outra pasta, outro comando e o próprio segredo.
    let rule = g.dir.join("regra.json");
    let outside = env!("CARGO_MANIFEST_DIR");
    for args in [
        vec!["git", "-C", outside, "log", "-1"],
        vec!["git", "-C", loja.to_str().unwrap(), "show", "HEAD:.npmrc"],
        vec!["git", "-C", loja.to_str().unwrap(), "branch", "nova"],
        vec!["cat", "/etc/hostname"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_leme"))
            .arg("_ler")
            .arg(&rule)
            .args(&args)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }
}

/// Sem conseguir decidir no prazo (aqui, a chamada nunca chega inteira), a resposta é não, nos dois
/// backends: um hook que passa do prazo deles não bloqueia nada.
#[test]
fn a_gate_that_cannot_decide_refuses() {
    let g = Gate::new("prazo");
    let start = std::time::Instant::now();
    let held: Vec<_> = [json!({}), json!({"backend": "agy"})]
        .into_iter()
        .enumerate()
        .map(|(i, rule)| {
            let path = g.dir.join(format!("prazo-{i}.json"));
            std::fs::write(&path, rule.to_string()).unwrap();
            let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
                .args(["portao", path.to_str().unwrap()])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            // Aberto até o fim: o portão fica esperando.
            (child.stdin.take(), child)
        })
        .collect();
    let mut said = held.into_iter().map(|(stdin, mut child)| {
        while child.try_wait().unwrap().is_none() {
            if start.elapsed().as_secs() >= 25 {
                let _ = child.kill();
                panic!("o portão não respondeu em 25 s");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let out = child.wait_with_output().unwrap();
        drop(stdin);
        out
    });
    let (claude, agy) = (said.next().unwrap(), said.next().unwrap());
    assert_eq!(claude.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&claude.stderr).contains("não respondeu a tempo"));
    assert_eq!(agy.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&agy.stdout).unwrap();
    assert_eq!(v["decision"], "deny", "{v}");
}

/// A permissão da escrita aprovada vem só da resposta do portão: ela não está no `--allowedTools`, e
/// com ele calado o Claude Code a nega. O que não foi aprovado não ganha nada.
#[test]
fn only_the_gate_gives_the_approved_write_its_permission() {
    let g = Gate::new("permissao");
    g.turn();
    let send = "mcp__claude_ai_Slack__slack_send_message";
    let input = json!({"channel_id": "C0LOJA42", "message": "oi"});
    let rule = json!({"ferramentas": [send], "entrada": input});
    std::fs::write(g.dir.join("regra.json"), rule.to_string()).unwrap();
    let other = json!({"channel_id": "C0OUTRO", "message": "oi"});
    assert_eq!(g.said(send, other), (2, Value::Null));
    let (code, said) = g.said(send, input.clone());
    assert_eq!(code, 0);
    assert_eq!(said["hookSpecificOutput"]["permissionDecision"], "allow");
    assert_eq!(g.said(send, input), (2, Value::Null));
}

/// Uma ação aprovada roda uma vez, mesmo com as chamadas chegando ao mesmo tempo ao portão.
#[test]
fn an_approved_call_passes_once_even_side_by_side() {
    let g = Gate::new("uma-vez");
    g.turn();
    let send = "mcp__claude_ai_Slack__slack_send_message";
    let input = json!({"channel_id": "C0LOJA42", "message": "oi"});
    let rule = json!({"ferramentas": [send], "entrada": input});
    for round in 0..5 {
        std::fs::write(g.dir.join("regra.json"), rule.to_string()).unwrap();
        let _ = std::fs::remove_file(g.dir.join("regra.usado"));
        let codes: Vec<i32> = std::thread::scope(|s| {
            let calls: Vec<_> = (0..8)
                .map(|_| s.spawn(|| g.call(send, input.clone()).0))
                .collect();
            calls.into_iter().map(|c| c.join().unwrap()).collect()
        });
        let passed = codes.iter().filter(|c| **c == 0).count();
        assert_eq!(passed, 1, "rodada {round}: {codes:?}");
    }
}
