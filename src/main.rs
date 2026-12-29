mod actions;
mod agenda;
mod agents;
mod agy;
mod agy_read;
mod audio;
mod brain;
mod cards;
mod chat;
mod check;
mod config;
mod connectors;
mod context;
mod contract;
mod cost;
mod db;
mod demo;
mod entities;
mod espera;
mod eval;
#[cfg(test)]
mod fake_cli;
mod fake_github;
mod field;
mod first;
mod fronts;
mod git;
mod history;
mod images;
mod improve;
mod ingest;
mod markdown;
mod mcp;
mod memory;
mod merge;
mod order;
mod outward;
mod platform;
mod recall;
mod redact;
mod release;
mod requests;
mod research;
mod router;
mod rules;
mod serve;
mod sessions;
mod settings;
mod slack;
mod tasks;
mod time;
mod trust;
mod tui;
mod verify;
mod watch;
mod worker;

use config::Config;
use std::process::ExitCode;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = "uso:
  leme chat [--demo <pasta>]        a conversa no terminal, um cérebro quente por frente
  leme serve [--demo <pasta>] [--sem-vigia]
                                    o chat para o app pelo stdin e pelo stdout, um JSON por linha
  leme fundo <pergunta>             o trabalhador de pesquisa (só lê), como o cérebro o chama
  leme tarefas [id]                 as tarefas do leme, como o painel do app as mostra
  leme trabalho <repo> <pedido>     começa um trabalho na pasta do repositório; o painel o mostra
  leme ingest                       lê o histórico e os transcripts novos da conta configurada
  leme rebuild                      refaz o banco a partir do log
  leme recall <texto> [opções]      lembra por texto livre
  leme entity <tipo:valor> [opções] fatos e rodadas de uma entidade exata
  leme vigiar                       uma passada do vigia do gh: seus PRs mergeados viram fatos, e o
                                    que mudou nos abertos (CI, review, conflito), um evento
  leme mcp                          a memória como servidor MCP (stdio), somente leitura
  leme eval                         recall@5 nas perguntas de ~/.local/share/leme/eval/
  leme frentes                      as frentes, dos cartões em ~/.local/share/leme/cards/
  leme frente <nome>                cria o cartão de uma frente nova e mostra o caminho
  leme voz [status|baixar]          mostra o estado ou baixa o motor de voz offline (sherpa-onnx)
opções: --json · -n N (quantos, padrão 5) · --sem-conferir (sem selos de gh e git)
        --s-dias S · --piso P (recência: score = bm25 × (P + (1 − P) × e^(−Δt/S)); S ≤ 0 desliga)";

struct Opts {
    words: Vec<String>,
    json: bool,
    n: usize,
    check: bool,
    s_days: Option<f64>,
    floor: Option<f64>,
}

fn opts(args: &[String]) -> Res<Opts> {
    let mut o = Opts {
        words: Vec::new(),
        json: false,
        n: 5,
        check: true,
        s_days: None,
        floor: None,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} pede um valor"));
        match a.as_str() {
            "--json" => o.json = true,
            "--sem-conferir" => o.check = false,
            "-n" => o.n = val("-n")?.parse()?,
            "--s-dias" => o.s_days = Some(val("--s-dias")?.parse()?),
            "--piso" => o.floor = Some(val("--piso")?.parse()?),
            _ => o.words.push(a.clone()),
        }
    }
    Ok(o)
}

