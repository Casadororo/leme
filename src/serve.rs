//! `leme serve`: o motor do chat (`chat.rs`) pelos tubos do processo, para o app desktop
//! (`.claude/rules/app.md`). Uma mensagem JSON por linha: cada linha do stdin é um `In`, e cada `Out`
//! sai numa linha do stdout. O stdout é só do protocolo; aviso e erro vão para o stderr.
//!
//! Sem porta e sem token: só o processo que subiu o núcleo (o processo principal do app) tem os tubos,
//! e nenhum outro processo da máquina, nem uma página do navegador, fala com ele. O fim do stdin é o
//! app que fechou ou morreu: o motor termina os cérebros e sai.
// ponytail: um cliente só, quem subiu o núcleo. Se a TUI ou outra coisa precisar de vários clientes,
// o caminho é um socket Unix numa pasta 0700 ($XDG_RUNTIME_DIR), nunca uma porta.

use crate::chat::{self, In, Out, STOP};
use crate::config::Config;
use crate::{Res, first};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

/// Sobe o motor e, com `watch`, o vigia do gh e do ingest; serve até o motor terminar.
pub fn run(cfg: Config, watch: bool) -> Res<()> {
    let cfg: &'static Config = Box::leak(Box::new(cfg));
    cfg.ensure_data_dir()?;
    let (in_tx, in_rx) = channel();
    let (out_tx, out_rx) = channel::<Out>();
    static QUIT: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(move || {
        if let Err(e) = chat::core(cfg, in_rx, out_tx, false) {
            eprintln!("leme serve: o motor parou: {e}");
        }
    });
    if watch {
        std::thread::spawn(move || {
            while first::pending(cfg) && !QUIT.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            chat::watcher(cfg, &QUIT);
        });
    }
    // A tela. O `Stop` liga o `STOP` direto, porque o motor está preso no turno que ele quer parar.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<In>(&line) {
                Ok(In::Stop) => STOP.store(true, Ordering::SeqCst),
                Ok(i) => {
                    if in_tx.send(i).is_err() {
                        return;
                    }
                }
                Err(e) => eprintln!("leme serve: mensagem inválida: {e}"),
            }
        }
        chat::CLOSING.store(true, Ordering::SeqCst);
        STOP.store(true, Ordering::SeqCst);
        let _ = in_tx.send(In::Quit);
    });
    for o in out_rx {
        let quit = o == Out::Quit;
        if let Ok(line) = serde_json::to_string(&o) {
            // O lock por linha: um `println!` de outra thread não cai no meio da mensagem. O app que
            // fechou o stdout fecha também o stdin, e o fim vem por lá.
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        }
        if quit {
            break;
        }
    }
    QUIT.store(true, Ordering::SeqCst);
    Ok(())
}
