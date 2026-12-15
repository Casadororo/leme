//! `leme serve`: o motor do chat (`chat.rs`) num WebSocket em 127.0.0.1, para o app desktop
//! (`.claude/rules/app.md`). Cada mensagem é um JSON: `In` da tela para o motor, `Out` do motor para
//! todas as telas ligadas. Quem conecta depois recebe o que já saiu desde o último `/clear` (a
//! interface recarregou), começando pela conversa que o motor trouxe de `tela.jsonl` ao subir.
//!
//! O WebSocket é o mínimo da RFC 6455 que um navegador fala: o aperto de mão com o token na query,
//! quadros de texto mascarados, ping e close. Escrito aqui para não trazer um servidor e as dezenas de
//! crates dele (`.claude/rules/dependencias.md`).

use crate::Res;
use crate::agents;
use crate::chat::{self, In, Out, STOP};
use crate::config::Config;
use crate::tasks::Seen;
use std::collections::{BTreeMap, VecDeque};
use std::io::{IsTerminal, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

/// Um quadro maior que isso fecha a conexão: a tela só manda linhas e decisões.
const MAX_FRAME: usize = 1 << 20;
/// O que uma tela nova recebe ao ligar.
// ponytail: as últimas 5 mil mensagens em memória; uma conversa de dias pede paginar do log.
const BACKLOG: usize = 5_000;

#[derive(Default)]
struct Hub {
    next: u64,
    clients: Vec<(u64, TcpStream)>,
    backlog: VecDeque<String>,
    /// As tarefas do painel, a última mensagem de cada id: estado ao vivo, fora da conversa e do
    /// backlog.
    tasks: BTreeMap<String, String>,
}

impl Hub {
    /// Manda a todas as telas; a que falhar sai da lista. Os pedaços de texto (`Partial`) não ficam
    /// para quem liga depois: o texto inteiro vem logo atrás, e cerca de 160 pedaços por resposta
    /// empurrariam a conversa para fora das 5 mil.
    fn broadcast(&mut self, msg: String, keep: bool) {
        self.clients
            .retain_mut(|(_, s)| write_frame(s, 1, msg.as_bytes()).is_ok());
        if !keep {
            return;
        }
        if self.backlog.len() == BACKLOG {
            self.backlog.pop_front();
        }
        self.backlog.push_back(msg);
    }

    /// Uma tarefa nova, mudada ou que saiu: a todas as telas, e o painel atual fica para quem liga
    /// depois.
    fn task(&mut self, o: &Out) {
        let Ok(msg) = serde_json::to_string(o) else {
            return;
        };
        self.clients
            .retain_mut(|(_, s)| write_frame(s, 1, msg.as_bytes()).is_ok());
        match o {
            Out::Task { task } => {
                self.tasks.insert(task.id.clone(), msg);
            }
            Out::TaskGone { id } => {
                self.tasks.remove(id);
            }
            _ => {}
        }
    }
}

/// Sobe o motor, o vigia (`watch`) e o servidor; devolve a porta. As threads ficam rodando, e
/// `done` recebe um sinal quando o motor termina.
pub fn start(
    cfg: &'static Config,
    port: u16,
    token: String,
    watch: bool,
    done: Sender<()>,
) -> Res<(u16, Sender<In>)> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    let (in_tx, in_rx) = channel();
    let (out_tx, out_rx) = channel::<Out>();
    let hub = Arc::new(Mutex::new(Hub::default()));
    static QUIT: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(move || {
        if let Err(e) = chat::core(cfg, in_rx, out_tx) {
            eprintln!("leme serve: o motor parou: {e}");
        }
    });
    // As sessões do Claude Code, para o painel: relidas a cada poucos segundos, sem modelo. Os
    // agentes que o leme subiu vão pela tarefa deles (`follow`), que o motor manda ao painel.
    let h = hub.clone();
    std::thread::spawn(move || {
        let mut seen = Seen::default();
        agents::watch(cfg, &QUIT, |now| {
            let now = match now {
                Ok(a) => {
                    let ours = agents::follow(cfg, &a);
                    a.iter()
                        .filter(|a| !ours.contains(&a.id))
                        .map(agents::task)
                        .collect()
                }
                Err(e) => vec![agents::error_task(&e)],
            };
            let (changed, gone) = seen.diff(now);
            let mut h = h.lock().unwrap_or_else(|e| e.into_inner());
            for id in gone {
                h.task(&Out::TaskGone { id });
            }
            for task in changed {
                h.task(&Out::Task { task });
            }
        })
    });
    let h = hub.clone();
    std::thread::spawn(move || {
        for o in out_rx {
            let quit = o == Out::Quit;
            // As tarefas em segundo plano do motor vão ao painel, como as sessões.
            if matches!(o, Out::Task { .. } | Out::TaskGone { .. }) {
                h.lock().unwrap_or_else(|e| e.into_inner()).task(&o);
                continue;
            }
            if let Ok(msg) = serde_json::to_string(&o) {
                let mut h = h.lock().unwrap_or_else(|e| e.into_inner());
                // Depois do `/clear`, quem liga não recebe o que veio antes.
                if o == Out::Clear {
                    h.backlog.clear();
                }
                h.broadcast(msg, !matches!(o, Out::Partial { .. }));
            }
            if quit {
                break;
            }
        }
        QUIT.store(true, Ordering::SeqCst);
        let _ = done.send(());
    });
    if watch {
        std::thread::spawn(move || chat::watcher(cfg, &QUIT));
    }
    let tx = in_tx.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let (tx, hub, token) = (tx.clone(), hub.clone(), token.clone());
            std::thread::spawn(move || client(conn, &token, &tx, &hub));
        }
    });
    Ok((port, in_tx))
}

