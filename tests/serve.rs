//! `leme serve --demo` de ponta a ponta, como o app o usa: o binário sobe, imprime a porta, recusa o
//! token errado e conversa por WebSocket com o núcleo de verdade e o `claude` do demo: a rota, os
//! passos, a resposta palavra por palavra, o cartão, a aprovação que envia, o evento, e o fim quando o
//! stdin fecha. E dois núcleos juntos sobre a mesma pasta (o app e a TUI), cada um com o seu turno.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn connect(port: u16, token: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(
        s,
        "GET /?token={token} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )
    .unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap() == 1 {
        head.push(b[0]);
    }
    (s, String::from_utf8(head).unwrap())
}

fn send(s: &mut TcpStream, v: Value) {
    let data = v.to_string().into_bytes();
    assert!(data.len() < 126);
    let mask = [1u8, 2, 3, 4];
    let mut f = vec![0x81, 0x80 | data.len() as u8];
    f.extend(mask);
    f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&f).unwrap();
}

fn recv(s: &mut TcpStream) -> Value {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).unwrap();
    assert_eq!(h[0], 0x81, "um quadro de texto inteiro");
    let len = match h[1] {
        126 => {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).unwrap();
            u16::from_be_bytes(b) as usize
        }
        n => n as usize,
    };
    let mut data = vec![0u8; len];
    s.read_exact(&mut data).unwrap();
    serde_json::from_slice(&data).unwrap()
}

/// Lê até a mensagem do tipo `t` e devolve todas, sem os `busy` e sem as tarefas do painel, que
/// chegam a qualquer momento (a não ser que seja delas a pedida).
fn until(s: &mut TcpStream, t: &str) -> Vec<Value> {
    let mut got = Vec::new();
    loop {
        let v = recv(s);
        if v["t"] == t {
            got.push(v);
            return got;
        }
        if !matches!(v["t"].as_str(), Some("busy" | "task" | "taskgone")) {
            got.push(v);
        }
    }
}

fn kinds(vs: &[Value]) -> Vec<&str> {
    vs.iter().map(|v| v["t"].as_str().unwrap()).collect()
}

/// `leme serve --demo <dir>` com o token fixo; devolve o processo e a porta.
fn serve(dir: &std::path::Path) -> (std::process::Child, u16) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_leme"))
        .args(["serve", "--port", "0", "--token", TOKEN, "--demo"])
        .arg(dir)
        .env_remove("LEME_CLAUDE")
        .env_remove("LEME_TURNO")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    let hello: Value = serde_json::from_str(&first).unwrap();
    assert!(hello.get("token").is_none(), "o token veio de fora");
    (child, hello["port"].as_u64().unwrap() as u16)
}

