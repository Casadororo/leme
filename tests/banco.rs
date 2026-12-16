//! Carga no banco: o primeiro ingest de um histórico grande numa pasta nova, com o núcleo
//! (`leme serve`) conversando em três frentes, aprovando e recusando cartões, três cérebros falsos
//! chamando `recall`, `entity` e `propor_*` pelo `leme mcp` e o vigia gravando merges, todos no
//! mesmo `leme.db`. Na main de 16/12 o ingest gravava o histórico inteiro numa transação só, que
//! prendia a escrita por mais que a espera de 5 s, e o resto via «database is locked»: o turno não
//! fechava, a aprovação não acontecia, a proposta do cérebro e o vigia falhavam. Aqui ninguém vê o
//! banco ocupado, todo turno fecha, toda decisão chega e o ingest grava o histórico inteiro.

mod ws;

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ws::{TOKEN, connect, send, try_recv};

/// Rodadas do histórico, cada uma com `KEYS` pares de chaves (um PR e um arquivo): o banco sai com
/// ~70 MB, o tamanho do real, e na main o ingest delas numa transação só prendia a escrita ~8 s
/// (build de teste, máquina parada), mais que a espera de 5 s. Muitas chaves pesam na gravação e
/// pouco na leitura dos transcripts, então o teste não demora.
const ROUNDS: usize = 6_000;
const KEYS: usize = 100;
/// O texto cru do SQLite para o banco ocupado além da espera.
const LOCKED: &str = "database is locked";

/// Transcripts do Claude Code, parados há um dia.
fn history(dir: &Path) {
    let folder = dir.join("claude/projects/-src-historia");
    std::fs::create_dir_all(&folder).unwrap();
    let day_ago = SystemTime::now() - Duration::from_secs(86_400);
    for f in 0..ROUNDS / 400 {
        let path = folder.join(format!("s{f:03}.jsonl"));
        let mut out = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        for k in 0..400 {
            let n = f * 400 + k;
            let keys: Vec<String> = (0..KEYS)
                .map(|j| {
                    format!(
                        "acme/loja#{} src/m{}.rs",
                        (n * 7 + j) % 20_000,
                        (n + j) % 9_000
                    )
                })
                .collect();
            let keys = keys.join(" ");
            let base = json!({"timestamp": "2026-05-01T12:00:00Z", "sessionId": format!("s{f:03}"),
                "cwd": "/src/historia"});
            let mut user = base.clone();
            user["type"] = "user".into();
            user["uuid"] = format!("u{n}").into();
            user["message"] = json!({"role": "user", "content": format!("revisa {keys}")});
            let mut asst = base;
            asst["type"] = "assistant".into();
            asst["uuid"] = format!("a{n}").into();
            asst["message"] = json!({"role": "assistant",
                "content": [{"type": "text", "text": format!("feito {keys}")}]});
            writeln!(out, "{user}\n{asst}").unwrap();
        }
        out.into_inner().unwrap().set_modified(day_ago).unwrap();
    }
}

/// Um `gh` de mentira: cada `pr list` traz dois PRs mergeados novos, e `pr view` o retrato de um.
const GH: &str = r#"#!/bin/sh
d=$(dirname "$0")
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
case "$1 $2" in
  "pr list")
    n=$(cat "$d/n" 2>/dev/null || echo 100); n=$((n+2)); echo $n > "$d/n"
    printf '[{"number":%s,"url":"https://github.com/acme/loja/pull/%s","mergedAt":"%s"},{"number":%s,"url":"https://github.com/acme/loja/pull/%s","mergedAt":"%s"}]\n' $n $n $now $((n+1)) $((n+1)) $now;;
  "pr view")
    printf '{"number":%s,"url":"https://github.com/acme/loja/pull/%s","title":"Corrige a tabela_pedidos","body":"x","files":[{"path":"src/a.rs"}],"mergedAt":"%s","mergeCommit":{"oid":"abc1234000000000000000000000000000000000"},"state":"MERGED","headRefOid":"abc1234"}\n' "$3" "$3" $now;;
  *) exit 1;;
esac
"#;

/// O que cada processo disse com o banco ocupado, e onde.
type Seen = Arc<Mutex<Vec<String>>>;

fn locked(seen: &Seen, who: &str, text: &str) {
    if text.contains(LOCKED) {
        seen.lock().unwrap().push(format!("{who}: {text}"));
    }
}

