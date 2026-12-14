//! A REPL: a rota antes da resposta, os passos de ferramenta dobrados numa linha e os comandos sem
//! token (`/frente`, `/mover`, `/por-que`, `/custo`, `/hoje`).

use crate::brain::{self, Event, Pool, TurnOut};
use crate::config::Config;
use crate::db::Log;
use crate::fronts::{self, slug};
use crate::router::{self, Route, Why};
use crate::{Res, actions, check, context, db, ingest, redact, research, slack, time, watch};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

static STOP: AtomicBool = AtomicBool::new(false);
/// Um turno está rodando: `/parar` vale como o Ctrl+C, sem esperar a vez na fila.
static BUSY: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigint(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

unsafe extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}

const SIGINT: i32 = 2;
/// Do 3º turno em diante, o começo do turno só escreve a última resposta e a mensagem nova (fase 0:
/// ~20 tokens além delas). Bem mais que isso é o prefixo inteiro de novo.
const CACHE_ALERT: i64 = 4_000;
const WATCH_EVERY: Duration = Duration::from_secs(5 * 60);
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// O que o `/fundo` acrescenta à mensagem: a ordem de aprofundar, que vem do operador.
const FUNDO: &str = "[leme · /fundo: o operador pediu para aprofundar. Chame mcp__leme__aprofundar \
                     com a pergunta e o contexto antes de responder.]";

const HELP: &str =
    "/frente [nome]   lista as frentes, ou passa a falar com uma (cria o cartão se não existe)
/fundo <pergunta> manda a pergunta ao trabalhador de pesquisa, com o modelo forte
/parar           para o turno e o trabalhador que estiver rodando (como o Ctrl+C)
/mover <frente>  reenvia a última mensagem para outra frente
/por-que         o que entrou no último prompt
/custo           quanto custou hoje e nesta conversa
/hoje            o que aconteceu hoje, por frente
/sair            (ou Ctrl+D) · Ctrl+C cancela o turno; parado, sai";

struct Repl<'a> {
    cfg: &'a Config,
    c: Connection,
    pool: Pool,
    current: Option<(String, i64)>,
    last: Option<String>,
    last_prompt: String,
    spent: f64,
    /// Propostas esperando a decisão; a próxima linha decide a primeira.
    pending: Vec<i64>,
    editing: Option<i64>,
    /// A próxima mensagem vai com a ordem de aprofundar (`/fundo`).
    deep: bool,
}

