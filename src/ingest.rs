//! `leme ingest`: os prompts (`history.jsonl`) e a prosa dos transcripts (`projects/**/*.jsonl`)
//! da conta configurada viram rodadas redigidas no log e no banco, de forma incremental.

use crate::Res;
use crate::config::Config;
use crate::db::{self, Round};
use crate::entities::Extractor;
use crate::redact::redact;
use crate::time::{self, now_ms};
use regex::bytes::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Linhas maiores que isto são saída de ferramenta ou anexo, nunca prosa.
const MAX_LINE: usize = 120_000;
/// Quanto um lote do ingest segura a escrita, no máximo (mais uma rodada); o tempo, não a contagem,
/// porque uma rodada com centenas de chaves pesa como dezenas das comuns.
const BATCH: Duration = Duration::from_millis(100);
/// A última rodada de um transcript só se fecha quando ele está parado há esse tempo.
const IDLE_MS: i64 = 30 * 60_000;
/// Mensagens de usuário que são saída de comando ou texto de terceiros, não prompt.
const DROP: [&str; 6] = [
    "<bash-stdout>",
    "<bash-stderr>",
    "<local-command-stdout>",
    "<local-command-stderr>",
    "<artifact-content-authored-by-others>",
    "<local-command-caveat>",
];

pub struct Stats {
    pub files: usize,
    pub bytes: u64,
    pub new_rounds: usize,
    pub failed: Vec<String>,
}

struct Parsed {
    rel: String,
    offset: u64,
    line: u64,
    rounds: Vec<(Round, Vec<String>)>,
}

struct Ctx<'a> {
    x: &'a Extractor,
    /// Sessões que nasceram na pasta de dados do leme (os cérebros dele) não entram.
    skip: String,
}

impl Ctx<'_> {
    /// `born` é a pasta em que a conversa nasceu: a de trabalho pode passar por uma temporária no
    /// meio (um checkout descartável) sem deixar de ser trabalho.
    fn finish(&self, mut r: Round, born: &str) -> Option<(Round, Vec<String>)> {
        if Path::new(&r.project).starts_with(&self.skip)
            || throwaway(born, &self.skip)
            || r.text.trim().is_empty()
        {
            return None;
        }
        r.text = redact(&r.text).into_owned();
        let ents = self.x.extract(&r.text);
        Some((r, ents))
    }
}

/// Pasta descartável: a temporária do sistema, a de um job do Claude Code (`jobs/<id>/tmp`) e as
/// vizinhas da pasta de dados com o nome dela (`<dados>-<algo>`), onde o leme é testado; só quando os
/// dados estão numa pasta oculta, como no padrão, porque fora dela a vizinha pode ser um repositório.
/// O que roda ali é juiz, sonda e prova: não é o trabalho de ninguém, e na memória só tira o lugar do
/// que é.
fn throwaway(project: &str, data: &str) -> bool {
    let p = Path::new(project);
    let parts: Vec<_> = p.iter().filter_map(|c| c.to_str()).collect();
    let job = |w: &[&str]| {
        w[0] == "jobs"
            && w[1].len() == 8
            && w[1].bytes().all(|b| b.is_ascii_hexdigit())
            && w[2] == "tmp"
    };
    let hidden = Path::new(data)
        .iter()
        .any(|c| c.to_string_lossy().starts_with('.'));
    let temp = std::env::temp_dir(); // vazia com `TMPDIR=`, e todo caminho começa com o vazio
    (!temp.as_os_str().is_empty() && p.starts_with(temp))
        || p.starts_with("/tmp")
        || p.starts_with("/var/tmp")
        || (hidden && project.starts_with(&format!("{data}-")))
        || parts.windows(3).any(job)
}