/// Um cérebro falso: um `leme mcp` com o turno dele aberto, chamando a memória e propondo até `done`.
/// Devolve quantas chamadas fez e as que deram erro.
fn brain(
    env: &[(String, String)],
    k: usize,
    done: &AtomicBool,
    seen: &Seen,
) -> (usize, Vec<String>) {
    let data = &env.iter().find(|(k, _)| k == "LEME_DATA").unwrap().1;
    let turn = Path::new(data).join(format!("run/turno-carga-{k}.json"));
    std::fs::create_dir_all(turn.parent().unwrap()).unwrap();
    let mut p = Command::new(env!("CARGO_BIN_EXE_leme"))
        .arg("mcp")
        .envs(env.iter().cloned())
        .env("LEME_TURNO", &turn)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut stdin, mut stdout) = (
        p.stdin.take().unwrap(),
        BufReader::new(p.stdout.take().unwrap()),
    );
    let calls = [
        ("recall", json!({"texto": "tabela_pedidos duplicada"})),
        (
            "propor_envio",
            json!({"canal": "C1", "texto": "oi", "motivo": "carga"}),
        ),
        ("entity", json!({"entidade": "tabela:tabela_pedidos"})),
        (
            "propor_card",
            json!({"quadro": "acme-loja", "texto": "Dedup\n\ncorpo", "motivo": "carga"}),
        ),
    ];
    let (mut n, mut failed) = (0, Vec::new());
    while !done.load(Ordering::SeqCst) {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        // Uma frente sem cartão: o núcleo não mostra essas propostas como cartões dele.
        let t = json!({"ws": "carga", "at": now.as_millis() as i64, "contaminado": false,
            "pedido": "carga no banco", "nucleo": 1});
        std::fs::write(&turn, t.to_string()).unwrap();
        let (name, args) = &calls[n % calls.len()];
        n += 1;
        let msg = json!({"jsonrpc": "2.0", "id": n, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        writeln!(stdin, "{msg}").unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let r: Value = serde_json::from_str(&line).unwrap();
        let text = r["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        locked(seen, &format!("leme mcp {name}"), text);
        if r["result"]["isError"] == true {
            failed.push(format!("{name}: {text}"));
        }
    }
    drop(stdin);
    p.wait().unwrap();
    (n, failed)
}

/// A tela: tudo o que o núcleo mandou, e os cartões ainda não decididos, na ordem em que vieram.
struct Screen {
    rx: Receiver<Value>,
    all: Vec<Value>,
    cards: VecDeque<Value>,
}

impl Screen {
    /// As mensagens até uma que `want` aceita, ou até `wait` passar.
    fn until(&mut self, wait: Duration, want: impl Fn(&Value) -> bool) -> Option<Value> {
        let end = Instant::now() + wait;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let v = self.rx.recv_timeout(left).ok()?;
            self.all.push(v.clone());
            if v["t"] == "proposal" {
                self.cards.push_back(v.clone());
            }
            if want(&v) {
                return Some(v);
            }
        }
        None
    }

    /// O próximo cartão: um que já veio, ou o que vier em `wait`.
    fn card(&mut self, wait: Duration) -> Option<Value> {
        if self.cards.is_empty() {
            self.until(wait, |v| v["t"] == "proposal");
        }
        self.cards.pop_front()
    }
}

#[test]
fn the_first_ingest_never_locks_the_chat_the_brains_or_the_watcher() {
    let dir = std::env::temp_dir().join(format!("leme-banco-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    history(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("gh"), GH).unwrap();
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let seen: Seen = Arc::default();

    // O núcleo, como o app o sobe (com o `claude` do demo), e a tela no WebSocket.
    let mut serve = Command::new(env!("CARGO_BIN_EXE_leme"))
        .args(["serve", "--port", "0", "--token", TOKEN, "--demo"])
        .arg(&dir)
        .env_remove("LEME_CLAUDE")
        .env_remove("LEME_TURNO")
        .env("PATH", &path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = String::new();
    BufReader::new(serve.stdout.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    let port = serde_json::from_str::<Value>(&first).unwrap()["port"]
        .as_u64()
        .unwrap() as u16;
    let stderr = BufReader::new(serve.stderr.take().unwrap());
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for l in stderr.lines().map_while(Result::ok) {
            locked(&s2, "leme serve", &l);
        }
    });
    let (mut s, _) = connect(port, TOKEN);
    let mut r = s.try_clone().unwrap();
    r.set_read_timeout(None).unwrap();
    let (tx, rx) = channel();
    // O núcleo fecha o WebSocket ao sair, e a thread acaba.
    std::thread::spawn(move || {
        while let Ok(v) = try_recv(&mut r) {
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    let mut screen = Screen {
        rx,
        all: Vec::new(),
        cards: VecDeque::new(),
    };
    // A linha de abertura vem depois de o núcleo abrir o banco: daqui em diante o schema existe.
    assert!(
        screen
            .until(Duration::from_secs(20), |v| v["t"] == "note")
            .is_some()
    );
    let env: Vec<(String, String)> = vec![
        (
            "LEME_CONFIG".into(),
            dir.join("config").display().to_string(),
        ),
        ("LEME_DATA".into(), dir.join("data").display().to_string()),
        (
            "LEME_CLAUDE".into(),
            dir.join("claude.sh").display().to_string(),
        ),
        ("PATH".into(), path.clone()),
    ];

    // O primeiro ingest (a primeira passada do vigia do núcleo), e ao lado dele o resto.
    let t0 = Instant::now();
    let ingest = Command::new(env!("CARGO_BIN_EXE_leme"))
        .arg("ingest")
        .envs(env.iter().cloned())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let brains: Vec<_> = (0..3)
        .map(|k| {
            let (env, done, seen) = (env.clone(), done.clone(), seen.clone());
            std::thread::spawn(move || brain(&env, k, &done, &seen))
        })
        .collect();
    // Uma gravação ao lado de tudo, como a da aprovação, esperando o banco como o leme espera, sem
    // prazo: a maior espera dela vai para o log do teste como medida (na main, 7 a 9 s; aqui, uma
    // fração de segundo), mas não decide o teste, porque cresce com a carga da máquina.
    let probe = {
        let (db, done) = (dir.join("data/leme.db"), done.clone());
        std::thread::spawn(move || {
            let mut c = rusqlite::Connection::open(db).unwrap();
            c.busy_handler(Some(|_| {
                std::thread::sleep(Duration::from_millis(5));
                true
            }))
            .unwrap();
            let mut worst = Duration::ZERO;
            while !done.load(Ordering::SeqCst) {
                let t = Instant::now();
                c.execute_batch("BEGIN IMMEDIATE; COMMIT").unwrap();
                worst = worst.max(t.elapsed());
                std::thread::sleep(Duration::from_millis(20));
            }
            worst
        })
    };
    let watcher = {
        let (env, done, seen) = (env.clone(), done.clone(), seen.clone());
        std::thread::spawn(move || {
            let mut passes = 0;
            while !done.load(Ordering::SeqCst) {
                let out = Command::new(env!("CARGO_BIN_EXE_leme"))
                    .arg("vigiar")
                    .envs(env.iter().cloned())
                    .output()
                    .unwrap();
                locked(&seen, "leme vigiar", &String::from_utf8_lossy(&out.stderr));
                passes += 1;
            }
            passes
        })
    };
    let ingest = std::thread::spawn(move || ingest.wait_with_output().unwrap());

    // O operador: uma mensagem em cada frente, que vira cartão, e cada cartão aprovado ou recusado.
    let lines = [
        "@pedidos responde no fio do time",
        "@fretes sugira um trabalho para a cotação",
        "@geral abre um card da dedup",
    ];
    let mut problems = Vec::new();
    let (mut turns, mut approved, mut refused) = (0, 0, 0);
    while !ingest.is_finished() || turns == 0 {
        for l in lines {
            send(&mut s, json!({"t": "line", "text": l}));
        }
        let mut ended = 0;
        while ended < lines.len() {
            match screen.until(Duration::from_secs(40), |v| v["t"] == "done") {
                Some(_) => ended += 1,
                None => {
                    problems.push(format!("um turno não fechou em 40 s (rodada {turns})"));
                    break;
                }
            }
        }
        turns += lines.len();
        // Um cartão por vez: decidido um, vem o próximo, logo (o núcleo o mostra no fim do turno ou da
        // decisão anterior).
        while let Some(card) = screen.card(Duration::from_secs(2)) {
            let approve = (approved + refused) % 2 == 0;
            let choice = if approve { "approve" } else { "refuse" };
            send(
                &mut s,
                json!({"t": "decide", "id": card["id"], "choice": choice}),
            );
            let id = card["id"].clone();
            match screen.until(Duration::from_secs(40), |v| {
                v["t"] == "decided" && v["id"] == id
            }) {
                Some(d) if approve && d["status"] == "feita" => approved += 1,
                Some(d) if !approve && d["status"] == "recusada" => refused += 1,
                Some(d) => problems.push(format!("a decisão {choice} de {id} deu {d}")),
                None => problems.push(format!("a decisão {choice} de {id} não chegou em 40 s")),
            }
        }
    }
    let ingest = ingest.join().unwrap();
    done.store(true, Ordering::SeqCst);
    let secs = t0.elapsed().as_secs_f64();
    let brains: Vec<(usize, Vec<String>)> = brains.into_iter().map(|b| b.join().unwrap()).collect();
    let passes = watcher.join().unwrap();
    let worst = probe.join().unwrap();
    drop(serve.stdin.take());
    screen.until(Duration::from_secs(20), |v| v["t"] == "quit");
    let _ = serve.wait();

    for v in &screen.all {
        locked(&seen, &format!("chat {}", v["t"]), &v.to_string());
    }
    let said = String::from_utf8_lossy(&ingest.stdout).to_string();
    locked(
        &seen,
        "leme ingest",
        &String::from_utf8_lossy(&ingest.stderr),
    );
    let calls: usize = brains.iter().map(|b| b.0).sum();
    let failed: Vec<&String> = brains.iter().flat_map(|b| &b.1).collect();
    println!(
        "carga: {secs:.0} s; {}; {turns} turnos, {approved} aprovados, {refused} recusados; \
         {calls} chamadas dos cérebros; {passes} passadas do vigia; maior espera pela escrita \
         {worst:.1?}",
        said.trim()
    );
    let seen = seen.lock().unwrap();
    assert!(
        seen.is_empty(),
        "o banco ocupado apareceu {} vezes:\n{}",
        seen.len(),
        seen.join("\n")
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(failed.is_empty(), "{failed:?}");
    assert!(ingest.status.success(), "{said}");
    assert!(said.contains(&format!("{ROUNDS} rodadas novas")), "{said}");
    assert!(
        approved >= 3 && refused >= 3,
        "{approved} aprovados, {refused} recusados"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