/// `leme serve`: imprime `{"port": N}` (e o token, se foi gerado aqui) e serve até o motor terminar.
/// Com o stdin num pipe (o app que o subiu), o fim do stdin termina o motor: o app morreu.
pub fn run(cfg: Config, port: u16, token: Option<String>, watch: bool) -> Res<()> {
    let cfg: &'static Config = Box::leak(Box::new(cfg));
    cfg.ensure_data_dir()?;
    let generated = token.is_none();
    let token = match token {
        Some(t) if t.len() >= 16 => t,
        Some(_) => return Err("o token precisa de pelo menos 16 caracteres".into()),
        None => random_token()?,
    };
    let (done_tx, done) = channel();
    let (port, tx) = start(cfg, port, token.clone(), watch, done_tx)?;
    let mut hello = serde_json::json!({"port": port});
    if generated {
        hello["token"] = token.into();
    }
    println!("{hello}");
    std::io::stdout().flush()?;
    if !std::io::stdin().is_terminal() {
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            STOP.store(true, Ordering::SeqCst);
            let _ = tx.send(In::Quit);
        });
    }
    let _ = done.recv();
    Ok(())
}

fn random_token() -> Res<String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Uma tela: o aperto de mão, o que já saiu, e depois cada quadro de texto vira um `In`. O `Stop`
/// liga o `STOP` direto, porque o motor está preso no turno que ele quer parar.
fn client(mut s: TcpStream, token: &str, tx: &Sender<In>, hub: &Mutex<Hub>) {
    let lock = || hub.lock().unwrap_or_else(|e| e.into_inner());
    let accept = match read_request(&mut s).map(|r| handshake(&r, token)) {
        Ok(Ok(a)) => a,
        Ok(Err(status)) => {
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return;
        }
        Err(_) => return,
    };
    let reply = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    let Ok(writer) = s.try_clone() else { return };
    let id = {
        let mut h = lock();
        if s.write_all(reply.as_bytes()).is_err() {
            return;
        }
        for m in h.backlog.iter().chain(h.tasks.values()) {
            if write_frame(&mut s, 1, m.as_bytes()).is_err() {
                return;
            }
        }
        h.next += 1;
        let id = h.next;
        h.clients.push((id, writer));
        id
    };
    let mut frames = Frames::default();
    while let Ok((op, data)) = frames.read(&mut s) {
        match op {
            1 => match serde_json::from_slice::<In>(&data) {
                Ok(In::Stop) => STOP.store(true, Ordering::SeqCst),
                Ok(i) => {
                    if tx.send(i).is_err() {
                        break;
                    }
                }
                Err(e) => eprintln!("leme serve: mensagem inválida: {e}"),
            },
            // As escritas na mesma conexão passam pelo lock, para não se misturarem às do hub.
            8 => {
                let _h = lock();
                let _ = write_frame(&mut s, 8, &[]);
                break;
            }
            9 => {
                let _h = lock();
                let _ = write_frame(&mut s, 10, &data);
            }
            _ => {}
        }
    }
    lock().clients.retain(|(c, _)| *c != id);
}

/// O pedido HTTP até a linha em branco, no máximo 8 KB.
fn read_request(s: &mut impl Read) -> std::io::Result<String> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if buf.len() > 8192 || s.read(&mut b)? == 0 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        buf.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Confere o pedido de upgrade e o token (`?token=`); devolve o `Sec-WebSocket-Accept` ou o status
/// HTTP da recusa.
fn handshake(req: &str, token: &str) -> Result<String, &'static str> {
    let mut lines = req.split("\r\n");
    let target = lines
        .next()
        .and_then(|l| l.strip_prefix("GET "))
        .and_then(|l| l.split(' ').next())
        .ok_or("400 Bad Request")?;
    let got = target
        .split_once('?')
        .map_or("", |(_, q)| q)
        .split('&')
        .find_map(|kv| kv.strip_prefix("token="))
        .unwrap_or("");
    if !same(got.as_bytes(), token.as_bytes()) {
        return Err("401 Unauthorized");
    }
    let key = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("sec-websocket-key"))
        .map(|(_, v)| v.trim())
        .ok_or("400 Bad Request")?;
    Ok(accept(key))
}

/// Compara sem parar no primeiro byte diferente.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn accept(key: &str) -> String {
    base64(&sha1(
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ))
}