pub fn ingest(cfg: &Config) -> Res<Stats> {
    cfg.ensure_data_dir()?;
    let conn = db::open(&cfg.db_path())?;
    let ctx = Ctx {
        x: &cfg.extractor,
        skip: cfg.data_dir.to_string_lossy().into_owned(),
    };
    let mut files = Vec::new();
    walk(&cfg.sessions_root(), &mut files)?;
    let sessions: HashSet<String> = files
        .iter()
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .collect();

    // O que mudou desde o último cursor, os maiores primeiro para dividir bem entre as threads.
    let now = now_ms();
    enum Source {
        Claude,
        Agy { conv: String },
    }
    struct Job {
        path: PathBuf,
        rel: String,
        cur: (u64, u64),
        idle: bool,
        len: u64,
        src: Source,
    }
    let mut jobs: Vec<Job> = Vec::new();
    for path in files {
        let rel = rel(
            cfg.sessions_root().parent().unwrap_or(&cfg.claude_dir),
            &path,
        );
        let meta = std::fs::metadata(&path)?;
        let cur = db::cursor(&conn, &rel)?;
        if meta.len() != cur.0 {
            let mtime = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis() as i64;
            jobs.push(Job {
                path,
                rel,
                cur,
                idle: now - mtime > IDLE_MS,
                len: meta.len(),
                src: Source::Claude,
            });
        }
    }
    let mut agy_files = Vec::new();
    if cfg.backend == crate::config::Backend::Agy || cfg.agy_dir_set {
        walk_agy(&cfg.agy_dir.join("brain"), &mut agy_files)?;
    }
    for (conv, path) in agy_files {
        let rel = format!("agy/{conv}/transcript.jsonl");
        let meta = std::fs::metadata(&path)?;
        let cur = db::cursor(&conn, &rel)?;
        if meta.len() != cur.0 {
            let mtime = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis() as i64;
            jobs.push(Job {
                path,
                rel,
                cur,
                idle: now - mtime > IDLE_MS,
                len: meta.len(),
                src: Source::Agy { conv },
            });
        }
    }
    jobs.sort_by_key(|j| std::cmp::Reverse(j.len));
    let bytes = jobs.iter().map(|j| j.len.saturating_sub(j.cur.0)).sum();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let results: Vec<Result<Parsed, String>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let r = match &job.src {
                            Source::Claude => {
                                transcript(&job.path, &job.rel, job.cur, job.idle, &ctx)
                            }
                            Source::Agy { conv } => {
                                agy_transcript(&job.path, &job.rel, conv, job.cur, job.idle, &ctx)
                            }
                        };
                        out.push(r.map_err(|e| format!("{}: {e}", job.rel)));
                    }
                    out
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_default())
            .collect()
    });
    let mut parsed = Vec::new();
    let mut failed = Vec::new();
    for r in results {
        match r {
            Ok(p) => parsed.push(p),
            Err(e) => failed.push(e),
        }
    }
    let hist = cfg.claude_dir.join("history.jsonl");
    if hist.exists() {
        let cur = db::cursor(&conn, "history.jsonl")?;
        parsed
            .push(history(&hist, cur, &sessions, &ctx).map_err(|e| format!("history.jsonl: {e}"))?);
    }

    // Em lotes de `BATCH`, cada um numa transação que pega a escrita no começo: o primeiro ingest de
    // um histórico inteiro (dezenas de MB) numa transação só prendia o banco por mais que a espera,
    // e a aprovação ou o fim de um turno ao lado davam «database is locked». O cursor de um arquivo
    // vai no lote da última rodada dele; um lote que cai no meio só se repete (o id da rodada não
    // entra duas vezes).
    let new_log = || db::Log::new(cfg.data_dir.join("log"));
    let (mut log, mut tx, mut since) = (new_log(), db::write(&conn)?, Instant::now());
    let mut new_rounds = 0;
    for p in &parsed {
        for (r, ents) in &p.rounds {
            if db::insert(&tx, r, ents, &cfg.extractor)? {
                log.append(r.at, &r.to_log())?;
                new_rounds += 1;
            }
            if since.elapsed() >= BATCH {
                log.sync()?; // o log (a verdade) vai para o disco antes do índice
                tx.commit()?;
                // ponytail: uma pausa curta deixa quem espera (o POLL de 5 ms do `db`) gravar entre
                // dois lotes; uma fila justa só com outro tipo de trava no banco.
                std::thread::sleep(Duration::from_millis(20));
                (log, tx, since) = (new_log(), db::write(&conn)?, Instant::now());
            }
        }
        db::set_cursor(&tx, &p.rel, p.offset, p.line)?;
    }
    log.sync()?;
    tx.commit()?;
    Ok(Stats {
        files: jobs.len(),
        bytes,
        new_rounds,
        failed,
    })
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Res<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", dir.display()).into()),
    };
    for e in rd.flatten() {
        let (p, ft) = (e.path(), e.file_type()?);
        if ft.is_dir() && e.file_name() != "subagents" {
            walk(&p, out)?;
        } else if ft.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
    Ok(())
}

fn walk_agy(brain_dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Res<()> {
    let rd = match std::fs::read_dir(brain_dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", brain_dir.display()).into()),
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let conv = e.file_name().to_string_lossy().into_owned();
        let t = p
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if t.is_file() {
            out.push((conv, t));
        }
    }
    Ok(())
}

/// Extrai o pedido do operador dentro de `<USER_REQUEST>...</USER_REQUEST>` (ou o conteúdo inteiro
/// se não houver as tags).
fn extract_user_request(content: &str) -> String {
    if let Some(start) = content.find("<USER_REQUEST>") {
        let rest = &content[start + "<USER_REQUEST>".len()..];
        let body = rest
            .find("</USER_REQUEST>")
            .map_or(rest, |end| &rest[..end]);
        return body.trim().to_string();
    }
    content.trim().to_string()
}

/// Tenta descobrir o diretório de trabalho (`cwd`) de uma linha `USER_INPUT` do `agy` (pelo campo
/// `cwd` ou pelas linhas de `<ADDITIONAL_METADATA>`).
fn extract_agy_cwd(v: &Value, content: &str) -> Option<String> {
    if let Some(c) = v["cwd"].as_str().filter(|s| !s.trim().is_empty()) {
        return Some(c.trim().to_string());
    }
    for line in content.lines() {
        let trimmed = line.trim();
        for prefix in [
            "Command Working Directory:",
            "Working Directory:",
            "cwd:",
            "Workspace:",
        ] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let p = rest.trim();
                if !p.is_empty() {
                    return Some(p.to_string());
                }
            }
        }
    }
    None
}

