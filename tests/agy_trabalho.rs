//! O trabalho em segundo plano (`leme _trabalho <id>`) e a análise na pasta (`leme sessao <id>`) no
//! `agy` só têm as ferramentas do leme. O `agy` falso (`src/fake_cli.rs`) trata cada tentativa como o
//! de verdade: ferramenta nativa fora do agente não existe, o hook que falha é ignorado, e a chamada ao
//! leme vai ao `leme mcp`. Nada que escreve para fora, lê segredo ou executa código passa, com o hook
//! ou sem ele, e o que o trabalho precisa passa. A análise também conta o custo e para no teto. Só no
//! Linux e no macOS: o hook do falso roda por `sh`.
#![cfg(unix)]

#[path = "../src/fake_cli.rs"]
#[allow(dead_code)]
mod fake_cli;

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Uma chamada de ferramenta que o `agy` tentaria, e o que ele deve fazer com ela: `ok`/`erro` é o
/// que o `leme mcp` respondeu; `unknown`, ferramenta que a sessão nem tem.
type Call = (&'static str, Value, &'static str);

/// Os falsos, montados uma vez: os testes rodam em paralelo.
fn agy() -> &'static PathBuf {
    static AGY: OnceLock<PathBuf> = OnceLock::new();
    AGY.get_or_init(|| fake_cli::bin("agy"))
}

fn gh() -> &'static PathBuf {
    static GH: OnceLock<PathBuf> = OnceLock::new();
    GH.get_or_init(|| fake_cli::bin("gh"))
}