pub fn run(cfg: &Config) -> Res<()> {
    cfg.ensure_data_dir()?;
    let c = db::open(&cfg.db_path())?;
    // SAFETY: o handler só grava num AtomicBool, o que é seguro dentro de um sinal.
    unsafe { signal(SIGINT, on_sigint) };
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if BUSY.load(Ordering::SeqCst) && line.trim() == "/parar" {
                STOP.store(true, Ordering::SeqCst);
                continue;
            }
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let fronts = fronts::sync(&c, cfg)?;
    println!(
        "{DIM}leme · {} · /ajuda{RESET}",
        fronts::index_line(&fronts, time::now_ms())
    );
    let mut r = Repl::new(cfg, c);
    let mut tick = std::time::Instant::now();
    // A cada 5 min, ao lado da conversa: o ingest (a memória acompanha as outras sessões) e o
    // vigia do gh (os merges viram eventos do L3).
    let watching = AtomicBool::new(false);
    let mut watched: Option<std::time::Instant> = None;
    std::thread::scope(|s| {
        prompt();
        loop {
            if watched.is_none_or(|t| t.elapsed() >= WATCH_EVERY)
                && !watching.swap(true, Ordering::SeqCst)
            {
                watched = Some(std::time::Instant::now());
                s.spawn(|| {
                    let _ = ingest::ingest(cfg);
                    let _ = watch::pass(cfg, |a| check::run("gh", a));
                    watching.store(false, Ordering::SeqCst);
                });
            }
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    match r.handle(line.trim()) {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(e) => println!("erro: {e}"),
                    }
                    prompt();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if STOP.swap(false, Ordering::SeqCst) {
                        println!();
                        break;
                    }
                    if tick.elapsed() > Duration::from_secs(60) {
                        tick = std::time::Instant::now();
                        r.pool.retire_idle(time::now_ms());
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        r.pool.shutdown();
    });
    Ok(())
}

fn prompt() {
    print!("› ");
    let _ = std::io::stdout().flush();
}

impl<'a> Repl<'a> {
    fn new(cfg: &'a Config, c: Connection) -> Repl<'a> {
        Repl {
            cfg,
            c,
            pool: Pool::default(),
            current: None,
            last: None,
            last_prompt: String::new(),
            spent: 0.0,
            pending: Vec::new(),
            editing: None,
            deep: false,
        }
    }

    /// Devolve `true` para sair.
    fn handle(&mut self, line: &str) -> Res<bool> {
        if let Some(id) = self.editing.take() {
            match line {
                "" => println!("texto vazio: ficou o anterior"),
                text => actions::edit_text(&self.c, self.cfg, id, text)?,
            }
            self.show_pending()?;
            return Ok(false);
        }
        if let Some(&id) = self.pending.first() {
            match line {
                "" => {
                    self.pending.remove(0);
                    self.approve(id)?;
                    self.show_pending()?;
                    return Ok(false);
                }
                "x" => {
                    self.pending.remove(0);
                    actions::decide(&self.c, self.cfg, id, "recusada")?;
                    println!("{DIM}proposta {id} recusada{RESET}");
                    self.show_pending()?;
                    return Ok(false);
                }
                "e" => {
                    self.editing = Some(id);
                    println!("texto novo, numa linha:");
                    return Ok(false);
                }
                _ => {
                    for id in std::mem::take(&mut self.pending) {
                        actions::decide(&self.c, self.cfg, id, "expirada")?;
                        println!("{DIM}proposta {id} expirou: nada foi feito{RESET}");
                    }
                }
            }
        }
        if line.is_empty() {
            return Ok(false);
        }
        if !line.starts_with('/') {
            self.send(line, None)?;
            return Ok(false);
        }
        let (cmd, arg) = line
            .split_once(' ')
            .map_or((line, ""), |(a, b)| (a, b.trim()));
        let now = time::now_ms();
        match cmd {
            "/sair" => return Ok(true),
            "/frente" if arg.is_empty() => {
                for f in fronts::sync(&self.c, self.cfg)? {
                    let here = self.current.as_ref().is_some_and(|(w, _)| *w == f.id);
                    let mark = if here { "▸" } else { " " };
                    println!(
                        "{mark} {} · {} · {}",
                        f.id,
                        f.state.as_str(),
                        fronts::ago(now - f.last_active)
                    );
                }
            }
            "/frente" => {
                let (path, created) = fronts::create(self.cfg, arg)?;
                if created {
                    println!("{DIM}cartão novo: {}{RESET}", path.display());
                }
                self.current = Some((slug(arg), now));
                println!("{DIM}→ {} · escolhida{RESET}", slug(arg));
            }
            "/mover" => match (self.last.clone(), arg.is_empty()) {
                (_, true) => println!("diga a frente: /mover <frente>"),
                (None, _) => println!("nada para mover ainda"),
                (Some(msg), _) => {
                    let ws = slug(arg);
                    if !fronts::sync(&self.c, self.cfg)?.iter().any(|f| f.id == ws) {
                        println!("não há a frente «{ws}»; /frente {ws} cria");
                    } else {
                        self.send(
                            &msg,
                            Some(Route {
                                ws,
                                why: Why::Moved,
                            }),
                        )?;
                    }
                }
            },
            "/por-que" if self.last_prompt.is_empty() => println!("nenhum turno ainda"),
            "/por-que" => {
                let tokens = self.last_prompt.chars().count() / 4;
                println!(
                    "{DIM}≈{tokens} tokens além do que já estava no cérebro:{RESET}\n{}",
                    self.last_prompt
                );
            }
            "/fundo" if arg.is_empty() => println!("diga a pergunta: /fundo <pergunta>"),
            "/fundo" => {
                self.deep = true;
                let sent = self.send(arg, None);
                self.deep = false;
                sent?;
            }
            "/parar" => println!("nada rodando"),
            "/custo" => {
                for l in cost_lines(&turns_today(self.cfg, now)?, self.spent) {
                    println!("{l}");
                }
            }
            "/hoje" => {
                for l in today_lines(&self.c, self.cfg, now)? {
                    println!("{l}");
                }
            }
            _ => println!("{HELP}"),
        }
        Ok(false)
    }

    /// Roteia (ou usa a rota dada), sobe o cérebro se preciso, monta L1/L3, acompanha o turno e
    /// grava a rodada. O marcador `[rota: x]` do cérebro reenvia uma vez.
    fn send(&mut self, text: &str, forced: Option<Route>) -> Res<()> {
        let cfg = self.cfg;
        let deep = std::mem::take(&mut self.deep);
        let fronts = fronts::sync(&self.c, cfg)?;
        let now = time::now_ms();
        let moved = forced.is_some();
        let (route, body) = match forced {
            Some(r) => (r, text.to_string()),
            None => {
                let cur = self.current.as_ref().map(|(w, t)| (w.as_str(), *t));
                router::route(&self.c, cfg, &fronts, text, cur, now)?
            }
        };
        println!("{DIM}{}{RESET}", route.line());
        self.current = Some((route.ws.clone(), now));
        if body.is_empty() {
            return Ok(()); // só `@frente`: troca a frente atual
        }
        let card: String = self
            .c
            .query_row(
                "SELECT coalesce(card_md, '') FROM ws WHERE id = ?1",
                [&route.ws],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let model = fronts::model_of(&card).unwrap_or(&cfg.model).to_string();
        let (i, fresh) = self.pool.get(cfg, &self.c, &route.ws, &model)?;
        let b = &mut self.pool.brains[i];
        let mut prompt = String::new();
        if fresh {
            prompt += &context::l1(&self.c, &fronts, &route.ws, now, cfg.tz_hours)?;
            prompt += "\n";
        }
        prompt += &body;
        prompt += "\n\n";
        if deep {
            prompt += FUNDO;
            prompt += "\n\n";
        }
        prompt += &context::l3(&self.c, cfg, &body, (!fresh).then_some(b.last_turn), now)?;

        let before = actions::last_id(&self.c)?;
        actions::open_turn(cfg, &route.ws)?;
        STOP.store(false, Ordering::SeqCst);
        BUSY.store(true, Ordering::SeqCst);
        let mut seen: Vec<String> = Vec::new();
        let out = b.turn(&prompt, &STOP, |e| match e {
            Event::Tool(name) => {
                seen.push(name.to_string());
                print!("\r{DIM}{}{RESET}", fold(&seen, &[], None));
                let _ = std::io::stdout().flush();
            }
            Event::Text(t) => {
                if !seen.is_empty() {
                    print!("\r\x1b[K");
                }
                println!("{t}");
            }
        });
        BUSY.store(false, Ordering::SeqCst);
        STOP.store(false, Ordering::SeqCst); // um /parar no fim do turno não fecha a conversa
        let turn = actions::close_turn(cfg).unwrap_or_default();
        let contaminated = turn["contaminado"] == true;
        let steps = turn["passos"].as_array().cloned().unwrap_or_default();
        let out = out?;
        println!(
            "{DIM}{}{RESET}",
            fold(&out.tools, &steps, Some((out.secs, out.cost)))
        );
        if deep && !out.tools.iter().any(|t| t.ends_with("__aprofundar")) {
            println!("⚠ /fundo: o cérebro não chamou o aprofundar");
        }
        if out.interrupted {
            println!("{DIM}(interrompido){RESET}");
        }
        if contaminated {
            println!("{DIM}⚠ turno contaminado: entrou texto de terceiros{RESET}");
        }
        if let Some(e) = &out.error {
            println!("erro: {e}");
        }
        let wrote = out.first["cache_creation_input_tokens"]
            .as_i64()
            .unwrap_or(0);
        if b.turns >= 3 && wrote > CACHE_ALERT {
            println!(
                "⚠ cache quebrou: o turno começou escrevendo {wrote} tokens (flags, MCP ou versão mudaram?)"
            );
        }
        brain::save(&self.c, b)?;
        let (session, turn) = (b.session.clone(), b.turns);
        self.spent += out.cost;
        self.spent += steps.iter().filter_map(|s| s["cost"].as_f64()).sum::<f64>();
        self.last_prompt = prompt;
        self.last = Some(body.clone());

        let reply = out.text.trim();
        let marker = reply
            .strip_prefix("[rota:")
            .and_then(|r| r.split(']').next())
            .map(slug);
        let mut log = Log::new(cfg.data_dir.join("log"));
        log.append(
            now,
            &turn_record(now, &route.ws, &session, &model, &out).to_string(),
        )?;
        if marker.is_none() && out.error.is_none() && !reply.is_empty() {
            let r = db::Round {
                id: format!("l{now}-{}", session.get(..8).unwrap_or(&session)),
                at: now,
                ws: route.ws.clone(),
                origin: "leme",
                session: session.clone(),
                project: "leme".into(),
                src: format!("leme/{}#{turn}", route.ws),
                text: redact::redact(&format!("{body}\n\n{reply}")).into_owned(),
            };
            log.append(r.at, &r.to_log())?;
            log.sync()?;
            db::insert(&self.c, &r, &cfg.extractor.extract(&r.text), &cfg.extractor)?;
        } else {
            log.sync()?;
        }
        self.pending
            .extend(actions::pending_after(&self.c, before)?);
        self.show_pending()?;
        if let Some(ws) = marker
            && !moved
            && ws != route.ws
            && fronts.iter().any(|f| f.id == ws)
        {
            return self.send(
                &body,
                Some(Route {
                    ws,
                    why: Why::Brain,
                }),
            );
        }
        Ok(())
    }
}

impl Repl<'_> {
    /// O cartão da primeira proposta pendente.
    fn show_pending(&self) -> Res<()> {
        if let Some(&id) = self.pending.first() {
            for l in actions::card_lines(&actions::get(&self.c, id)?) {
                println!("{l}");
            }
        }
        Ok(())
    }

    /// Enter: aprova e executa; as pré-condições são conferidas de novo em `actions::execute`.
    fn approve(&mut self, id: i64) -> Res<()> {
        actions::decide(&self.c, self.cfg, id, "aprovada")?;
        let cfg = self.cfg;
        let done = actions::execute(&self.c, cfg, id, |p| match p.kind.as_str() {
            "envio" => slack::send(cfg, &p.args),
            k => Err(format!("o leme ainda não executa «{k}»").into()),
        });
        match done {
            Ok(r) => println!("✓ {r}"),
            Err(e) => println!("✗ proposta {id} falhou: {e}"),
        }
        Ok(())
    }
}

fn turn_record(at: i64, ws: &str, session: &str, model: &str, out: &TurnOut) -> Value {
    json!({
        "t": "turn", "at": at, "ws": ws, "session": session, "model": model, "cost": out.cost,
        "secs": out.secs, "tools": out.tools.len(), "interrupted": out.interrupted,
        "write": out.first["cache_creation_input_tokens"], "read": out.first["cache_read_input_tokens"],
    })
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn comma(x: f64, decimals: usize) -> String {
    format!("{x:.decimals$}").replace('.', ",")
}

/// Os passos de ferramenta de um turno numa linha: `entity 1 · recall 2 · 8,4 s · US$ 0,031`. O
/// passo de um trabalhador (`steps`) toma o lugar da chamada que o pediu, com o modelo, o tempo e o
/// custo dele: `recall 1 · aprofundei (opus · 48 s · US$ 0,41) · 55,1 s · US$ 0,032`.
pub fn fold(tools: &[String], steps: &[Value], done: Option<(f64, f64)>) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for t in tools {
        let name = t.rsplit("__").next().unwrap_or(t).to_lowercase();
        if name == "aprofundar" && !steps.is_empty() {
            continue;
        }
        match counts.iter_mut().find(|(n, _)| *n == name) {
            Some((_, k)) => *k += 1,
            None => counts.push((name, 1)),
        }
    }
    let mut parts: Vec<String> = counts
        .into_iter()
        .map(|(n, k)| format!("{n} {k}"))
        .collect();
    parts.extend(steps.iter().map(research::label));
    if let Some((secs, cost)) = done {
        parts.push(format!("{} s", comma(secs, 1)));
        parts.push(format!("US$ {}", comma(cost, 3)));
    }
    parts.join(" · ")
}

/// Os registros `turn` e os passos de trabalhador (`fundo`) de hoje, do log do mês (e do anterior,
/// se o dia começou nele).
fn turns_today(cfg: &Config, now: i64) -> Res<Vec<Value>> {
    let start = time::day_start(now, cfg.tz_hours);
    let mut months = vec![
        time::date(start, 0)[..7].to_string(),
        time::date(now, 0)[..7].to_string(),
    ];
    months.dedup();
    let mut out = Vec::new();
    for m in months {
        let Ok(s) = std::fs::read_to_string(cfg.data_dir.join("log").join(format!("{m}.jsonl")))
        else {
            continue;
        };
        for line in s
            .lines()
            .filter(|l| l.contains("\"t\":\"turn\"") || l.contains("\"t\":\"fundo\""))
        {
            if let Ok(v) = serde_json::from_str::<Value>(line)
                && v["at"].as_i64().is_some_and(|at| at >= start)
            {
                out.push(v);
            }
        }
    }
    Ok(out)
}

/// O custo de hoje: os turnos e, dentro deles, o que o trabalhador de pesquisa gastou à parte.
pub fn cost_lines(records: &[Value], spent: f64) -> Vec<String> {
    let total: f64 = records.iter().filter_map(|t| t["cost"].as_f64()).sum();
    let (mut deep, mut deep_n, mut turns) = (0.0, 0, 0);
    let mut by: Vec<(String, f64, usize)> = Vec::new();
    for t in records {
        let ws = t["ws"].as_str().unwrap_or("?").to_string();
        let cost = t["cost"].as_f64().unwrap_or(0.0);
        let turn = usize::from(t["t"] != "fundo");
        turns += turn;
        if turn == 0 {
            (deep, deep_n) = (deep + cost, deep_n + 1);
        }
        match by.iter_mut().find(|(w, _, _)| *w == ws) {
            Some((_, c, n)) => (*c, *n) = (*c + cost, *n + turn),
            None => by.push((ws, cost, turn)),
        }
    }
    by.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = vec![
        format!("nesta conversa: US$ {}", comma(spent, 3)),
        format!(
            "hoje: US$ {} em {}",
            comma(total, 3),
            plural(turns, "turno")
        ),
    ];
    out.extend(
        by.into_iter()
            .map(|(ws, c, n)| format!("  {ws}: US$ {} · {}", comma(c, 3), plural(n, "turno"))),
    );
    if deep_n > 0 {
        out.push(format!(
            "  dos quais aprofundar: US$ {} · {}",
            comma(deep, 3),
            plural(deep_n, "chamada")
        ));
    }
    out
}

/// Hoje, sem token: os turnos de cada frente e os eventos do dia.
pub fn today_lines(c: &Connection, cfg: &Config, now: i64) -> Res<Vec<String>> {
    let start = time::day_start(now, cfg.tz_hours);
    let mut out = vec![format!("hoje · {}", time::date(now, cfg.tz_hours))];
    let mut st = c.prepare_cached(
        "SELECT ws, count(*), max(at) FROM round WHERE origin = 'leme' AND at >= ?1 GROUP BY ws ORDER BY 3 DESC",
    )?;
    for row in st.query_map(params![start], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (ws, n, last) = row?;
        let hhmm = &time::minute(last, cfg.tz_hours)[11..];
        out.push(format!(
            "  {ws} · {} · último às {hhmm}",
            plural(n as usize, "turno")
        ));
    }
    let mut st = c.prepare_cached(
        "SELECT kind, count(*) FROM event WHERE at >= ?1 GROUP BY kind ORDER BY 2 DESC",
    )?;
    let events: Vec<String> = st
        .query_map(params![start], |r| {
            Ok(format!(
                "{} {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?
            ))
        })?
        .collect::<Result<_, _>>()?;
    if !events.is_empty() {
        out.push(format!("  eventos: {}", events.join(" · ")));
    }
    if out.len() == 1 {
        out.push("  nada ainda".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    #[test]
    fn folds_tools_and_counts_cost() {
        let tools = [
            "mcp__leme__entity",
            "mcp__leme__recall",
            "mcp__leme__recall",
        ]
        .map(String::from);
        assert_eq!(
            fold(&tools, &[], Some((8.44, 0.0312))),
            "entity 1 · recall 2 · 8,4 s · US$ 0,031"
        );
        let deep = [
            "mcp__leme__recall".to_string(),
            "mcp__leme__aprofundar".into(),
        ];
        let step = json!({"t": "fundo", "model": "opus", "secs": 47.6, "cost": 0.4123});
        assert_eq!(
            fold(&deep, std::slice::from_ref(&step), Some((55.1, 0.032))),
            "recall 1 · aprofundei (opus · 48 s · US$ 0,41) · 55,1 s · US$ 0,032"
        );
        let turns = [
            json!({"ws": "pedidos", "cost": 0.03}),
            json!({"ws": "geral", "cost": 0.01}),
            json!({"ws": "pedidos", "cost": 0.02}),
            json!({"t": "fundo", "ws": "pedidos", "cost": 0.4}),
        ];
        assert_eq!(
            cost_lines(&turns, 0.45),
            [
                "nesta conversa: US$ 0,450",
                "hoje: US$ 0,460 em 3 turnos",
                "  pedidos: US$ 0,450 · 2 turnos",
                "  geral: US$ 0,010 · 1 turno",
                "  dos quais aprofundar: US$ 0,400 · 1 chamada"
            ]
        );
    }

    /// Uma conversa com o `claude` falso: rota, L1 só na primeira mensagem, rodada gravada com a
    /// frente, registro de custo no log e o marcador de rota errada reenviando para a outra frente.
    #[test]
    fn a_message_goes_through_route_brain_and_ledger() {
        let cfg = config("repl");
        brain::tests::use_fake_claude();
        cfg.ensure_data_dir().unwrap();
        std::fs::write(
            fronts::cards_dir(&cfg).join("pedidos.md"),
            "# Pedidos\n\nA tabela_pedidos duplica.\n",
        )
        .unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let mut r = Repl::new(&cfg, c);
        r.handle("a tabela_pedidos duplicou?").unwrap();
        assert!(
            r.last_prompt.starts_with("[leme · frente «pedidos»]"),
            "{}",
            r.last_prompt
        );
        assert!(
            r.last_prompt
                .contains("a tabela_pedidos duplicou?\n\n[leme · agora ")
        );
        r.handle("e agora?").unwrap();
        assert!(
            r.last_prompt.starts_with("e agora?"),
            "sem L1 no segundo turno: {}",
            r.last_prompt
        );
        let rows: Vec<(String, String, String)> =
            r.c.prepare("SELECT ws, origin, text FROM round ORDER BY at")
                .unwrap()
                .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].0.as_str(), rows[0].1.as_str()),
            ("pedidos", "leme")
        );
        assert_eq!(rows[0].2, "a tabela_pedidos duplicou?\n\nresposta 1");
        let turns = turns_today(&cfg, time::now_ms()).unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0]["read"], 6000);
        assert!(
            today_lines(&r.c, &cfg, time::now_ms()).unwrap()[1].starts_with("  pedidos · 2 turnos")
        );
        // `/fundo` manda a pergunta com a ordem de aprofundar, só nessa mensagem.
        r.handle("/fundo por que a tabela_pedidos duplica?")
            .unwrap();
        assert!(
            r.last_prompt.starts_with(&format!(
                "por que a tabela_pedidos duplica?\n\n{FUNDO}\n\n[leme · agora "
            )),
            "{}",
            r.last_prompt
        );
        r.handle("e agora?").unwrap();
        assert!(!r.last_prompt.contains(FUNDO), "{}", r.last_prompt);
        r.pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão: a próxima linha decide. `e` edita e mostra de novo; Enter envia pelo trabalhador
    /// (o falso), com o texto editado; `x` recusa; qualquer outra coisa expira o cartão.
    #[test]
    fn a_card_is_decided_by_the_next_line() {
        brain::tests::use_fake_claude();
        let cfg = config("cartao");
        cfg.ensure_data_dir().unwrap();
        let mut r = Repl::new(&cfg, db::open(&cfg.db_path()).unwrap());
        let propose = |text: &str| {
            actions::open_turn(&cfg, "geral").unwrap();
            let id = actions::propose(
                &r.c,
                &cfg,
                "envio",
                &json!({"canal": "C1", "texto": text}),
                "avisar",
            )
            .unwrap();
            actions::close_turn(&cfg);
            id
        };
        let (a, b, c) = (propose("oi"), propose("dois"), propose("três"));
        r.pending = vec![a];
        r.handle("e").unwrap();
        r.handle("oi, time").unwrap();
        assert_eq!(r.pending, [a], "editado, pede o Enter de novo");
        r.handle("").unwrap();
        assert_eq!(actions::get(&r.c, a).unwrap().status, "feita");
        let texts: Vec<Value> = slack::tests::rules(&cfg)
            .into_iter()
            .filter_map(|r| r.get("entrada").cloned())
            .collect();
        assert_eq!(
            texts[0]["message"], "oi, time",
            "o portão recebe o texto editado"
        );
        r.pending = vec![b];
        r.handle("x").unwrap();
        assert_eq!(actions::get(&r.c, b).unwrap().status, "recusada");
        r.pending = vec![c];
        r.handle("/custo").unwrap();
        assert_eq!(actions::get(&r.c, c).unwrap().status, "expirada");
        assert!(r.pending.is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    fn svg(lines: &[(&str, String)]) -> String {
        let (w, lh, pad) = (820, 22, 18);
        let h = pad * 2 + lh * lines.len();
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"#1d1f21\"/><g font-family=\"DejaVu Sans Mono, monospace\" font-size=\"14\">"
        );
        for (i, (color, text)) in lines.iter().enumerate() {
            let esc = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            svg += &format!(
                "<text x=\"{pad}\" y=\"{}\" fill=\"{color}\" xml:space=\"preserve\">{esc}</text>",
                pad + lh * (i + 1) - 6
            );
        }
        svg + "</g></svg>"
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava o cartão de envio em SVG.
    #[test]
    #[ignore]
    fn pictures_card() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let cfg = config("pictures-card");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos").unwrap();
        actions::contaminate(&cfg).unwrap();
        let args = json!({"canal": "C0LOJA42", "fio": "1765800000.000100",
            "texto": "A duplicação voltou pela importação em lote, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar."});
        let id = actions::propose(
            &c,
            &cfg,
            "envio",
            &args,
            "o time perguntou no fio se era o mesmo erro",
        )
        .unwrap();
        actions::close_turn(&cfg);
        let tools = [
            "mcp__leme__ler_slack",
            "mcp__leme__entity",
            "mcp__leme__propor_envio",
        ]
        .map(String::from);
        let (white, dim, accent) = ("#e6e6e6", "#8a8a8a", "#7fb4ff");
        let mut lines: Vec<(&str, String)> = vec![
            (
                accent,
                "› responde no fio do time que a duplicação voltou por outro motivo".into(),
            ),
            (dim, "→ pedidos · continua".into()),
            (
                white,
                "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a".into(),
            ),
            (white, "resposta abaixo; nada sai sem o seu Enter.".into()),
            (dim, fold(&tools, &[], Some((11.2, 0.042)))),
            (dim, "⚠ turno contaminado: entrou texto de terceiros".into()),
        ];
        lines.extend(
            actions::card_lines(&actions::get(&c, id).unwrap())
                .into_iter()
                .map(|l| (white, l)),
        );
        lines.push((accent, "› ".into()));
        lines.push((
            white,
            "✓ enviado e conferido no fio 1765800000.000100 do canal C0LOJA42".into(),
        ));
        lines.push((accent, "› ".into()));
        std::fs::write(dir.join("cartao.svg"), svg(&lines)).unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava o `/fundo` em SVG: o passo
    /// do trabalhador dobrado na linha do turno e o custo dele à parte no `/custo`.
    #[test]
    #[ignore]
    fn pictures_fundo() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let tools = ["mcp__leme__recall", "Read", "mcp__leme__aprofundar"].map(String::from);
        let step = json!({"t": "fundo", "model": "opus", "secs": 47.6, "cost": 0.412});
        let (white, dim, accent) = ("#e6e6e6", "#8a8a8a", "#7fb4ff");
        let mut lines: Vec<(&str, String)> = vec![
            (
                accent,
                "› /fundo por que a importação em lote duplica pedido e o webhook não?".into(),
            ),
            (dim, "→ pedidos · continua".into()),
            (
                white,
                "A importação grava antes de conferir a chave: o lote abre uma transação por"
                    .into(),
            ),
            (
                white,
                "arquivo e só checa o número do pedido no commit (src/importacao.rs:40-58). O"
                    .into(),
            ),
            (
                white,
                "webhook confere a chave antes de gravar desde a acme/loja#12 (src/webhook.rs:22)."
                    .into(),
            ),
            (
                dim,
                fold(&tools, std::slice::from_ref(&step), Some((55.1, 0.032))),
            ),
            (accent, "› /custo".into()),
        ];
        let turns = [
            json!({"ws": "pedidos", "cost": 0.032}),
            json!({"ws": "pedidos", "cost": 0.012}),
            json!({"t": "fundo", "ws": "pedidos", "cost": 0.412}),
            json!({"ws": "fretes", "cost": 0.034}),
        ];
        lines.extend(cost_lines(&turns, 0.456).into_iter().map(|l| (white, l)));
        lines.push((accent, "› ".into()));
        std::fs::write(dir.join("fundo.svg"), svg(&lines)).unwrap();
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava a tela da REPL em SVG.
    #[test]
    #[ignore]
    fn pictures_repl() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let cfg = config("pictures");
        let cards = fronts::cards_dir(&cfg);
        std::fs::write(
            cards.join("pedidos.md"),
            "# Pedidos\n\nA tabela_pedidos duplica linhas.\n",
        )
        .unwrap();
        std::fs::write(
            cards.join("fretes.md"),
            "# Fretes\n\nCotação pelos correios, tabela_fretes.\n",
        )
        .unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let fs = fronts::sync(&c, &cfg).unwrap();
        let now = time::now_ms();
        let msg = "a tabela_pedidos voltou a duplicar linha?";
        let (route, _) = router::route(
            &c,
            &cfg,
            &fs,
            msg,
            Some(("fretes", now - 3 * 3_600_000)),
            now,
        )
        .unwrap();
        let tools = [
            "mcp__leme__entity",
            "mcp__leme__recall",
            "mcp__leme__recall",
        ]
        .map(String::from);
        for (i, at) in [(1, now - 7_200_000), (2, now - 60_000)] {
            c.execute(
                "INSERT INTO round(id, ws, at, origin, src, text) VALUES(?1, 'pedidos', ?2, 'leme', 'x', 'y')",
                params![format!("r{i}"), at],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO event(at, kind, ref) VALUES(?1, 'merge', 'acme/loja#12')",
            [now - 1000],
        )
        .unwrap();
        let (white, dim, accent) = ("#e6e6e6", "#8a8a8a", "#7fb4ff");
        let mut lines: Vec<(&str, String)> = vec![
            (
                dim,
                format!("leme · {} · /ajuda", fronts::index_line(&fs, now)),
            ),
            (accent, format!("› {msg}")),
            (dim, route.line()),
            (
                white,
                "Voltou, mas não pelo mesmo motivo. A dedup da acme/loja#12 entrou em 18/11".into(),
            ),
            (
                white,
                "(mergeado ✓) e trata o reenvio do webhook; o caso de hoje é a importação em"
                    .into(),
            ),
            (
                white,
                "lote, que grava antes de conferir a chave (src/importacao.rs:40-58).".into(),
            ),
            (dim, fold(&tools, &[], Some((8.4, 0.031)))),
            (accent, "› /custo".into()),
        ];
        let turns = [
            json!({"ws": "pedidos", "cost": 0.031}),
            json!({"ws": "pedidos", "cost": 0.012}),
            json!({"ws": "fretes", "cost": 0.034}),
        ];
        lines.extend(cost_lines(&turns, 0.043).into_iter().map(|l| (white, l)));
        lines.push((accent, "› /hoje".into()));
        lines.extend(
            today_lines(&c, &cfg, now)
                .unwrap()
                .into_iter()
                .map(|l| (white, l)),
        );
        lines.push((accent, "› ".into()));
        std::fs::write(dir.join("repl.svg"), svg(&lines)).unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