/// O texto guardado (prompt, transcript, título de PR) sem o que comandaria o terminal: ESC e os outros
/// caracteres de controle, fora a quebra de linha e o tab.
fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn run(args: &[String]) -> Res<()> {
    let Some((cmd, rest)) = args.split_first() else {
        println!("{USAGE}");
        return Ok(());
    };
    if matches!(cmd.as_str(), "-V" | "--version") {
        println!("leme {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        println!("{USAGE}");
        return Ok(());
    }
    if cmd == "portao" {
        // O hook PreToolUse dos trabalhadores: libera (0) ou bloqueia (2).
        let rule = rest.first().ok_or("portao <regra>")?;
        std::process::exit(worker::gate_main(std::path::Path::new(rule)));
    }
    if cmd == "contrato" {
        // O que o leme põe na sessão de um trabalho (`contract.rs`): a ferramenta da entrega e o hook
        // que a cobra.
        let [what, task, more @ ..] = rest else {
            return Err(
                "contrato servir|cobrar <tarefa>, ligar|conferir|subir|sair <regra>".into(),
            );
        };
        let task = std::path::Path::new(task);
        return match what.as_str() {
            "servir" => {
                platform::no_inherit_stdio();
                contract::serve(task)
            }
            "ligar" | "conferir" | "subir" | "sair" => {
                std::process::exit(improve::gate_main(what, task, more))
            }
            _ => {
                contract::stop_main(task);
                Ok(())
            }
        };
    }
    if cmd == "_ler" {
        // O `git` e o `gh` que o portão liberou ao Claude Code.
        std::process::exit(agy_read::reader_main(rest)?);
    }
    if cmd == "_demo-claude" {
        return demo::run_claude(rest);
    }
    if cmd == "_demo-gh" {
        return demo::run_gh(rest);
    }
    if cmd == "serve" {
        platform::no_inherit_stdio();
        return serve_cmd(rest);
    }
    if cmd == "pesquisa" {
        // A pesquisa em segundo plano que o `aprofundar` sobe (`research::start`).
        let id = rest.first().ok_or("pesquisa <id>")?;
        let complex = rest.get(1).is_some_and(|a| a == research::COMPLEX);
        return research::run_task(&Config::load()?.for_research(complex), id);
    }
    if cmd == "_trabalho" {
        // O trabalho em segundo plano no `agy` (`agents::launch` / `agents::resume`).
        let id = rest.first().ok_or("_trabalho <id> [--resume <arquivo>]")?;
        let resume = rest
            .windows(2)
            .find(|w| w[0] == "--resume")
            .map(|w| std::path::Path::new(&w[1]));
        return agents::run_agy_job(&Config::load()?, id, resume);
    }
    if cmd == "sessao" {
        // O dono de uma sessão na pasta de um repositório (`sessions.rs`), que o `abrir_sessao`, o
        // `falar_sessao` e o «retomar» do painel sobem; o segundo argumento é o núcleo que o leva
        // junto quando fecha.
        let id = rest.first().ok_or("sessao <id> [núcleo]")?;
        let core = rest.get(1).and_then(|p| p.parse().ok());
        return sessions::run(&Config::load()?, id, core);
    }
    if cmd == "chat" {
        return chat_cmd(rest);
    }
    let cfg = Config::load()?;
    // O `leme mcp` de uma sessão do `agy` (`agy::write_session`).
    if cmd == "mcp"
        && let [flag, rule] = rest
        && flag == "--regra"
    {
        platform::no_inherit_stdio();
        let rule = serde_json::from_str(&std::fs::read_to_string(rule)?)?;
        return mcp::serve(&cfg, Some(agy_read::Server::new(rule)));
    }
    let o = opts(rest)?;
    let rank = recall::Rank {
        s_days: o.s_days.unwrap_or(cfg.rank.s_days),
        floor: o.floor.unwrap_or(cfg.rank.floor),
    };
    match cmd.as_str() {
        "ingest" => {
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
            let (r, f, e) = db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor)?;
            println!("leme rebuild: {r} rodadas, {f} fatos e {e} eventos a partir do log");
        }
        "vigiar" => {
            let st = watch::pass(&cfg, |a| check::run("gh", a))?;
            println!(
                "leme vigiar: {} repositórios, {} merges novos",
                st.repos,
                st.new.len()
            );
            if st.repos == 0 {
                println!("nenhum repositório dono/nome no repos.toml");
            }
            for t in &st.new {
                println!("  {}", shown(t));
            }
            if let Some(prs) = &st.prs {
                println!("  PRs abertos: {}", shown(prs));
            }
            if let Some(day) = &st.day {
                println!("  resumo do dia: {}", shown(day));
            }
            for f in &st.failed {
                eprintln!("leme: não li {f}");
            }
        }
        "recall" => {
            let c = db::open_ro(&cfg.db_path())?;
            let text = o.words.join(" ");
            let hits = recall::recall(&c, &cfg, &text, o.n, rank, o.check)?;
            if o.json {
                println!("{}", recall::hits_json(&cfg, &hits));
            } else {
                // O que o operador mandou guardar vem antes, como no `recall` do cérebro.
                let kept = recall::kept_text(&cfg, &recall::kept(&c, &text, 3)?);
                print!(
                    "{}",
                    shown(&format!("{kept}{}", recall::hits_text(&cfg, &hits)))
                );
            }
        }
        "entity" => {
            let c = db::open_ro(&cfg.db_path())?;
            let key = o.words.first().ok_or("entity pede tipo:valor")?;
            let found = recall::entity(&c, &cfg, key, o.n, o.check)?;
            if o.json {
                println!("{}", recall::entity_json(&cfg, &found));
            } else {
                print!("{}", shown(&recall::entity_text(&cfg, &found)));
            }
        }
        "mcp" => {
            platform::no_inherit_stdio();
            mcp::serve(&cfg, None)?;
        }
        "trabalho" => {
            // A ordem do operador, digitada: T1 direto, como no chat quando ele pede.
            let (repo, ask) = o.words.split_first().ok_or("trabalho <repo> <pedido>")?;
            let ask = ask.join(" ");
            let name: String = ask.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
            let args =
                serde_json::json!({"repo": repo, "nome": name, "briefing": ask, "palavras": ask});
            cfg.ensure_data_dir()?;
            let args = agents::launch_args(&cfg, &args, "geral")?;
            println!("{}", agents::launch(&cfg, &args)?);
        }
        "tarefas" => {
            // O trabalho que terminou ganha o resultado aqui também, sem o app aberto.
            for end in agents::refresh(&cfg, &mut agents::Last::default()).unwrap_or_default() {
                let _ = end.join();
            }
            let pick = o.words.join(" ");
            for l in tasks::lines(&cfg, &pick, time::now_ms()) {
                println!("{}", shown(&l));
            }
        }
        "fundo" => println!(
            "{}",
            shown(&research::ask(&cfg, &o.words.join(" "), &[], false, None)?.0)
        ),
        "frentes" => {
            cfg.ensure_data_dir()?;
            let c = db::open(&cfg.db_path())?;
            let fs = fronts::sync(&c, &cfg)?;
            let now = time::now_ms();
            for f in &fs {
                println!(
                    "{} · {} · {} · {}",
                    f.id,
                    shown(&f.name),
                    f.state.as_str(),
                    fronts::ago(now - f.last_active)
                );
            }
            println!("{}", shown(&fronts::index_line(&fs, now)));
        }
        "frente" => {
            let name = o.words.join(" ");
            let (path, created) = fronts::create(&cfg, &name)?;
            let what = if created { "criado" } else { "já existia" };
            println!("{} ({what})", path.display());
        }
        "eval" => {
            let c = db::open_ro(&cfg.db_path())?;
            print!("{}", eval::run(&c, &cfg, rank, o.n)?);
        }
        "voz" => match o.words.first().map(String::as_str).unwrap_or("status") {
            "baixar" => {
                let mut last = None;
                let st = audio::download_models(&cfg, |s| {
                    // O andamento chega várias vezes por segundo: só a etapa nova sai.
                    if let Some(m) = &s.message
                        && last.as_ref() != Some(m)
                    {
                        eprintln!("leme voz: {m}");
                        last = Some(m.clone());
                    }
                });
                println!("ditado: {}", st.stt_engine);
                if !st.stt_ready {
                    return Err("não consegui concluir a instalação do motor de voz".into());
                }
            }
            "status" => {
                println!("ditado: {}", audio::status(&cfg).stt_engine);
            }
            other => {
                return Err(format!(
                    "voz: subcomando desconhecido: {other} (use status ou baixar)"
                )
                .into());
            }
        },
        other => return Err(format!("comando desconhecido: {other}\n{USAGE}").into()),
    }
    Ok(())
}