/// Prompts internos do próprio leme (cérebros, pesquisa, trabalhadores) que não devem entrar como
/// sessões externas mesmo quando o `cwd` não aparece na linha.
fn is_internal_prompt(text: &str) -> bool {
    let head = text.trim_start();
    [
        "[leme ·",
        "Você é a pesquisa do leme:",
        "Você é o leitor ",
        "Você é o escritor ",
        "Você é o enviador ",
        "Você resume para o painel do leme",
        "Escreva o título de uma pesquisa",
    ]
    .iter()
    .any(|p| head.starts_with(p))
}

/// Analisa uma linha de `transcript.jsonl` do `agy` (`USER_INPUT` e `PLANNER_RESPONSE`).
fn agy_prose(line: &[u8], conv: &str, seen_cwd: &mut String) -> Option<Prose> {
    let v: Value = serde_json::from_slice(line).ok()?;
    let typ = v["type"].as_str()?;
    let source = v["source"].as_str().unwrap_or_default();
    let content = v["content"].as_str()?;
    if let Some(cwd) = extract_agy_cwd(&v, content) {
        *seen_cwd = cwd;
    }
    let step_idx = v["step_index"].as_u64().unwrap_or(0);
    let at = time::parse_iso_ms(v["created_at"].as_str().unwrap_or_default())?;
    let short_conv = &conv[..conv.len().min(12)];
    match (typ, source) {
        ("USER_INPUT", "USER_EXPLICIT" | "") => {
            let text = extract_user_request(content);
            if text.is_empty() || is_internal_prompt(&text) {
                return None;
            }
            Some(Prose {
                kind: Kind::Prompt,
                id: format!("agy-{short_conv}-{step_idx}"),
                at,
                session: conv.to_string(),
                project: seen_cwd.clone(),
                text,
            })
        }
        ("PLANNER_RESPONSE", "MODEL") => {
            let text = content.trim().to_string();
            if text.is_empty() {
                return None;
            }
            Some(Prose {
                kind: Kind::Reply,
                id: format!("agy-{short_conv}-{step_idx}"),
                at,
                session: conv.to_string(),
                project: seen_cwd.clone(),
                text,
            })
        }
        _ => None,
    }
}

/// Lê incrementalmente um `transcript.jsonl` do `agy` a partir do cursor.
fn agy_transcript(
    path: &Path,
    rel: &str,
    conv: &str,
    cur: (u64, u64),
    idle: bool,
    ctx: &Ctx,
) -> Res<Parsed> {
    let mut f = File::open(path)?;
    let (mut off, mut line) = if cur.0 > f.metadata()?.len() {
        (0, 0)
    } else {
        cur
    };
    // Se estamos retomando no meio do arquivo, espiamos o começo para recuperar o `cwd` da sessão
    // (e garantir que sessões em `cfg.data_dir` continuem sendo puladas).
    let mut seen_cwd = String::new();
    if off > 0 {
        let mut head_rd = BufReader::new(&f);
        let mut head_buf = Vec::new();
        for _ in 0..8 {
            head_buf.clear();
            let n = head_rd.read_until(b'\n', &mut head_buf)?;
            if n == 0 {
                break;
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&head_buf)
                && let Some(c) = v["content"].as_str()
                && let Some(cwd) = extract_agy_cwd(&v, c)
            {
                seen_cwd = cwd;
                break;
            }
        }
    }
    f.seek(SeekFrom::Start(off))?;
    let mut rd = BufReader::with_capacity(1 << 20, f);
    let mut buf = Vec::new();
    let mut rounds = Vec::new();
    let mut open: Option<(Round, u64)> = None;
    let (mut keep_off, mut keep_line) = (off, line);
    let close = |o: Option<(Round, u64)>, last: u64, rounds: &mut Vec<_>| {
        if let Some((mut r, first)) = o {
            r.src = format!("{rel}:{first}-{last}");
            let born = r.project.clone();
            rounds.extend(ctx.finish(r, &born));
        }
    };
    loop {
        buf.clear();
        let n = rd.read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        let line_off = off;
        off += n as u64;
        line += 1;
        if n > MAX_LINE {
            continue;
        }
        let Some(p) = agy_prose(&buf, conv, &mut seen_cwd) else {
            continue;
        };
        match (p.kind, &mut open) {
            (Kind::Reply, Some((r, _))) => {
                r.text.push_str("\n\n");
                r.text.push_str(&p.text);
                r.src = line.to_string();
            }
            (Kind::Reply, None) => {}
            (Kind::Prompt, _) => {
                let last = open
                    .as_ref()
                    .map_or(line - 1, |(r, _)| r.src.parse().unwrap_or(line - 1));
                close(open.take(), last, &mut rounds);
                (keep_off, keep_line) = (line_off, line - 1);
                open = Some((
                    Round {
                        ws: String::new(),
                        id: p.id,
                        at: p.at,
                        origin: "sessão",
                        session: p.session,
                        project: p.project,
                        src: line.to_string(),
                        text: p.text,
                    },
                    line,
                ));
            }
        }
    }
    match open {
        Some((r, first)) if idle => {
            let last = r.src.parse().unwrap_or(first);
            close(Some((r, first)), last, &mut rounds);
            (keep_off, keep_line) = (off, line);
        }
        Some(_) => {}
        None => (keep_off, keep_line) = (off, line),
    }
    Ok(Parsed {
        rel: rel.to_string(),
        offset: keep_off,
        line: keep_line,
        rounds,
    })
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) enum Kind {
    Prompt,
    Reply,
}