/// As mensagens da tela, quadro a quadro: a parte de uma mensagem fragmentada fica aqui enquanto
/// um quadro de controle (ping, close) passa no meio.
#[derive(Default)]
struct Frames {
    op: u8,
    data: Vec<u8>,
}

impl Frames {
    /// A próxima mensagem inteira (ou o próximo quadro de controle): o opcode e os dados sem a máscara.
    fn read(&mut self, s: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        loop {
            let mut h = [0u8; 2];
            s.read_exact(&mut h)?;
            let (fin, code, masked) = (h[0] & 0x80 != 0, h[0] & 0x0f, h[1] & 0x80 != 0);
            let len = match h[1] & 0x7f {
                126 => {
                    let mut b = [0u8; 2];
                    s.read_exact(&mut b)?;
                    u16::from_be_bytes(b) as usize
                }
                127 => {
                    let mut b = [0u8; 8];
                    s.read_exact(&mut b)?;
                    usize::try_from(u64::from_be_bytes(b))
                        .map_err(|_| bad("quadro grande demais"))?
                }
                n => n as usize,
            };
            if !masked {
                return Err(bad("quadro da tela sem máscara"));
            }
            if self.data.len() + len > MAX_FRAME {
                return Err(bad("quadro grande demais"));
            }
            let mut mask = [0u8; 4];
            s.read_exact(&mut mask)?;
            let mut payload = vec![0u8; len];
            s.read_exact(&mut payload)?;
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
            if code >= 8 {
                return Ok((code, payload));
            }
            if code != 0 {
                self.op = code;
            }
            self.data.extend(payload);
            if fin {
                return Ok((self.op, std::mem::take(&mut self.data)));
            }
        }
    }
}

/// Um quadro do servidor: inteiro, sem máscara.
fn write_frame(s: &mut impl Write, op: u8, data: &[u8]) -> std::io::Result<()> {
    let mut f = vec![0x80 | op];
    match data.len() {
        n if n < 126 => f.push(n as u8),
        n if n <= 0xffff => {
            f.push(126);
            f.extend((n as u16).to_be_bytes());
        }
        n => {
            f.push(127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(data);
    s.write_all(&f)
}

/// SHA-1, só para o aperto de mão do WebSocket (a RFC 6455 pede este, não um hash seguro).
fn sha1(msg: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut m = msg.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend(((msg.len() as u64) * 8).to_be_bytes());
    for block in m.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A827999),
                20..40 => (b ^ c ^ d, 0x6ED9EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um quadro como o navegador manda: mascarado.
    pub fn client_frame(op: u8, data: &[u8]) -> Vec<u8> {
        let mask = [7u8, 1, 200, 33];
        let mut f = vec![0x80 | op];
        match data.len() {
            n if n < 126 => f.push(0x80 | n as u8),
            n => {
                f.push(0x80 | 126);
                f.extend((n as u16).to_be_bytes());
            }
        }
        f.extend(mask);
        f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        f
    }

    #[test]
    fn hashes_and_answers_the_handshake_like_the_rfc() {
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(base64(b"leme"), "bGVtZQ==");
        // O exemplo da RFC 6455, seção 1.3.
        let req = "GET /?token=0123456789abcdef HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        assert_eq!(
            handshake(req, "0123456789abcdef").unwrap(),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert_eq!(handshake(req, "0123456789abcdeX"), Err("401 Unauthorized"));
        let no_token = req.replace("/?token=0123456789abcdef", "/");
        assert_eq!(
            handshake(&no_token, "0123456789abcdef"),
            Err("401 Unauthorized")
        );
        let no_key = "GET /?token=0123456789abcdef HTTP/1.1\r\n\r\n";
        assert_eq!(
            handshake(no_key, "0123456789abcdef"),
            Err("400 Bad Request")
        );
    }

    #[test]
    fn reads_masked_and_fragmented_frames_and_refuses_the_rest() {
        let text = "x".repeat(300);
        let mut f = Frames::default();
        let (op, data) = f
            .read(&mut client_frame(1, text.as_bytes()).as_slice())
            .unwrap();
        assert_eq!((op, data), (1, text.into_bytes()));
        // «oi» em dois pedaços, com um ping no meio.
        let mut first = client_frame(1, b"o");
        first[0] &= 0x7f;
        let mut stream = first;
        stream.extend(client_frame(9, b"p"));
        stream.extend(client_frame(0, b"i"));
        let mut r = stream.as_slice();
        assert_eq!(f.read(&mut r).unwrap(), (9, b"p".to_vec()));
        assert_eq!(f.read(&mut r).unwrap(), (1, b"oi".to_vec()));
        let mut unmasked = Vec::new();
        write_frame(&mut unmasked, 1, b"oi").unwrap();
        assert_eq!(unmasked, [0x81, 2, b'o', b'i']);
        assert!(f.read(&mut unmasked.as_slice()).is_err(), "sem máscara");
        let huge = [0x81, 0x80 | 127, 0, 0, 0, 0, 0, 0x20, 0, 0];
        assert!(
            Frames::default().read(&mut huge.as_slice()).is_err(),
            "grande demais"
        );
    }
}
