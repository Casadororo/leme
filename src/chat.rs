//! O núcleo da conversa: a rota antes da resposta, os passos de ferramenta dobrados numa linha, os
//! cartões de proposta, os comandos sem token (`/frente`, `/mover`, `/por-que`, `/custo`, `/hoje`) e o
//! `/fundo`, que manda a pergunta com a ordem de aprofundar.
//! Roda numa thread própria; o que mostra sai como `Out` pelo canal, e a tela é da TUI (`tui.rs`).

use crate::brain::{self, Event, Pool, TurnOut};
use crate::config::Config;
use crate::db::Log;
use crate::fronts::{self, slug};
use crate::router::{self, Route, Why};
use crate::{Res, actions, check, context, db, ingest, redact, research, slack, time, watch};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// Ctrl+C (ou `/parar`) com um turno rodando: o cérebro recebe o interrupt documentado, e o
/// trabalhador que estiver rodando (o `aprofundar`), o pedido de parar.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// Do 3º turno em diante, o começo do turno só escreve a última resposta e a mensagem nova (fase 0:
/// ~20 tokens além delas). Bem mais que isso é o prefixo inteiro de novo.
const CACHE_ALERT: i64 = 4_000;
const WATCH_EVERY: Duration = Duration::from_secs(5 * 60);

/// O que o `/fundo` acrescenta à mensagem: a ordem de aprofundar, que vem do operador.
const FUNDO: &str = "[leme · /fundo: o operador pediu para aprofundar. Chame mcp__leme__aprofundar \
                     com a pergunta e o contexto antes de responder.]";

const HELP: &str =
    "/frente [nome]   lista as frentes, ou passa a falar com uma (cria o cartão se não existe)
/mover <frente>  reenvia a última mensagem para outra frente
/fundo <pergunta> manda a pergunta ao trabalhador de pesquisa, com o modelo forte
/por-que         o que entrou no último prompt
/custo           quanto custou hoje e nesta conversa
/hoje            o que aconteceu hoje, por frente
/parar           interrompe o turno e o trabalhador que estiver rodando (como Ctrl+C)
/sair            sai (como Ctrl+D com a linha vazia)
teclas: Shift+Enter, Alt+Enter ou \\ e Enter quebram a linha · ↑↓ histórico · Ctrl+R busca
        PgUp/PgDn rolam · Ctrl+C interrompe; parado, pede para sair · Esc cancela";

/// O tipo de uma linha, para a tela escolher o estilo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    /// Rota, passos, avisos do núcleo.
    Dim,
    Warn,
    /// O cartão de uma proposta.
    Card,
    /// A mensagem do operador, como ele a mandou.
    Mine,
}

/// O que o núcleo manda para a tela.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Line(Kind, String),
    /// A linha dos passos de ferramenta enquanto o turno anda; a próxima `Line` a substitui.
    Live(String),
    /// A frente da conversa mudou.
    Front(String),
    Busy(bool),
    Quit,
}

pub struct Chat<'a> {
    cfg: &'a Config,
    tx: Sender<Out>,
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