pub(crate) struct Prose {
    pub kind: Kind,
    pub id: String,
    pub at: i64,
    session: String,
    project: String,
    pub text: String,
}

/// A prosa de uma linha de transcript, se houver: prompt do operador ou texto da resposta.
pub(crate) fn prose(line: &[u8]) -> Option<Prose> {
    static TYPE: OnceLock<Regex> = OnceLock::new();
    let re = TYPE.get_or_init(|| Regex::new(r#""type":"(?:user|assistant)""#).expect("regex"));
    if !re.is_match(line) {
        return None;
    }
    let v: Value = serde_json::from_slice(line).ok()?;
    let user = match v["type"].as_str()? {
        "user" => true,
        "assistant" => false,
        _ => return None,
    };
    if v["isSidechain"] == true || v["isMeta"] == true {
        return None;
    }
    let text = match &v["message"]["content"] {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let head = text.trim_start();
    if head.is_empty() || (user && DROP.iter().any(|t| head.starts_with(t))) {
        return None;
    }
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Some(Prose {
        // O resultado de uma tarefa em background chega como mensagem de usuário, mas é resposta.
        kind: if user && !head.starts_with("<task-notification>") {
            Kind::Prompt
        } else {
            Kind::Reply
        },
        id: s("uuid"),
        at: time::parse_iso_ms(v["timestamp"].as_str().unwrap_or_default())?,
        session: s("sessionId"),
        project: s("cwd"),
        text,
    })
}

/// Quantas conversas a lista mostra, e quanto de uma volta de cada vez.
const LISTED: usize = 15;
const WINDOW: usize = 12_000;

/// As conversas do Claude Code para o cérebro (`ler_conversa`): só os pedidos e as respostas, nunca o
/// que as ferramentas trouxeram, com os segredos redigidos. Sem `id`, as mais recentes; com o id da
/// conversa, a parte mais recente dela, e `skip` mensagens do fim ficam de fora. A rodada em
/// `marked` («não vale mais») não vem.
pub fn conversation(
    cfg: &Config,
    id: Option<&str>,
    skip: usize,
    marked: &HashSet<String>,
) -> Res<String> {
    let mut files = Vec::new();
    walk(&cfg.sessions_root(), &mut files)?;
    let Some(id) = id else {
        let modified = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        files.sort_by_key(|p| std::cmp::Reverse(modified(p)));
        let own = cfg.data_dir.to_string_lossy().into_owned();
        let mut out = String::new();
        for path in &files {
            let first = BufReader::new(File::open(path)?)
                .split(b'\n')
                .map_while(Result::ok)
                .take(200)
                .find_map(|l| prose(&l).filter(|p| matches!(p.kind, Kind::Prompt)));
            // As conversas do próprio leme já estão aqui: não são trabalho dele.
            let Some(p) = first.filter(|p| !p.project.starts_with(&own)) else {
                continue;
            };
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            out += &format!(
                "- {name} · {} · {} · {}\n",
                time::minute(p.at, cfg.tz_hours),
                cfg.project_name(&p.project),
                crate::context::cut(&redact(&p.text).replace('\n', " "), 120)
            );
            if out.lines().count() >= LISTED {
                break;
            }
        }
        return Ok(match out.is_empty() {
            true => "não há conversa guardada".into(),
            false => out,
        });
    };
    let Some(path) = files
        .iter()
        .find(|p| p.file_stem().is_some_and(|s| s == id))
    else {
        return Ok(format!("não há conversa com o id {id}"));
    };
    let (mut all, mut gone) = (Vec::new(), false);
    for line in BufReader::new(File::open(path)?).split(b'\n') {
        let Some(p) = prose(&line?) else { continue };
        // A rodada é o pedido e as respostas até o próximo, com o id do pedido.
        if matches!(p.kind, Kind::Prompt) {
            gone = marked.contains(&p.id);
        }
        if gone {
            continue;
        }
        let who = match p.kind {
            Kind::Prompt => "operador",
            Kind::Reply => "resposta",
        };
        all.push(format!(
            "{} · {who}: {}",
            time::minute(p.at, cfg.tz_hours),
            redact(&p.text)
        ));
    }
    let end = all.len().saturating_sub(skip);
    let (mut start, mut size) = (end, 0);
    while start > 0 && (start == end || size + all[start - 1].len() <= WINDOW) {
        start -= 1;
        size += all[start].len();
    }
    let mut out = all[start..end]
        .iter()
        .map(|m| crate::context::cut(m, WINDOW))
        .collect::<Vec<_>>()
        .join("\n\n");
    if start > 0 {
        out = format!(
            "[há {start} mensagens antes: pular={}]\n\n{out}",
            all.len() - start
        );
    }
    Ok(out)
}

/// A pasta em que a conversa nasceu: o primeiro `cwd` do transcript, que vem nas primeiras linhas.
fn born(path: &Path) -> Res<String> {
    Ok(BufReader::new(File::open(path)?)
        .split(b'\n')
        .map_while(Result::ok)
        .take(200)
        .find_map(|l| {
            let v: Value = serde_json::from_slice(&l).ok()?;
            Some(v["cwd"].as_str()?.to_string())
        })
        .unwrap_or_default())
}

/// Lê um transcript a partir do cursor. Uma rodada é um prompt e a prosa até o prompt seguinte.
/// O cursor só passa de uma rodada fechada; a última fica aberta até o arquivo parar (`idle`).
fn transcript(path: &Path, rel: &str, cur: (u64, u64), idle: bool, ctx: &Ctx) -> Res<Parsed> {
    let born = born(path)?;
    let mut f = File::open(path)?;
    let (mut off, mut line) = if cur.0 > f.metadata()?.len() {
        (0, 0)
    } else {
        cur
    };
    f.seek(SeekFrom::Start(off))?;
    let mut rd = BufReader::with_capacity(1 << 20, f);
    let mut buf = Vec::new();
    let mut rounds = Vec::new();
    let mut open: Option<(Round, u64)> = None; // a rodada aberta e a linha em que começou
    let (mut keep_off, mut keep_line) = (off, line); // até onde tudo está fechado
    let close = |o: Option<(Round, u64)>, last: u64, rounds: &mut Vec<_>| {
        if let Some((mut r, first)) = o {
            r.src = format!("{rel}:{first}-{last}");
            rounds.extend(ctx.finish(r, &born));
        }
    };
    loop {
        buf.clear();
        let n = rd.read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            break; // fim, ou uma linha ainda sendo escrita
        }
        let line_off = off;
        off += n as u64;
        line += 1;
        if n > MAX_LINE {
            continue;
        }
        let Some(p) = prose(&buf) else { continue };
        match (p.kind, &mut open) {
            (Kind::Reply, Some((r, _))) => {
                r.text.push_str("\n\n");
                r.text.push_str(&p.text);
                r.src = line.to_string(); // a última linha com prosa
            }
            (_, _) => {
                let last = open
                    .as_ref()
                    .map_or(line - 1, |(r, _)| r.src.parse().unwrap_or(line - 1));
                close(open.take(), last, &mut rounds);
                (keep_off, keep_line) = (line_off, line - 1);
                open = Some((
                    Round {
                        ws: String::new(),
                        id: p.id,
                        at: p.at,
                        origin: "sessão",
                        session: p.session,
                        project: p.project,
                        src: line.to_string(),
                        text: p.text,
                    },
                    line,
                ));
            }
        }
    }
    match open {
        Some((r, first)) if idle => {
            let last = r.src.parse().unwrap_or(first);
            close(Some((r, first)), last, &mut rounds);
            (keep_off, keep_line) = (off, line);
        }
        Some(_) => {} // volta para o começo da rodada aberta na próxima vez
        None => (keep_off, keep_line) = (off, line),
    }
    Ok(Parsed {
        rel: rel.to_string(),
        offset: keep_off,
        line: keep_line,
        rounds,
    })
}

/// Os prompts do `history.jsonl` que não têm transcript (as sessões antigas, já apagadas).
fn history(path: &Path, cur: (u64, u64), sessions: &HashSet<String>, ctx: &Ctx) -> Res<Parsed> {
    let mut f = File::open(path)?;
    let (mut off, mut line) = if cur.0 > f.metadata()?.len() {
        (0, 0)
    } else {
        cur
    };
    f.seek(SeekFrom::Start(off))?;
    let mut rd = BufReader::new(f);
    let mut buf = Vec::new();
    let mut rounds = Vec::new();
    loop {
        buf.clear();
        let n = rd.read_until(b'\n', &mut buf)?;
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        off += n as u64;
        line += 1;
        let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
            continue;
        };
        let session = v["sessionId"].as_str().unwrap_or_default();
        let Some(at) = v["timestamp"].as_i64() else {
            continue;
        };
        if sessions.contains(session) {
            continue;
        }
        let mut text = v["display"].as_str().unwrap_or_default().to_string();
        if let Some(pasted) = v["pastedContents"].as_object() {
            for c in pasted.values().filter_map(|p| p["content"].as_str()) {
                text.push_str("\n\n");
                text.push_str(c);
            }
        }
        let project = v["project"].as_str().unwrap_or_default();
        let r = Round {
            ws: String::new(),
            id: format!("h{at}-{}", session.get(..8).unwrap_or(session)),
            at,
            origin: "operador",
            session: session.to_string(),
            project: project.to_string(),
            src: format!("history.jsonl:{line}"),
            text,
        };
        rounds.extend(ctx.finish(r, project));
    }
    Ok(Parsed {
        rel: "history.jsonl".into(),
        offset: off,
        line,
        rounds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn line(v: Value) -> String {
        format!("{v}\n")
    }

    fn user(uuid: &str, ts: &str, content: Value) -> String {
        line(
            serde_json::json!({"type":"user","uuid":uuid,"timestamp":ts,"sessionId":"s1",
            "cwd":"/src/loja","isSidechain":false,"message":{"role":"user","content":content}}),
        )
    }

    fn assistant(uuid: &str, ts: &str, blocks: Value) -> String {
        line(
            serde_json::json!({"type":"assistant","uuid":uuid,"timestamp":ts,"sessionId":"s1",
            "cwd":"/src/loja","message":{"role":"assistant","content":blocks}}),
        )
    }

    fn setup(name: &str) -> (PathBuf, Config) {
        let root = std::env::temp_dir().join(format!("leme-ingest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("claude/projects/-src-loja/s1/subagents")).unwrap();
        let cfg = Config {
            backend: crate::config::Backend::Claude,
            claude_dir: root.join("claude"),
            agy_dir: root.join("agy"),
            agy_dir_set: false,
            conf_dir: root.join("config"),
            data_dir: root.join("data"),
            rank: crate::recall::Rank {
                s_days: 14.0,
                floor: 0.0,
            },
            tz_hours: 0,
            repos: vec![],
            extractor: Extractor::new(&toml::Table::new(), &[], Path::new("/h")).unwrap(),
            model: "sonnet".into(),
            effort: "low".into(),
            deep: Default::default(),
            strong: Default::default(),
            tasks: crate::config::TASKS
                .iter()
                .map(|(k, m, e)| (k.to_string(), m.to_string(), e.to_string()))
                .collect(),
            cards: Default::default(),
            links: Vec::new(),
        };
        (root, cfg)
    }

    #[test]
    fn throwaway_folders_stay_out_of_the_memory() {
        let data = "/home/ana/.local/share/leme";
        let temp = std::env::temp_dir().join("prova");
        for gone in [
            temp.to_str().unwrap(),
            "/tmp",
            "/var/tmp/x",
            "/home/ana/.claude/jobs/ab12cd34/tmp",
            "/home/ana/.claude-2/jobs/ab12cd34/tmp/eval/data/run",
            "/home/ana/.local/share/leme-prova/run",
        ] {
            assert!(throwaway(gone, data), "{gone}");
        }
        for kept in [
            "/home/ana/src/loja",
            "/home/ana/src/tmp/loja",
            "/home/ana/src/jobs/tmp",
            "/home/ana/src/jobs/relatorio/tmp",
            "/home/ana/tmpfiles",
            "",
        ] {
            assert!(!throwaway(kept, data), "{kept}");
        }
        // No Windows, a pasta padrão mistura as duas barras.
        #[cfg(windows)]
        assert!(throwaway(
            r"C:\Users\ana\.local/share/leme-prova\run",
            r"C:\Users\ana\.local/share/leme"
        ));
        // Com os dados numa pasta à vista, a vizinha pode ser um repositório.
        assert!(!throwaway("/home/ana/src/leme-app", "/home/ana/src/leme"));
    }

    /// Vale a pasta em que a conversa nasceu, também quando a leitura continua do meio: a de trabalho
    /// que passa por um checkout temporário entra inteira, e a que nasceu num não entra.
    #[test]
    fn the_folder_a_conversation_was_born_in_decides() {
        let (root, cfg) = setup("nasceu");
        let job = "/home/ana/.claude/jobs/ab12cd34/tmp/wt";
        let work = root.join("claude/projects/-src-loja/s1.jsonl");
        let proof = root.join("claude/projects/-src-loja/s2.jsonl");
        let at = |line: String, dir: &str| line.replace("/src/loja", dir);
        let ask = |id: &str, min: u32| {
            let ts = format!("2026-12-20T10:{min:02}:00Z");
            user(id, &ts, "arruma a importação".into())
        };
        let moved = ask("w1", 0) + &at(ask("w2", 1), job) + &at(ask("w3", 2), job);
        std::fs::write(&work, &moved).unwrap();
        let born = at(ask("p1", 0), job) + &ask("p2", 1) + &ask("p3", 2);
        std::fs::write(&proof, &born).unwrap();
        // A última rodada de cada uma fica aberta até o arquivo parar.
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 2);
        std::fs::write(&work, moved + &at(ask("w4", 3), job)).unwrap();
        std::fs::write(&proof, born + &ask("p4", 3)).unwrap();
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 1);
        let conn = db::open(&cfg.db_path()).unwrap();
        let ids: Vec<String> = conn
            .prepare("SELECT id FROM round ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(ids, ["w1", "w2", "w3"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A conversa antiga sai só com os pedidos e as respostas, redigida, e sem a rodada que o
    /// operador marcou «não vale mais»: o pedido e o que foi respondido a ele.
    #[test]
    fn an_old_conversation_comes_without_the_marked_rounds() {
        let (root, cfg) = setup("conversa");
        let key = format!("gh{}_{}", "p", "z".repeat(36));
        let said = |text: &str| serde_json::json!([{"type":"text","text":text}]);
        let body = [
            user(
                "u1",
                "2026-11-01T10:00:00Z",
                Value::String(format!("token {key}: quando fecha?")),
            ),
            assistant("a1", "2026-11-01T10:00:05Z", said("fecha na quinta")),
            user(
                "u2",
                "2026-11-01T10:01:00Z",
                Value::String("e o lote?".into()),
            ),
            assistant("a2", "2026-11-01T10:01:05Z", said("o lote é de 500")),
        ]
        .concat();
        std::fs::write(root.join("claude/projects/-src-loja/s1.jsonl"), body).unwrap();
        let none = HashSet::new();
        let all = conversation(&cfg, Some("s1"), 0, &none).unwrap();
        assert!(
            all.contains("fecha na quinta") && all.contains("lote é de 500"),
            "{all}"
        );
        assert!(!all.contains(&key), "{all}");
        let marked = HashSet::from(["u1".to_string()]);
        let rest = conversation(&cfg, Some("s1"), 0, &marked).unwrap();
        assert!(
            !rest.contains("quinta") && rest.contains("lote é de 500"),
            "{rest}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rounds_from_transcript_and_history() {
        let (root, cfg) = setup("rounds");
        let gh = format!("gh{}_{}", "p", "z".repeat(36));
        let t = root.join("claude/projects/-src-loja/s1.jsonl");
        let body = [
            line(serde_json::json!({"type":"api-request","params":{"x":"\"type\":\"user\""}})),
            user("u1", "2026-11-01T10:00:00Z", Value::String(format!("por que a tabela_pedidos duplica? token {gh}"))),
            assistant("a1", "2026-11-01T10:00:05Z", serde_json::json!([
                {"type":"thinking","thinking":"pensando"},
                {"type":"tool_use","name":"Grep","input":{}}])),
            user("t1", "2026-11-01T10:00:06Z", serde_json::json!([{"type":"tool_result","content":"saída enorme"}])),
            assistant("a2", "2026-11-01T10:00:09Z", serde_json::json!([{"type":"text","text":"Corrigido em https://github.com/acme/loja/pull/9."}])),
            line(serde_json::json!({"type":"user","uuid":"m1","isMeta":true,"timestamp":"2026-11-01T10:00:10Z","message":{"content":"meta"}})),
            line(serde_json::json!({"type":"user","uuid":"sc","isSidechain":true,"timestamp":"2026-11-01T10:00:10Z","message":{"content":"lateral"}})),
            user("b1", "2026-11-01T10:00:11Z", Value::String("<bash-stdout>ls</bash-stdout>".into())),
            user("u2", "2026-11-02T09:00:00Z", Value::String("e o deploy?".into())),
            assistant("a3", "2026-11-02T09:00:03Z", serde_json::json!([{"type":"text","text":"Sobe amanhã."}])),
        ]
        .concat();
        std::fs::write(&t, &body).unwrap();
        std::fs::write(
            root.join("claude/projects/-src-loja/s1/subagents/a.jsonl"),
            user(
                "x1",
                "2026-11-01T10:00:00Z",
                Value::String("não entra".into()),
            ),
        )
        .unwrap();
        let hist = [
            line(serde_json::json!({"display":"prompt antigo sobre a fila","timestamp":1_780_000_000_000_i64,"project":"/src/loja","sessionId":"velha-sessao","pastedContents":{"1":{"id":1,"type":"text","content":"log colado"}}})),
            line(serde_json::json!({"display":"já está no transcript","timestamp":1_790_000_000_000_i64,"project":"/src/loja","sessionId":"s1","pastedContents":{}})),
            line(serde_json::json!({"display":"sessão do próprio leme","timestamp":1_790_000_000_001_i64,"project":root.join("data/run").to_string_lossy(),"sessionId":"leme","pastedContents":{}})),
        ]
        .concat();
        std::fs::write(root.join("claude/history.jsonl"), hist).unwrap();

        let st = ingest(&cfg).unwrap();
        assert!(st.failed.is_empty(), "{:?}", st.failed);
        let conn = db::open(&cfg.db_path()).unwrap();
        let rows: Vec<(String, String, String, String)> = conn
            .prepare("SELECT id, origin, src, text FROM round ORDER BY at")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let ids: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        // O arquivo está quieto há menos de 30 min: a última rodada (u2) ainda não fecha.
        assert_eq!(ids, ["h1780000000000-velha-se", "u1"]);
        let (_, origin, src, text) = &rows[1];
        assert_eq!(
            (origin.as_str(), src.as_str()),
            ("sessão", "projects/-src-loja/s1.jsonl:2-5")
        );
        assert!(text.contains("duplica") && text.contains("pull/9") && text.contains("[redigido]"));
        assert!(
            !text.contains(&gh) && !text.contains("saída enorme") && !text.contains("pensando")
        );
        assert!(rows[0].3.contains("log colado"));
        let ents: Vec<String> = conn
            .prepare("SELECT entity FROM round_entity")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(ents.contains(&"pr:acme/loja#9".to_string()), "{ents:?}");
        let log = std::fs::read_to_string(cfg.data_dir.join("log/2026-11.jsonl")).unwrap();
        assert!(!log.contains(&gh) && log.contains("\"id\":\"u1\""));

        // Uma segunda passada não duplica nada e não lê o que já leu.
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 0);
        // A sessão continua: a rodada aberta é relida inteira e a nova fica aberta.
        let more = user(
            "u3",
            "2026-11-03T09:00:00Z",
            Value::String("e agora?".into()),
        );
        std::fs::write(&t, format!("{body}{more}")).unwrap();
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 1);
        let u2: String = conn
            .query_row("SELECT text FROM round WHERE id='u2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(u2, "e o deploy?\n\nSobe amanhã.");

        // O banco se refaz só a partir do log, igual.
        let before: i64 = conn
            .query_row("SELECT count(*) FROM round_entity", [], |r| r.get(0))
            .unwrap();
        drop(conn);
        assert_eq!(
            db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor).unwrap(),
            (3, 0, 0)
        );
        let conn = db::open(&cfg.db_path()).unwrap();
        let after: i64 = conn
            .query_row("SELECT count(*) FROM round_entity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(before, after);
        assert_eq!(db::cursor(&conn, "history.jsonl").unwrap().1, 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ingests_agy_transcripts_incrementally_and_skips_internal_sessions() {
        let (root, mut cfg) = setup("agy-rounds");
        cfg.backend = crate::config::Backend::Agy;
        let gh = format!("gh{}_{}", "p", "a".repeat(36));

        // Sessão normal em `/src/loja` com `<USER_REQUEST>`, `PLANNER_RESPONSE`, `GENERIC` e segredo.
        let conv_dir = root.join("agy/brain/conv-1111/.system_generated/logs");
        std::fs::create_dir_all(&conv_dir).unwrap();
        let t = conv_dir.join("transcript.jsonl");
        let body = [
            line(serde_json::json!({
                "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
                "created_at": "2026-12-20T10:00:00Z",
                "content": format!("<USER_REQUEST>\nPor que a tabela_pedidos falha? token {gh}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nWorking Directory: /src/loja\n</ADDITIONAL_METADATA>")
            })),
            line(serde_json::json!({
                "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
                "created_at": "2026-12-20T10:00:02Z", "model": "gemini-4-carbon-medium",
                "tool_calls": [{"name": "read_file"}]
            })),
            line(serde_json::json!({
                "step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE",
                "created_at": "2026-12-20T10:00:03Z", "content": "saída bruta de ferramenta"
            })),
            line(serde_json::json!({
                "step_index": 3, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
                "created_at": "2026-12-20T10:00:05Z", "model": "gemini-4-carbon-medium",
                "content": "Corrigido em https://github.com/acme/loja/pull/42."
            })),
            line(serde_json::json!({
                "step_index": 4, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
                "created_at": "2026-12-20T10:05:00Z",
                "content": "<USER_REQUEST>\nE o frete?\n</USER_REQUEST>"
            })),
            line(serde_json::json!({
                "step_index": 5, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
                "created_at": "2026-12-20T10:05:04Z", "model": "gemini-4-carbon-medium",
                "content": "Ficou para amanhã."
            })),
        ]
        .concat();
        std::fs::write(&t, &body).unwrap();

        // Sessão nascida em `cfg.data_dir` (o próprio cérebro do leme) deve ser ignorada.
        let own_dir = root.join("agy/brain/conv-leme/.system_generated/logs");
        std::fs::create_dir_all(&own_dir).unwrap();
        let own_body = [
            line(serde_json::json!({
                "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
                "created_at": "2026-12-20T10:00:00Z",
                "cwd": cfg.data_dir.join("run").to_string_lossy(),
                "content": "<USER_REQUEST>\nSessão interna do leme\n</USER_REQUEST>"
            })),
            line(serde_json::json!({
                "step_index": 1, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
                "created_at": "2026-12-20T10:01:00Z",
                "content": "<USER_REQUEST>\nOutro turno interno\n</USER_REQUEST>"
            })),
        ]
        .concat();
        std::fs::write(own_dir.join("transcript.jsonl"), own_body).unwrap();

        let st = ingest(&cfg).unwrap();
        assert!(st.failed.is_empty(), "{:?}", st.failed);
        // Primeira rodada fechou (segunda está aberta, < 30 min); sessão interna foi pulada.
        assert_eq!(st.new_rounds, 1);

        let conn = db::open(&cfg.db_path()).unwrap();
        let (id, text, src): (String, String, String) = conn
            .query_row("SELECT id, text, src FROM round", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(id, "agy-conv-1111-0");
        assert_eq!(src, "agy/conv-1111/transcript.jsonl:1-4");
        assert!(text.contains("tabela_pedidos") && text.contains("pull/42"));
        assert!(text.contains("[redigido]") && !text.contains(&gh));
        assert!(!text.contains("saída bruta de ferramenta"));

        let ents: Vec<String> = conn
            .prepare("SELECT entity FROM round_entity")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(ents.contains(&"pr:acme/loja#42".to_string()), "{ents:?}");

        // Sem mudança, não duplica nada.
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 0);

        // Novo turno fecha a rodada anterior (step 4).
        let more = line(serde_json::json!({
            "step_index": 6, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "created_at": "2026-12-20T10:10:00Z",
            "content": "<USER_REQUEST>\nMais uma pergunta\n</USER_REQUEST>"
        }));
        std::fs::write(&t, format!("{body}{more}")).unwrap();
        assert_eq!(ingest(&cfg).unwrap().new_rounds, 1);
        let r2: String = conn
            .query_row(
                "SELECT text FROM round WHERE id = 'agy-conv-1111-4'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(r2, "E o frete?\n\nFicou para amanhã.");

        let _ = std::fs::remove_dir_all(&root);
    }
}
