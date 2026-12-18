//! O lado do app nos tubos do `leme serve`, para os testes de ponta a ponta: cada `In` numa linha do
//! stdin, cada `Out` numa linha do stdout. Toda linha do stdout tem de ser uma mensagem do protocolo
//! (um tipo de `app/src/protocol/Out.ts`), até o fim: um `println!` perdido no núcleo vira mensagem
//! quebrada no app, e aqui derruba o teste.
#![allow(dead_code)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// `leme serve --demo <dir>`, como o app o sobe, sem o `claude` e o turno de quem roda o teste.
pub fn demo(dir: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_leme"));
    cmd.args(["serve", "--demo"])
        .arg(dir)
        .env_remove("LEME_CLAUDE")
        // O demo fala com o `claude` falso pelo cérebro livre.
        .env("LEME_ROTEIRO", "0")
        .env_remove("LEME_TURNO");
    cmd
}

/// Os tipos de `Out`, do arquivo que o ts-rs gera (o CI confere que ele está em dia).
fn kinds() -> Vec<String> {
    let ts = include_str!("../../app/src/protocol/Out.ts");
    ts.split("\"t\": \"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(String::from)
        .collect()
}

pub struct Core {
    pub child: Child,
    stdin: Option<ChildStdin>,
    pub rx: Receiver<Value>,
    reader: JoinHandle<()>,
}

impl Core {
    pub fn start(mut cmd: Command) -> Core {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let kinds = kinds();
        // Lê até o fim, mesmo sem ninguém do outro lado do canal: o que sai ao fechar também conta.
        let reader = std::thread::spawn(move || {
            for line in stdout.lines() {
                let line = line.unwrap();
                let v: Option<Value> = serde_json::from_str(&line).ok();
                let ok = v
                    .as_ref()
                    .and_then(|v| v["t"].as_str())
                    .is_some_and(|t| kinds.iter().any(|k| k == t));
                assert!(
                    ok,
                    "o núcleo escreveu fora do protocolo no stdout: {line:?}"
                );
                let _ = tx.send(v.unwrap());
            }
        });
        Core {
            child,
            stdin,
            rx,
            reader,
        }
    }

    pub fn send(&mut self, v: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{v}").unwrap();
    }

    /// A próxima mensagem; falha se não vier em 20 s ou se o núcleo escreveu fora do protocolo.
    pub fn recv(&mut self) -> Value {
        match self.rx.recv_timeout(Duration::from_secs(20)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => panic!("o núcleo não respondeu em 20 s"),
            Err(RecvTimeoutError::Disconnected) => panic!("o stdout do núcleo acabou"),
        }
    }

    /// Fecha o stdin, como o app que fecha, e devolve o que o núcleo mandou até sair e como saiu.
    pub fn close(mut self) -> (Vec<Value>, ExitStatus) {
        drop(self.stdin.take());
        let rest = self.rx.iter().collect();
        let status = self.child.wait().unwrap();
        self.reader
            .join()
            .expect("o núcleo escreveu fora do protocolo no stdout");
        (rest, status)
    }
}
