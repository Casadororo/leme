//! O lado da tela no WebSocket do `leme serve`, para os testes de ponta a ponta: o aperto de mão
//! com o token e os quadros de texto. Cada teste usa uma parte.
#![allow(dead_code)]

use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const TOKEN: &str = "0123456789abcdef0123456789abcdef";

pub fn connect(port: u16, token: &str) -> (TcpStream, String) {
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

pub fn send(s: &mut TcpStream, v: Value) {
    let data = v.to_string().into_bytes();
    assert!(data.len() < 126);
    let mask = [1u8, 2, 3, 4];
    let mut f = vec![0x81, 0x80 | data.len() as u8];
    f.extend(mask);
    f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&f).unwrap();
}

pub fn recv(s: &mut TcpStream) -> Value {
    try_recv(s).unwrap()
}

/// O próximo quadro, ou o erro de leitura quando o núcleo fecha a conexão.
pub fn try_recv(s: &mut TcpStream) -> std::io::Result<Value> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h)?;
    assert_eq!(h[0], 0x81, "um quadro de texto inteiro");
    let len = match h[1] {
        126 => {
            let mut b = [0u8; 2];
            s.read_exact(&mut b)?;
            u16::from_be_bytes(b) as usize
        }
        n => n as usize,
    };
    let mut data = vec![0u8; len];
    s.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data).unwrap())
}