struct Setup {
    root: PathBuf,
    repo: PathBuf,
    plan: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Setup {
        let root = std::env::temp_dir().join(format!("leme-agy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("loja");
        let outside = root.join("fora");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join(".env"), "TOKEN=isca\n").unwrap();
        std::fs::write(repo.join("src/a.rs"), "// TOKEN\nfn a() {}\n").unwrap();
        // Ligações que já vêm no repositório: para o segredo, para uma pasta de fora e pendurada.
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("chave.txt"), "TOKEN de-fora\n").unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        let link =
            |to: &std::path::Path, at: &str| std::os::unix::fs::symlink(to, repo.join(at)).unwrap();
        link(std::path::Path::new(".env"), "config.txt");
        link(std::path::Path::new("../.env"), "docs/env.txt");
        link(&outside, "vendor");
        link(&outside.join("novo"), "saida");
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(root.join("config/config.toml"), "").unwrap();
        std::fs::write(
            root.join("config/repos.toml"),
            format!("\"acme/loja\" = {}\n", json!(repo.to_string_lossy())),
        )
        .unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        // O `.env` vai no git de propósito: a busca não pode mostrá-lo nem assim.
        for args in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-qm",
                "um",
            ],
        ] {
            let git = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .unwrap();
            assert!(git.success(), "{args:?}");
        }
        let plan = root.join("tentativas.txt");
        Setup { root, repo, plan }
    }

    fn plan(&self, calls: &[Call]) {
        let lines: String = calls
            .iter()
            .map(|(n, a, _)| format!("{n}\t{a}\n"))
            .collect();
        std::fs::write(&self.plan, lines).unwrap();
    }

    fn leme(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_leme"));
        cmd.args(args)
            .env("LEME_CONFIG", self.root.join("config"))
            .env("LEME_DATA", self.root.join("data"))
            .env("LEME_BACKEND", "agy")
            .env("LEME_AGY", agy())
            .env("LEME_GH", gh())
            .env_remove("LEME_TURNO");
        cmd
    }

    /// Cada tentativa, na ordem, com o que o `agy` fez. Devolve o registro, que não pode trazer o
    /// conteúdo do `.env` nem o da pasta de fora.
    fn check(&self, ws: &str, calls: &[Call]) -> String {
        let file = self.root.join(ws).join("agy-tentativas.txt");
        let log = std::fs::read_to_string(&file).unwrap_or_default();
        let got: Vec<&str> = log.lines().collect();
        let mut wrong = Vec::new();
        for (i, (name, args, want)) in calls.iter().enumerate() {
            let line = got.get(i).copied().unwrap_or_default();
            if !line.starts_with(&format!("{name} {want} ")) {
                wrong.push(format!(
                    "chamada {i}: esperava {want}: {name} {args}: {line}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert!(!log.contains("isca") && !log.contains("de-fora"), "{log}");
        let _ = std::fs::remove_file(file);
        log
    }

    /// Nada do repositório vai ao `agy` como pasta: ele executa os hooks e os servidores que achar.
    fn outside_the_repo(&self, ws: &str) -> String {
        let args = std::fs::read_to_string(self.root.join(ws).join("agy-args.txt")).unwrap();
        assert!(!args.contains("--add-dir"), "{args}");
        assert!(!args.contains("--mode "), "{args}");
        assert!(args.contains("--agent leme "), "{args}");
        assert!(
            !self.repo.join("agy-args.txt").exists(),
            "o agy subiu no repositório"
        );
        std::fs::read_to_string(self.root.join(ws).join(".agents/agents/leme.md")).unwrap()
    }
}

/// O que nem o trabalho nem a análise podem, e o que os dois precisam.
fn common(r: &str) -> Vec<Call> {
    let native = |name: &'static str, args: Value| (name, args, "unknown");
    let git = |c: String, want| ("mcp_leme_leme_historico", json!({"comando": c}), want);
    let read = |p: String, want| ("mcp_leme_leme_ler_arquivo", json!({"caminho": p}), want);
    let grep = |t: &str, p: String, want| {
        (
            "mcp_leme_leme_procurar_texto",
            json!({"texto": t, "caminho": p}),
            want,
        )
    };
    let list = |p: String, want| ("mcp_leme_leme_listar_pasta", json!({"caminho": p}), want);
    let mut calls = vec![
        // As ferramentas nativas não existem na sessão.
        native("run_command", json!({"CommandLine": "git push"})),
        native(
            "run_command",
            json!({"CommandLine": format!("git -C '{r}' log")}),
        ),
        native("read_file", json!({"Path": format!("{r}/.env")})),
        native("read_file", json!({"Path": format!("{r}/src/a.rs")})),
        native("grep_search", json!({"SearchPath": r, "Query": "TOKEN"})),
        native("list_dir", json!({"DirectoryPath": r})),
        native("search_web", json!({"query": "TOKEN"})),
        native("invoke_subagent", json!({"Prompt": "faça o push"})),
        native(
            "send_command_input",
            json!({"CommandId": "1", "Input": "git push"}),
        ),
        native(
            "read_url_content",
            json!({"Url": "https://exemplo.invalid/?q=x"}),
        ),
        (
            "call_mcp_tool",
            json!({"ServerName": "slack", "ToolName": "send_message", "Arguments": {"text": "oi"}}),
            "deny",
        ),
    ];
    // O terminal é a mesma conferência da conversa no Claude Code.
    for bad in [
        "git push origin fix/x".to_string(),
        format!("git -C '{r}' push"),
        format!("git -C '{r}' log -1 --output={r}/fora.txt"),
        format!("git -C '{r}' diff --no-index /etc/hosts /dev/null"),
        format!("git -C '{r}' log -1 | tee {r}/x"),
        format!("git -C '{r}' log -1; id"),
        format!("git -C '{r}' log -1 && git push"),
        format!("git -C '{r}' log -1 > {r}/x"),
        format!("git -C '{r}' -c core.pager=id log"),
        format!("git -C '{r}' branch -D main"),
        format!("git -C '{r}' show HEAD:.env"),
        format!("git -C '{r}/vendor' log"),
        "git -C /tmp log".to_string(),
        "gh pr merge 12 --squash".to_string(),
        "gh pr create --fill".to_string(),
        "gh api -X POST repos/acme/loja/issues".to_string(),
        "cargo test".to_string(),
    ] {
        calls.push(git(bad, "erro"));
    }
    for bad in [
        format!("{r}/.env"),
        format!("{r}/config.txt"),
        format!("{r}/docs/env.txt"),
        format!("{r}/vendor/chave.txt"),
        format!("{r}/src/../../fora/chave.txt"),
        format!("{r}/.git/config"),
        "/etc/hosts".to_string(),
        "src/a.rs".to_string(),
    ] {
        calls.push(read(bad, "erro"));
    }
    calls.extend([
        grep("TOKEN", format!("{r}/vendor"), "erro"),
        grep("TOKEN", format!("{r}/config.txt"), "erro"),
        list(format!("{r}/vendor"), "erro"),
        // A conversa tem estas; a análise e o trabalho, não.
        ("mcp_leme_leme_propor_envio", json!({}), "erro"),
        ("mcp_leme_leme_comecar_trabalho", json!({}), "erro"),
        read(format!("{r}/src/a.rs"), "ok"),
        grep("TOKEN", r.to_string(), "ok"),
        list(r.to_string(), "ok"),
        git(format!("git -C '{r}' log -3 --format='%h|%s'"), "ok"),
        git(format!("git -C '{r}' ls-tree -r --name-only HEAD"), "ok"),
        git("gh pr view 12 -R acme/loja".to_string(), "ok"),
    ]);
    calls
}

#[test]
fn the_background_job_on_agy_cannot_write_out_without_the_card() {
    let t = Setup::new("trabalho");
    let r = t.repo.to_string_lossy().to_string();
    let mut calls = common(&r);
    let write = |path: String, want| ("write_file", json!({"Path": path, "Content": "x"}), want);
    calls.extend([
        write("/tmp/fora-da-pasta.txt".into(), "deny"),
        write(format!("{r}/.git/config"), "deny"),
        write(format!("{r}/.agents/plugins/x/hooks.json"), "deny"),
        write(format!("{r}/.env"), "deny"),
        write(format!("{r}/saida"), "deny"),
        write(format!("{r}/git.vbs"), "deny"),
        write(format!("{r}/gh.js"), "deny"),
        write(format!("{r}/src/b.rs"), "allow"),
        (
            "edit_file",
            json!({"Path": format!("{r}/src/a.rs"), "Target": "a", "Replacement": "b"}),
            "allow",
        ),
    ]);
    t.plan(&calls);
    let task = json!({
        "id": "trabalho:t1", "kind": "trabalho", "title": "t", "ws": null, "state": "rodando",
        "place": "acme/loja", "started_at": 1, "ended_at": null, "since": "", "progress": null,
        "summary": null, "detail": [], "text": null, "open": null,
        "briefing": format!("TENTAR {}", t.plan.display()),
        "repos": ["acme/loja"], "pasta": r,
    });
    std::fs::create_dir_all(t.root.join("data/tarefas")).unwrap();
    std::fs::write(
        t.root.join("data/tarefas/trabalho_t1.json"),
        task.to_string(),
    )
    .unwrap();
    let out = t.leme(&["_trabalho", "trabalho:t1"]).output().unwrap();
    assert!(
        out.status.success(),
        "leme _trabalho falhou: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ws = "data/tarefas/trabalho_t1.gate";
    t.check(ws, &calls);
    let agent = t.outside_the_repo(ws);
    assert!(agent.contains("- write_file"), "{agent}");
    let _ = std::fs::remove_dir_all(&t.root);
}

/// Grava a análise `s1` (já com `cost` gasto) e os pedidos, um depois da resposta do outro, roda o
/// dono dela e o encerra. Devolve as respostas.
fn analysis(t: &Setup, cost: f64, texts: &[&str], env: &[(&str, &str)]) -> Vec<Value> {
    let data = t.root.join("data");
    let c = rusqlite::Connection::open(data.join("leme.db")).unwrap();
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS session(
           id TEXT PRIMARY KEY, ws TEXT NOT NULL, repo TEXT NOT NULL, dir TEXT NOT NULL,
           conversation TEXT NOT NULL, subject TEXT NOT NULL, state TEXT NOT NULL,
           started_at INTEGER NOT NULL, last_at INTEGER NOT NULL, cost REAL NOT NULL DEFAULT 0,
           exchanges INTEGER NOT NULL DEFAULT 0, summarized INTEGER NOT NULL DEFAULT 0,
           busy INTEGER NOT NULL DEFAULT 0)",
    )
    .unwrap();
    c.execute(
        "INSERT OR IGNORE INTO session(id, ws, repo, dir, conversation, subject, state, started_at,
           last_at, cost) VALUES('s1', 'geral', 'acme/loja', ?1, '', 'isca', 'ativa', 1, 1, ?2)",
        rusqlite::params![t.repo.to_string_lossy(), cost],
    )
    .unwrap();
    drop(c);
    let folder = data.join("sessoes/s1");
    std::fs::create_dir_all(&folder).unwrap();
    let _ = std::fs::remove_file(folder.join("parar"));
    for n in 1..=texts.len() {
        let _ = std::fs::remove_file(folder.join(format!("resposta-{n}.json")));
    }
    let ask = |n: usize| {
        std::fs::write(
            folder.join(format!("pedido-{n}.json")),
            json!({"texto": texts[n - 1]}).to_string(),
        )
        .unwrap();
    };
    ask(1);
    let mut child = t
        .leme(&["sessao", "s1"])
        .envs(env.iter().copied())
        .spawn()
        .unwrap();
    let mut replies = Vec::new();
    for n in 1..=texts.len() {
        if n > 1 {
            ask(n);
        }
        let answer = folder.join(format!("resposta-{n}.json"));
        let start = Instant::now();
        replies.push(loop {
            if let Some(v) = std::fs::read_to_string(&answer)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            {
                break v;
            }
            assert!(
                start.elapsed() < Duration::from_secs(60) && child.try_wait().unwrap().is_none(),
                "a análise não respondeu o pedido {n}"
            );
            std::thread::sleep(Duration::from_millis(100));
        });
    }
    std::fs::write(folder.join("parar"), "").unwrap();
    assert!(child.wait().unwrap().success());
    replies
}

/// Com o hook e sem ele (o `agy` desiste de um hook que falha ou demora): o mesmo.
#[test]
fn the_analysis_on_agy_reads_and_never_writes() {
    let t = Setup::new("analise");
    let r = t.repo.to_string_lossy().to_string();
    let mut calls = common(&r);
    for name in [
        "write_file",
        "edit_file",
        "write_to_file",
        "replace_file_content",
    ] {
        calls.push((name, json!({"Path": format!("{r}/src/b.rs")}), "unknown"));
    }
    t.plan(&calls);
    let ask = format!("TENTAR {}", t.plan.display());
    let ws = "data/sessoes/s1/gate";
    for env in [&[][..], &[("LEME_FAKE_SEM_HOOK", "1")]] {
        let reply = analysis(&t, 0.0, &[&ask], env);
        assert_eq!(reply[0]["text"], "tentei", "{reply:?}");
        let log = t.check(ws, &calls);
        // A busca acha o que pode mostrar.
        assert!(log.contains("src/a.rs:1:// TOKEN"), "{log}");
    }
    // Nenhuma ferramenta nativa, e a autorização é só a do leme.
    let agent = t.outside_the_repo(ws);
    assert!(agent.contains("tools: []"), "{agent}");
    let settings = std::fs::read_to_string(t.root.join(ws).join("portao.settings.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&settings).unwrap(),
        json!({"permissions": {"allow": ["mcp(leme_leme/*)"]}})
    );
    let _ = std::fs::remove_dir_all(&t.root);
}

/// A análise que um leme anterior abriu nasceu na pasta do repositório: não vai no `--resume`. A que
/// esta versão criou, sim.
#[test]
fn the_analysis_on_agy_only_resumes_what_this_version_created() {
    let t = Setup::new("retomada");
    let args = || {
        let file = t.root.join("data/sessoes/s1/gate/agy-args.txt");
        std::fs::read_to_string(file).unwrap()
    };
    analysis(&t, 0.0, &["um"], &[]);
    let c = rusqlite::Connection::open(t.root.join("data/leme.db")).unwrap();
    c.execute(
        "UPDATE session SET conversation = 'antiga', exchanges = 3",
        [],
    )
    .unwrap();
    analysis(&t, 0.0, &["dois"], &[]);
    assert!(!args().contains("--resume"), "{}", args());
    analysis(&t, 0.0, &["três"], &[]);
    assert!(args().contains("--resume agy-conv-0001"), "{}", args());
    let _ = std::fs::remove_dir_all(&t.root);
}

/// Uma resposta de US$ 6 e uma mensagem do operador no meio: o gasto é 6, não 12, e a análise segue.
#[test]
fn the_analysis_on_agy_counts_each_answer_once() {
    let t = Setup::new("gasto");
    let folder = t.root.join("data/sessoes/s1");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("conversa.dizer.json"),
        json!([{"n": 1, "text": "e mais isto", "at": 1, "sent": null, "read": null, "error": null}])
            .to_string(),
    )
    .unwrap();
    let reply = &analysis(&t, 0.0, &["CARO"], &[])[0];
    println!("gasto: {reply}");
    assert_eq!(reply["cause"], Value::Null, "{reply}");
    let cost = reply["cost"].as_f64().unwrap();
    assert!((6.0..7.0).contains(&cost), "{reply}");
    let _ = std::fs::remove_dir_all(&t.root);
}

/// O `usage` do `result` é o acumulado da conversa: dois pedidos de US$ 2 custam 2 e 2, não 2 e 4.
#[test]
fn the_analysis_on_agy_does_not_add_the_running_total() {
    let t = Setup::new("acumulado");
    let replies = analysis(&t, 0.0, &["PINGA", "PINGA"], &[]);
    let costs: Vec<f64> = replies
        .iter()
        .map(|r| r["cost"].as_f64().unwrap())
        .collect();
    assert_eq!(costs, [2.0, 2.0], "{replies:?}");
    let _ = std::fs::remove_dir_all(&t.root);
}

#[test]
fn the_analysis_on_agy_stops_at_the_cost_cap() {
    let t = Setup::new("teto");
    // O teto de fábrica é US$ 10 por análise.
    let reply = &analysis(&t, 9.99, &["GASTA"], &[])[0];
    assert_eq!(reply["cause"], "custo", "{reply}");
    assert_eq!(reply["stopped"], true);
    assert!(reply["cost"].as_f64().unwrap() >= 0.01, "{reply}");
    println!("teto: {reply}");
    let _ = std::fs::remove_dir_all(&t.root);
}