/// O núcleo numa thread: cada linha da tela vira um `handle`, um por vez; parado, aposenta os
/// cérebros quietos. Acaba quando a tela fecha o canal ou o operador manda `/sair`.
pub fn core(cfg: &Config, lines: Receiver<String>, tx: Sender<Out>) -> Res<()> {
    cfg.ensure_data_dir()?;
    let mut chat = Chat::new(cfg, db::open(&cfg.db_path())?, tx.clone());
    let fronts = fronts::sync(&chat.c, cfg)?;
    chat.say(
        Kind::Dim,
        format!(
            "leme · {} · /ajuda",
            fronts::index_line(&fronts, time::now_ms())
        ),
    );
    let mut tick = std::time::Instant::now();
    loop {
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let _ = tx.send(Out::Busy(true));
                let done = chat.handle(line.trim_end());
                let _ = tx.send(Out::Busy(false));
                match done {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(e) => chat.say(Kind::Warn, format!("erro: {e}")),
                }
            }
            Err(RecvTimeoutError::Timeout) if tick.elapsed() > Duration::from_secs(60) => {
                tick = std::time::Instant::now();
                chat.pool.retire_idle(time::now_ms());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    chat.pool.shutdown();
    let _ = tx.send(Out::Quit);
    Ok(())
}

/// A cada 5 min, ao lado da conversa: o ingest (a memória acompanha as outras sessões) e o vigia do
/// gh (os merges viram eventos do L3). A primeira passada roda ao abrir.
pub fn watcher(cfg: &Config, quit: &AtomicBool) {
    let mut last: Option<std::time::Instant> = None;
    while !quit.load(Ordering::SeqCst) {
        if last.is_none_or(|t| t.elapsed() >= WATCH_EVERY) {
            last = Some(std::time::Instant::now());
            let _ = ingest::ingest(cfg);
            let _ = watch::pass(cfg, |a| check::run("gh", a));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

impl<'a> Chat<'a> {
    pub fn new(cfg: &'a Config, c: Connection, tx: Sender<Out>) -> Chat<'a> {
        Chat {
            cfg,
            tx,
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
    pub fn handle(&mut self, line: &str) -> Res<bool> {
        if let Some(id) = self.editing.take() {
            match line {
                "" => self.say(Kind::Dim, "texto vazio: ficou o anterior"),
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
                    self.say(Kind::Dim, format!("proposta {id} recusada"));
                    self.show_pending()?;
                    return Ok(false);
                }
                "e" => {
                    self.editing = Some(id);
                    self.say(Kind::Dim, "texto novo, numa linha:");
                    return Ok(false);
                }
                _ => {
                    for id in std::mem::take(&mut self.pending) {
                        actions::decide(&self.c, self.cfg, id, "expirada")?;
                        self.say(Kind::Dim, format!("proposta {id} expirou: nada foi feito"));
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
                    self.say(
                        Kind::Text,
                        format!(
                            "{mark} {} · {} · {}",
                            f.id,
                            f.state.as_str(),
                            fronts::ago(now - f.last_active)
                        ),
                    );
                }
            }
            "/frente" => {
                let (path, created) = fronts::create(self.cfg, arg)?;
                if created {
                    self.say(Kind::Dim, format!("cartão novo: {}", path.display()));
                }
                self.current = Some((slug(arg), now));
                self.say(Kind::Dim, format!("→ {} · escolhida", slug(arg)));
                let _ = self.tx.send(Out::Front(slug(arg)));
            }
            "/mover" => match (self.last.clone(), arg.is_empty()) {
                (_, true) => self.say(Kind::Text, "diga a frente: /mover <frente>"),
                (None, _) => self.say(Kind::Text, "nada para mover ainda"),
                (Some(msg), _) => {
                    let ws = slug(arg);
                    if !fronts::sync(&self.c, self.cfg)?.iter().any(|f| f.id == ws) {
                        self.say(
                            Kind::Text,
                            format!("não há a frente «{ws}»; /frente {ws} cria"),
                        );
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
            "/por-que" if self.last_prompt.is_empty() => self.say(Kind::Text, "nenhum turno ainda"),
            "/por-que" => {
                let tokens = self.last_prompt.chars().count() / 4;
                self.say(
                    Kind::Dim,
                    format!("≈{tokens} tokens além do que já estava no cérebro:"),
                );
                self.say(Kind::Text, self.last_prompt.clone());
            }
            "/fundo" if arg.is_empty() => {
                self.say(Kind::Text, "diga a pergunta: /fundo <pergunta>")
            }
            "/fundo" => {
                self.deep = true;
                let sent = self.send(arg, None);
                self.deep = false;
                sent?;
            }
            "/custo" => {
                for l in cost_lines(&turns_today(self.cfg, now)?, self.spent) {
                    self.say(Kind::Text, l);
                }
            }
            "/hoje" => {
                for l in today_lines(&self.c, self.cfg, now)? {
                    self.say(Kind::Text, l);
                }
            }
            _ => self.say(Kind::Text, HELP),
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
        self.say(Kind::Dim, route.line());
        let _ = self.tx.send(Out::Front(route.ws.clone()));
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
        let mut seen: Vec<String> = Vec::new();
        let tx = self.tx.clone();
        let out = b.turn(&prompt, &STOP, |e| match e {
            Event::Tool(name) => {
                seen.push(name.to_string());
                let _ = tx.send(Out::Live(fold(&seen, &[], None)));
            }
            Event::Text(t) => {
                let _ = tx.send(Out::Line(Kind::Text, t.to_string()));
            }
        });
        let turn = actions::close_turn(cfg).unwrap_or_default();
        let contaminated = turn["contaminado"] == true;
        let steps = turn["passos"].as_array().cloned().unwrap_or_default();
        let out = out?;
        let tx = self.tx.clone();
        let say = |kind, text: String| {
            let _ = tx.send(Out::Line(kind, text));
        };
        say(
            Kind::Dim,
            fold(&out.tools, &steps, Some((out.secs, out.cost))),
        );
        if deep && !out.tools.iter().any(|t| t.ends_with("__aprofundar")) {
            say(
                Kind::Warn,
                "⚠ /fundo: o cérebro não chamou o aprofundar".into(),
            );
        }
        if out.interrupted {
            say(Kind::Dim, "(interrompido)".into());
        }
        if contaminated {
            say(
                Kind::Warn,
                "⚠ turno contaminado: entrou texto de terceiros".into(),
            );
        }
        if let Some(e) = &out.error {
            say(Kind::Warn, format!("erro: {e}"));
        }
        let wrote = out.first["cache_creation_input_tokens"]
            .as_i64()
            .unwrap_or(0);
        if b.turns >= 3 && wrote > CACHE_ALERT {
            say(
                Kind::Warn,
                format!(
                    "⚠ cache quebrou: o turno começou escrevendo {wrote} tokens (flags, MCP ou versão mudaram?)"
                ),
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

impl Chat<'_> {
    fn say(&self, kind: Kind, text: impl Into<String>) {
        let _ = self.tx.send(Out::Line(kind, text.into()));
    }

    /// O cartão da primeira proposta pendente.
    fn show_pending(&self) -> Res<()> {
        if let Some(&id) = self.pending.first() {
            for l in actions::card_lines(&actions::get(&self.c, id)?) {
                self.say(Kind::Card, l);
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
            Ok(r) => self.say(Kind::Text, format!("✓ {r}")),
            Err(e) => self.say(Kind::Warn, format!("✗ proposta {id} falhou: {e}")),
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
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut r = Chat::new(&cfg, c, tx);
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
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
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
}