/// `leme serve`: o demo monta a pasta e aponta o leme para ela antes de ler a configuração.
/// `--sem-vigia` sobe sem o ingest e o vigia do `gh`: para um núcleo com dados à parte
/// (`LEME_DATA`), numa prova real, que senão leria todos os transcripts da conta de novo.
fn serve_cmd(args: &[String]) -> Res<()> {
    let (mut demo, mut watch) = (None, true);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{a} pede um valor"))
        };
        match a.as_str() {
            "--demo" => demo = Some(std::path::PathBuf::from(val()?)),
            "--sem-vigia" => watch = false,
            other => return Err(format!("serve: não conheço {other}\n{USAGE}").into()),
        }
    }
    if let Some(dir) = &demo {
        demo::setup(dir)?;
    }
    let cfg = Config::load()?;
    connectors::refresh_later(&cfg);
    if demo.is_some() {
        cfg.ensure_data_dir()?;
        demo::events_later(&cfg);
    }
    serve::run(cfg, watch && demo.is_none())
}

/// `leme chat [--demo <pasta>]`: o demo é o mesmo do `leme serve`, para ver e testar a TUI sem
/// chamar o modelo.
fn chat_cmd(args: &[String]) -> Res<()> {
    let demo = match args {
        [] => None,
        [flag, dir] if flag == "--demo" => Some(std::path::Path::new(dir)),
        _ => return Err(format!("chat: uso errado\n{USAGE}").into()),
    };
    if let Some(dir) = demo {
        demo::setup(dir)?;
    }
    let cfg = Config::load()?;
    connectors::refresh_later(&cfg);
    if demo.is_some() {
        cfg.ensure_data_dir()?;
        demo::events_later(&cfg);
    }
    tui::run(&cfg, demo.is_none())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("leme: {}", shown(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    /// O que veio de fora não comanda o terminal: nem ESC, nem o CSI de um byte, nem o `\r` que
    /// reescreve a linha.
    #[test]
    fn shown_text_never_commands_the_terminal() {
        let text = "PR \u{1b}]52;c;eA==\u{7} \u{9b}2J\rfim\n\tação";
        assert_eq!(super::shown(text), "PR ]52;c;eA== 2Jfim\n\tação");
    }
}