#[test]
fn serve_demo_talks_proposes_sends_and_stops_with_stdin() {
    let dir = std::env::temp_dir().join(format!("leme-serve-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut child, port) = serve(&dir);

    let (_, head) = connect(port, "errado");
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");

    let (mut s, head) = connect(port, TOKEN);
    assert!(
        head.starts_with("HTTP/1.1 101") && head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "{head}"
    );
    let hi = until(&mut s, "note").remove(0);
    assert!(
        hi["text"].as_str().unwrap().starts_with("leme · frentes:"),
        "{hi}"
    );

    send(
        &mut s,
        json!({"t": "line", "text": "a tabela_pedidos voltou a duplicar?"}),
    );
    let turn = until(&mut s, "done");
    // Palavra por palavra antes do texto inteiro, que diz o mesmo.
    let first_piece = turn.iter().position(|v| v["t"] == "partial").unwrap();
    let whole = turn.iter().position(|v| v["t"] == "text").unwrap();
    assert!(first_piece < whole);
    let pieces: String = turn
        .iter()
        .filter(|v| v["t"] == "partial")
        .map(|v| v["text"].as_str().unwrap())
        .collect();
    assert_eq!(pieces.trim_end(), turn[whole]["text"]);
    // O evento do demo chega sozinho, como linha com a frente: com o turno rodando, no meio dele,
    // porque o motor não fica preso no turno.
    let (mut events, turn): (Vec<Value>, Vec<Value>) = turn
        .into_iter()
        .filter(|v| v["t"] != "partial")
        .partition(|v| v["t"] == "event");
    if events.is_empty() {
        events = until(&mut s, "event");
    }
    let ev = events.last().unwrap();
    assert!(
        ev["line"]
            .as_str()
            .unwrap()
            .ends_with(" · pedidos · merge acme/loja#31"),
        "{ev}"
    );
    assert_eq!(
        kinds(&turn),
        [
            "mine", "route", "front", "steps", "steps", "steps", "text", "done"
        ]
    );
    assert_eq!(turn[1]["ws"], "pedidos");
    assert_eq!(turn[5]["line"], "3 consultas à memória");
    assert_eq!(turn[7]["contaminated"], false);
    assert_eq!(turn[7]["ws"], "pedidos");

    send(
        &mut s,
        json!({"t": "line", "text": "responde no fio do time que voltou por outro motivo"}),
    );
    let turn = until(&mut s, "proposal");
    let done = turn.iter().find(|v| v["t"] == "done").unwrap();
    assert_eq!(done["contaminated"], true, "leu o Slack");
    let card = turn.last().unwrap();
    assert_eq!(card["to"], "C0LOJA42 · no fio 1765800000.000100");
    assert_eq!(card["needs_enter"], true);
    let id = card["id"].as_i64().unwrap();

    // Uma tela que liga agora recebe a conversa até aqui, com os textos inteiros e sem os pedaços.
    let (mut late, _) = connect(port, TOKEN);
    let replay = until(&mut late, "proposal");
    assert_eq!(replay.last().unwrap()["id"], id);
    assert!(replay.iter().any(|v| v["t"] == "text"));
    assert!(!replay.iter().any(|v| v["t"] == "partial"), "{replay:?}");

    send(
        &mut s,
        json!({"t": "decide", "id": id, "choice": "approve"}),
    );
    let decided = until(&mut s, "decided");
    let decided = decided.last().unwrap();
    assert_eq!(decided["status"], "feita", "{decided}");
    assert_eq!(
        decided["line"],
        "✓ enviado e conferido no fio 1765800000.000100 do canal C0LOJA42"
    );
    // A mensagem aprovada roda ao lado como tarefa do painel, e o fim vira uma linha na conversa. O
    // painel não recebe mais nada: o `claude` do demo lista sessões do operador em todos os estados,
    // e nenhuma foi o leme que começou.
    let mut seen: Vec<Value> = Vec::new();
    loop {
        let v = recv(&mut late);
        let end = v["t"] == "event"
            && v["line"]
                .as_str()
                .is_some_and(|l| l.contains("enviado e conferido"));
        seen.push(v);
        if end {
            break;
        }
    }
    assert!(seen.iter().any(|v| v["t"] == "decided" && v["id"] == id));
    let tasks: Vec<&Value> = seen
        .iter()
        .filter(|v| v["t"] == "task")
        .map(|v| &v["task"])
        .collect();
    assert!(
        !tasks.is_empty() && tasks.iter().all(|t| t["kind"] == "mensagem"),
        "o painel só recebe o que o leme começou: {tasks:?}"
    );
    let last = tasks.last().unwrap();
    assert_eq!(last["state"], "pronto", "{last}");
    assert_eq!(
        last["summary"],
        "enviado e conferido no fio 1765800000.000100 do canal C0LOJA42"
    );
    assert_eq!(last["ws"], "pedidos");

    drop(child.stdin.take());
    until(&mut s, "quit");
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// O app e a TUI abertos juntos: dois núcleos sobre a mesma pasta, com turnos que se sobrepõem. Cada
/// um abre, contamina e fecha o seu turno (o `leme mcp` do cérebro acha o do seu núcleo por
/// `LEME_TURNO`): os dois leem o fio, saem contaminados e propõem o cartão. Com um turno só para os
/// dois, o que fechava primeiro apagava o do outro.
#[test]
fn two_cores_at_once_keep_their_own_turns() {
    let dir = std::env::temp_dir().join(format!("leme-serve-dois-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut a, pa) = serve(&dir);
    let (mut b, pb) = serve(&dir);
    let (mut sa, _) = connect(pa, TOKEN);
    let (mut sb, _) = connect(pb, TOKEN);
    send(
        &mut sb,
        json!({"t": "line", "text": "responde no fio do time B"}),
    );
    std::thread::sleep(Duration::from_millis(300));
    send(
        &mut sa,
        json!({"t": "line", "text": "responde no fio do time A"}),
    );
    for s in [&mut sa, &mut sb] {
        let turn = until(s, "proposal");
        let done = turn.iter().find(|v| v["t"] == "done").unwrap();
        assert_eq!(done["contaminated"], true, "{turn:?}");
        assert_eq!(turn.last().unwrap()["needs_enter"], true);
    }
    for c in [&mut a, &mut b] {
        drop(c.stdin.take());
        assert!(c.wait().unwrap().success());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Num núcleo só, dois turnos de frentes diferentes ao mesmo tempo, cada um com o seu turno: os dois
/// leem o fio, saem contaminados e propõem o cartão. Com um turno por núcleo, o que fechava primeiro
/// apagava o do outro, e a proposta do segundo era recusada («nada fora de um pedido»).
#[test]
fn two_fronts_at_once_keep_their_own_turns() {
    let dir = std::env::temp_dir().join(format!("leme-serve-frentes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut child, port) = serve(&dir);
    let (mut s, _) = connect(port, TOKEN);
    send(
        &mut s,
        json!({"t": "line", "text": "@pedidos responde no fio do time"}),
    );
    send(
        &mut s,
        json!({"t": "line", "text": "@fretes responde no fio do time"}),
    );
    let mut got: Vec<Value> = Vec::new();
    while got.iter().filter(|v| v["t"] == "done").count() < 2
        || !got.iter().any(|v| v["t"] == "proposal")
    {
        got.push(recv(&mut s));
    }
    let done: Vec<&Value> = got.iter().filter(|v| v["t"] == "done").collect();
    let mut fronts: Vec<&str> = done.iter().map(|d| d["ws"].as_str().unwrap()).collect();
    fronts.sort();
    assert_eq!(fronts, ["fretes", "pedidos"]);
    assert!(done.iter().all(|d| d["contaminated"] == true), "{done:?}");
    // Os dois turnos rodaram juntos: a segunda rota saiu antes do primeiro fim.
    let at = |t: &str| got.iter().position(|v| v["t"] == t).unwrap();
    let second_route = got.iter().rposition(|v| v["t"] == "route").unwrap();
    assert!(second_route < at("done"), "{got:?}");
    // Um cartão por vez: decidido o primeiro, vem o da outra frente.
    let first = got.iter().find(|v| v["t"] == "proposal").unwrap().clone();
    send(
        &mut s,
        json!({"t": "decide", "id": first["id"], "choice": "refuse"}),
    );
    let second = until(&mut s, "proposal").pop().unwrap();
    assert_ne!(first["id"], second["id"]);
    assert_eq!(second["needs_enter"], true);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// O `/fundo` não prende o chat: a ferramenta volta na hora com o id e o turno fecha; a pesquisa
/// roda em segundo plano como tarefa do painel, com o andamento, enquanto outra frente conversa; no
/// fim ela fica `pronto` com o resumo, e a linha «terminou» chega na conversa. Fechado o núcleo no
/// meio de outra pesquisa, ela volta `parado` ao reabrir.
#[test]
fn the_deep_research_runs_in_the_background() {
    let dir = std::env::temp_dir().join(format!("leme-serve-fundo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut child, port) = serve(&dir);
    let (mut s, _) = connect(port, TOKEN);
    let t0 = Instant::now();
    send(
        &mut s,
        json!({"t": "line", "text": "/fundo por que a tabela_pedidos duplica no lote?"}),
    );
    let turn = until(&mut s, "done");
    let answered = t0.elapsed();
    assert!(
        answered < Duration::from_secs(3),
        "esperou a pesquisa: {answered:?}"
    );
    let text = turn.iter().find(|v| v["t"] == "text").unwrap();
    assert!(
        text["text"]
            .as_str()
            .unwrap()
            .starts_with("Comecei a pesquisa")
    );
    // Com a pesquisa rodando, outra frente conversa.
    send(
        &mut s,
        json!({"t": "line", "text": "@fretes e a cotação dos correios?"}),
    );
    let mut got: Vec<Value> = Vec::new();
    loop {
        let v = recv(&mut s);
        let ready = v["t"] == "task" && v["task"]["state"] == "pronto";
        got.push(v);
        if ready {
            break;
        }
    }
    let ready = t0.elapsed();
    let tasks: Vec<&Value> = got
        .iter()
        .filter(|v| v["t"] == "task" && v["task"]["kind"] == "pesquisa")
        .map(|v| &v["task"])
        .collect();
    assert!(
        tasks.iter().any(|t| t["state"] == "rodando"
            && t["progress"].as_str().is_some_and(
                |p| p.starts_with("Vou procurar") || p.starts_with("Agora vou comparar")
            )),
        "o andamento não apareceu: {tasks:?}"
    );
    let fretes = got
        .iter()
        .position(|v| v["t"] == "done" && v["ws"] == "fretes")
        .expect("fretes respondeu");
    assert!(fretes < got.len() - 1, "fretes esperou a pesquisa");
    let last = tasks.last().unwrap();
    assert_eq!(last["ws"], "pedidos");
    assert_eq!(
        last["summary"],
        "A importação em lote duplica porque grava o pedido antes de conferir a chave \
         (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook."
    );
    let event = until(&mut s, "event").pop().unwrap();
    assert!(
        event["line"]
            .as_str()
            .unwrap()
            .ends_with(" · pedidos · pesquisa terminou: Por que a importação em lote duplica pedido e o webhook não?"),
        "{event}"
    );
    eprintln!(
        "/fundo respondeu em {:.1} s; a pesquisa ficou pronta em {:.1} s",
        answered.as_secs_f64(),
        ready.as_secs_f64()
    );

    // Outra pesquisa, e o núcleo fecha no meio dela.
    send(
        &mut s,
        json!({"t": "line", "text": "/fundo e o webhook, duplica também?"}),
    );
    until(&mut s, "done");
    let id = loop {
        let v = recv(&mut s);
        if v["t"] == "task" && v["task"]["kind"] == "pesquisa" && v["task"]["state"] == "rodando" {
            break v["task"]["id"].as_str().unwrap().to_string();
        }
    };
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let (mut child, port) = serve(&dir);
    let (mut s, _) = connect(port, TOKEN);
    let state = loop {
        let v = recv(&mut s);
        if v["t"] == "task" && v["task"]["id"] == id.as_str() && v["task"]["state"] != "rodando" {
            break v["task"]["state"].clone();
        }
    };
    assert_eq!(state, "parado");
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}
