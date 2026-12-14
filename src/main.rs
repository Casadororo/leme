mod config;
mod db;
mod entities;
mod ingest;
mod redact;
mod time;

use config::Config;
use std::process::ExitCode;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = "uso:
  leme ingest    lê o histórico e os transcripts novos da conta configurada
  leme rebuild   refaz o banco a partir do log";

fn run(args: &[String]) -> Res<()> {
    let Some(cmd) = args.first() else {
        println!("{USAGE}");
        return Ok(());
    };
    match cmd.as_str() {
        "-V" | "--version" => println!("leme {}", env!("CARGO_PKG_VERSION")),
        "-h" | "--help" | "help" => println!("{USAGE}"),
        "ingest" => {
            let cfg = Config::load()?;
            let t = std::time::Instant::now();
            let st = ingest::ingest(&cfg)?;
            let size = std::fs::metadata(cfg.db_path()).map_or(0, |m| m.len());
            println!(
                "leme ingest: {} arquivos ({:.0} MB lidos), {} rodadas novas em {:.1} s; banco com {:.1} MB",
                st.files,
                st.bytes as f64 / 1e6,
                st.new_rounds,
                t.elapsed().as_secs_f64(),
                size as f64 / 1e6
            );
            for f in &st.failed {
                eprintln!("leme: não li {f}");
            }
        }
        "rebuild" => {
            let cfg = Config::load()?;
            let n = db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor)?;
            println!("leme rebuild: {n} rodadas a partir do log");
        }
        other => return Err(format!("comando desconhecido: {other}\n{USAGE}").into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("leme: {e}");
            ExitCode::FAILURE
        }
    }
}
