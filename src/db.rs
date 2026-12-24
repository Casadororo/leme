//! O livro-razão: `leme.db` (índice) reconstruível a partir do log JSONL (a verdade).

use crate::entities::Extractor;
use crate::{Res, time};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Quanto uma conexão espera o banco ocupado por outra antes de desistir. Nenhuma transação do leme
/// segura a escrita perto disso: o ingest grava em lotes, e o que é lento (rede, modelo, varrer o
/// banco) fica fora delas.
const WAIT: Duration = Duration::from_secs(10);
/// De quanto em quanto quem espera tenta de novo. A espera padrão do SQLite dorme até 100 ms entre
/// as tentativas e perde a vez para quem grava em sequência (o ingest em lotes); 5 ms não perde.
const POLL: Duration = Duration::from_millis(5);
/// A mensagem do SQLite para o banco ocupado além da espera; nunca vai crua para a tela.
const LOCKED: &str = "database is locked";

/// O schema de `docs/desenho.md`. Além dele: `round` guarda origem, sessão, pasta e a citação
/// (`src`) e tem um índice FTS5 externo; `round_entity` liga rodada e entidade; `cursor` guarda
/// até onde o ingest leu cada arquivo e, em `gh:dono/nome`, quando o vigia leu cada repositório;
/// `pr` guarda o que o vigia sabia de cada PR aberto na passada anterior (o CI, o conflito, o review
/// pedido ao operador e o último review recebido), para avisar só o que mudou; `waiting` guarda os
/// PRs parados por causa do operador na última passada (`watch::waiting`), que a tela mostra.
/// `pull` guarda o painel dos PRs da última passada (`watch::pulls`).
/// `request` guarda cada mensagem do operador ao chegar e o destino dela, e `born`, o que nasceu de cada uma
/// (`requests.rs`).
/// `invalid` guarda o «não vale mais» do operador: o fato (pelo id) e o trecho (a rodada, pelo id
/// dela), com a hora; nada se apaga, e o registro `invalid` do log o refaz no `rebuild`.
/// `synchronous = NORMAL`: no WAL, o commit não espera o disco com a escrita presa, e o banco não
/// se corrompe; numa queda de energia, as últimas gravações voltam do log, que é a verdade e vai ao
/// disco antes.
const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS round(
  n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, ws TEXT, at INTEGER NOT NULL,
  origin TEXT NOT NULL, session TEXT, project TEXT, src TEXT NOT NULL, text TEXT NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS round_fts USING fts5(
  text, content='round', content_rowid='n', tokenize="unicode61 remove_diacritics 2 tokenchars '_'");
CREATE TABLE IF NOT EXISTS entity(
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL,
  uses INTEGER NOT NULL DEFAULT 0, stability REAL NOT NULL);
CREATE TABLE IF NOT EXISTS round_entity(
  entity TEXT NOT NULL, round INTEGER NOT NULL, PRIMARY KEY(entity, round)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ws(
  id TEXT PRIMARY KEY, name TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'ativa' CHECK(state IN ('ativa','ociosa','arquivada')),
  last_active INTEGER, card_md TEXT);
CREATE TABLE IF NOT EXISTS ws_entity(
  ws TEXT NOT NULL, entity TEXT NOT NULL, weight REAL NOT NULL, PRIMARY KEY(ws, entity)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS fact(
  id INTEGER PRIMARY KEY, ws TEXT,
  kind TEXT NOT NULL CHECK(kind IN ('estado','causa','correção','decisão','preferência','pendência')),
  text TEXT NOT NULL, valid_from INTEGER, valid_to INTEGER, invalidated_by INTEGER REFERENCES fact(id),
  recorded_at INTEGER NOT NULL,
  origin TEXT NOT NULL CHECK(origin IN ('operador','gh','git','cards','sessão','pesquisa','inferido')),
  source_ref TEXT, source_hash TEXT, verified_at INTEGER, verify_status TEXT,
  strength_S REAL NOT NULL DEFAULT 14);
CREATE TABLE IF NOT EXISTS fact_entity(
  fact INTEGER NOT NULL, entity TEXT NOT NULL, PRIMARY KEY(entity, fact)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS event(
  id INTEGER PRIMARY KEY, ws TEXT, at INTEGER NOT NULL, kind TEXT NOT NULL, ref TEXT, payload TEXT);
CREATE TABLE IF NOT EXISTS proposal(
  id INTEGER PRIMARY KEY, ws TEXT, kind TEXT NOT NULL, args TEXT NOT NULL, args_hash TEXT NOT NULL,
  rationale TEXT, evidence TEXT, preconditions TEXT,
  status TEXT NOT NULL DEFAULT 'pendente'
    CHECK(status IN ('pendente','aprovada','recusada','expirada','feita','falhou')),
  decided_at INTEGER, result TEXT);
CREATE TABLE IF NOT EXISTS request(
  n INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, ws TEXT NOT NULL, text TEXT NOT NULL,
  images TEXT NOT NULL, deep INTEGER NOT NULL, at INTEGER NOT NULL, core INTEGER NOT NULL,
  read_at INTEGER, fate TEXT, note TEXT, asked INTEGER NOT NULL DEFAULT 0,
  tries INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS born(
  n INTEGER PRIMARY KEY AUTOINCREMENT, request TEXT NOT NULL, ref TEXT NOT NULL, kind TEXT NOT NULL,
  note TEXT NOT NULL, UNIQUE(request, ref));
CREATE TABLE IF NOT EXISTS cursor(file TEXT PRIMARY KEY, offset INTEGER NOT NULL, line INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS pr(
  url TEXT PRIMARY KEY, ci TEXT, conflict INTEGER, asked INTEGER NOT NULL,
  review INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS waiting(
  url TEXT PRIMARY KEY, name TEXT NOT NULL, title TEXT NOT NULL, kind INTEGER NOT NULL,
  at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS pull(
  url TEXT PRIMARY KEY, name TEXT NOT NULL, title TEXT NOT NULL, state TEXT NOT NULL,
  what TEXT NOT NULL, task TEXT, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS invalid(
  kind TEXT NOT NULL CHECK(kind IN ('fato','trecho')), id TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(kind, id)) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS ws_fts USING fts5(id UNINDEXED, card,
  tokenize="unicode61 remove_diacritics 2 tokenchars '_'");
"#;

/// Uma rodada: um prompt e a prosa que o seguiu, já redigidos.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    pub id: String,
    pub at: i64,
    /// A frente, nas rodadas da REPL; vazio nas que vêm do Claude Code.
    pub ws: String,
    /// `operador` (só o prompt, do histórico), `sessão` (prompt e resposta, do transcript) ou
    /// `leme` (mensagem e resposta, da REPL).
    pub origin: &'static str,
    pub session: String,
    pub project: String,
    /// A citação: `arquivo:linha` ou `arquivo:linha-linha`, relativo à pasta da conta.
    pub src: String,
    pub text: String,
}

impl Round {
    pub fn to_log(&self) -> String {
        let mut v = json!({
            "t": "round", "id": self.id, "at": self.at, "origin": self.origin,
            "session": self.session, "project": self.project, "src": self.src, "text": self.text,
        });
        if !self.ws.is_empty() {
            v["ws"] = self.ws.clone().into();
        }
        v.to_string()
    }

    fn from_log(v: &Value) -> Option<Round> {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Some(Round {
            id: s("id"),
            at: v["at"].as_i64()?,
            ws: s("ws"),
            origin: match v["origin"].as_str() {
                Some("operador") => "operador",
                Some("leme") => "leme",
                _ => "sessão",
            },
            session: s("session"),
            project: s("project"),
            src: s("src"),
            text: s("text"),
        })
    }
}

/// Um fato com validade e citação. A origem (`gh`, `operador`…) é marcada pelo núcleo, nunca por
/// um modelo. Nada se apaga: um fato se invalida por `valid_to` e `invalidated_by`.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    /// Vai no log, para o `rebuild` refazer os mesmos ids.
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub valid_from: i64,
    pub recorded_at: i64,
    pub origin: String,
    pub source_ref: Option<String>,
    pub source_hash: Option<String>,
}

impl Fact {
    /// A linha do log, com as chaves do fato (`fact_entity`).
    pub fn to_log(&self, entities: &[String]) -> String {
        json!({
            "t": "fact", "id": self.id, "kind": self.kind, "text": self.text,
            "valid_from": self.valid_from, "recorded_at": self.recorded_at, "origin": self.origin,
            "source_ref": self.source_ref, "source_hash": self.source_hash, "entities": entities,
        })
        .to_string()
    }

    fn from_log(v: &Value) -> Option<(Fact, Vec<String>)> {
        let s = |k: &str| v[k].as_str().map(str::to_string);
        let fact = Fact {
            id: v["id"].as_i64()?,
            kind: s("kind")?,
            text: s("text")?,
            valid_from: v["valid_from"].as_i64()?,
            recorded_at: v["recorded_at"].as_i64()?,
            origin: s("origin")?,
            source_ref: s("source_ref"),
            source_hash: s("source_hash"),
        };
        let ents = v["entities"].as_array()?;
        Some((
            fact,
            ents.iter()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect(),
        ))
    }
}

/// Um acontecimento visto por um vigia (`merge`…), com o retrato em `payload`.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: i64,
    /// A frente, quando o evento nasce numa (um agente que o leme subiu).
    pub ws: Option<String>,
    pub at: i64,
    pub kind: String,
    pub ref_: String,
    pub payload: Value,
}

impl Event {
    pub fn to_log(&self) -> String {
        let mut v = json!({
            "t": "event", "id": self.id, "at": self.at, "kind": self.kind, "ref": self.ref_,
            "payload": self.payload,
        });
        if let Some(ws) = &self.ws {
            v["ws"] = ws.as_str().into();
        }
        v.to_string()
    }

    fn from_log(v: &Value) -> Option<Event> {
        Some(Event {
            id: v["id"].as_i64()?,
            ws: v["ws"].as_str().map(String::from),
            at: v["at"].as_i64()?,
            kind: v["kind"].as_str()?.into(),
            ref_: v["ref"].as_str()?.into(),
            payload: v["payload"].clone(),
        })
    }
}

/// Toda conexão ao banco nasce aqui (ou em `open_ro`), com a espera do leme e o modo WAL.
pub fn open(path: &Path) -> Res<Connection> {
    let c = waiting(Connection::open(path)?)?;
    // Enquanto o arquivo não está em WAL (o banco novo, o que o `rebuild` deixa), o `journal_mode`
    // pede a escrita de dentro de uma leitura, e o SQLite devolve ocupado sem chamar a espera: outro
    // processo abrindo junto derrubava esta abertura. O schema se repete sem efeito.
    //
    // Toda tabela nasce aqui: criada depois, na primeira vez que alguém precisa, ela muda o schema
    // debaixo da busca de outra conexão, que falha com «vtable constructor failed: round_fts».
    let schema = || -> Res<()> {
        c.execute_batch(SCHEMA)?;
        crate::brain::ensure_table(&c)?;
        crate::sessions::ensure(&c)
    };
    let start = Instant::now();
    loop {
        match schema() {
            Err(e) if busy(&e) && start.elapsed() < WAIT => std::thread::sleep(POLL),
            done => {
                done?;
                return Ok(c);
            }
        }
    }
}

pub fn open_ro(path: &Path) -> Res<Connection> {
    if !path.exists() {
        return Err(format!("{} não existe: rode `leme ingest`", path.display()).into());
    }
    waiting(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

/// O banco ocupado por outra conexão: tenta de novo a cada `POLL`, até `WAIT`.
fn waiting(mut c: Connection) -> Res<Connection> {
    let tries = (WAIT.as_millis() / POLL.as_millis()) as i32;
    c.busy_handler(Some(move |n: i32| {
        std::thread::sleep(POLL);
        n < tries
    }))?;
    Ok(c)
}

/// O erro é o banco ocupado além da espera: quem pode, tenta de novo.
pub fn busy(e: &dyn std::fmt::Display) -> bool {
    e.to_string().contains(LOCKED)
}

/// Um texto para a tela: o banco ocupado vira uma frase, nunca o erro cru do SQLite.
pub fn say(text: &str) -> String {
    text.replace(
        LOCKED,
        "o banco do leme ficou ocupado por outra gravação além da espera; nada se perdeu",
    )
}

/// Grava a rodada e as entidades dela; devolve `false` se o id já estava.
pub fn insert(c: &Connection, r: &Round, entities: &[String], x: &Extractor) -> Res<bool> {
    let added = c
        .prepare_cached(
            "INSERT OR IGNORE INTO round(id, at, origin, session, project, src, text, ws)
             VALUES(?1,?2,?3,?4,?5,?6,?7,nullif(?8,''))",
        )?
        .execute(params![
            r.id, r.at, r.origin, r.session, r.project, r.src, r.text, r.ws
        ])?;
    if added == 0 {
        return Ok(false);
    }
    let n = c.last_insert_rowid();
    c.prepare_cached("INSERT INTO round_fts(rowid, text) VALUES(?1, ?2)")?
        .execute(params![n, r.text])?;
    for e in entities {
        mention(c, e, r.at, x)?;
        c.prepare_cached("INSERT OR IGNORE INTO round_entity(entity, round) VALUES(?1, ?2)")?
            .execute(params![e, n])?;
    }
    Ok(true)
}

/// Conta uma menção da entidade em `at`; na primeira, cria a entidade.
fn mention(c: &Connection, e: &str, at: i64, x: &Extractor) -> Res<()> {
    let kind = e.split_once(':').map_or(e, |k| k.0);
    c.prepare_cached(
        "INSERT INTO entity(id, kind, first_seen, last_seen, uses, stability) VALUES(?1,?2,?3,?3,1,?4)
         ON CONFLICT(id) DO UPDATE SET first_seen = min(first_seen, excluded.first_seen),
           last_seen = max(last_seen, excluded.last_seen), uses = uses + 1",
    )?
    .execute(params![e, kind, at, x.stability(kind)])?;
    Ok(())
}

/// Uma transação que pega a escrita já no começo. O `next_id` lido nela não se repete: com dois
/// processos gravando ao mesmo tempo (o MCP de duas frentes, o demo), a leitura do maior id e a
/// gravação ficam juntas, e o segundo espera o primeiro.
pub fn write(c: &Connection) -> Res<rusqlite::Transaction<'_>> {
    Ok(rusqlite::Transaction::new_unchecked(
        c,
        rusqlite::TransactionBehavior::Immediate,
    )?)
}

/// O próximo id de `fact`, `event` ou `proposal`; dentro de `write`.
pub fn next_id(c: &Connection, table: &str) -> Res<i64> {
    let sql = format!("SELECT coalesce(max(id), 0) + 1 FROM {table}");
    Ok(c.query_row(&sql, [], |r| r.get(0))?)
}

/// Grava o fato e as chaves dele (cada uma conta como menção da entidade); devolve `false` se o id
/// já estava.
pub fn insert_fact(c: &Connection, f: &Fact, entities: &[String], x: &Extractor) -> Res<bool> {
    let added = c
        .prepare_cached(
            "INSERT OR IGNORE INTO fact(id, kind, text, valid_from, recorded_at, origin, source_ref, source_hash)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        )?
        .execute(params![
            f.id,
            f.kind,
            f.text,
            f.valid_from,
            f.recorded_at,
            f.origin,
            f.source_ref,
            f.source_hash
        ])?;
    if added == 0 {
        return Ok(false);
    }
    for e in entities {
        mention(c, e, f.valid_from, x)?;
        c.prepare_cached("INSERT OR IGNORE INTO fact_entity(fact, entity) VALUES(?1, ?2)")?
            .execute(params![f.id, e])?;
    }
    Ok(true)
}

/// Grava o evento; devolve `false` se o id já estava.
pub fn insert_event(c: &Connection, e: &Event) -> Res<bool> {
    let added = c
        .prepare_cached(
            "INSERT OR IGNORE INTO event(id, ws, at, kind, ref, payload) VALUES(?1,?2,?3,?4,?5,?6)",
        )?
        .execute(params![
            e.id,
            e.ws,
            e.at,
            e.kind,
            e.ref_,
            e.payload.to_string()
        ])?;
    Ok(added > 0)
}

/// Os nomes que se dizem numa conversa: os repositórios, os quadros e os módulos, os mais usados primeiro, e as
/// frentes em uso.
pub fn names(c: &Connection) -> Res<Vec<String>> {
    let mut q = c.prepare(
        "SELECT * FROM (SELECT substr(id, instr(id, ':') + 1) FROM entity
         WHERE kind IN ('repo', 'board', 'modulo') ORDER BY uses DESC LIMIT 100)
         UNION ALL SELECT name FROM ws WHERE state <> 'arquivada'",
    )?;
    let names = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(names)
}

/// Os fatos válidos (não invalidados, sem `valid_to` vencido) ligados a uma entidade, os mais
/// recentes primeiro.
pub fn facts(c: &Connection, entity: &str, limit: usize) -> Res<Vec<Fact>> {
    let mut st = c.prepare_cached(
        "SELECT f.id, f.kind, f.text, f.valid_from, f.recorded_at, f.origin, f.source_ref, f.source_hash
         FROM fact_entity fe JOIN fact f ON f.id = fe.fact
         WHERE fe.entity = ?1 AND f.invalidated_by IS NULL AND (f.valid_to IS NULL OR f.valid_to > ?2)
         ORDER BY f.valid_from DESC, f.id DESC LIMIT ?3",
    )?;
    let v = st
        .query_map(params![entity, time::now_ms(), limit as i64], |r| {
            Ok(Fact {
                id: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
                valid_from: r.get(3)?,
                recorded_at: r.get(4)?,
                origin: r.get(5)?,
                source_ref: r.get(6)?,
                source_hash: r.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(v)
}

/// O «não vale mais» do operador, ou a volta dele (`back`). O fato sai do que vale com `valid_to` na
/// hora, e a volta só desfaz o `valid_to` que a marca pôs; o trecho sai do `recall` pela marca. A
/// linha vai ao log, que a refaz no `rebuild`. Devolve se mudou alguma coisa.
pub fn invalidate(c: &Connection, kind: &str, id: &str, at: i64, back: bool) -> Res<bool> {
    if !matches!(kind, "fato" | "trecho") {
        return Err(format!("não sei invalidar «{kind}»").into());
    }
    let since: Option<i64> = c
        .prepare_cached("SELECT at FROM invalid WHERE kind = ?1 AND id = ?2")?
        .query_row(params![kind, id], |r| r.get(0))
        .optional()?;
    match (back, since) {
        (false, None) => {
            c.prepare_cached("INSERT INTO invalid(kind, id, at) VALUES(?1, ?2, ?3)")?
                .execute(params![kind, id, at])?;
            if kind == "fato" {
                c.prepare_cached(
                    "UPDATE fact SET valid_to = ?2 WHERE id = ?1 AND valid_to IS NULL",
                )?
                .execute(params![id, at])?;
            }
            Ok(true)
        }
        (true, Some(since)) => {
            c.prepare_cached("DELETE FROM invalid WHERE kind = ?1 AND id = ?2")?
                .execute(params![kind, id])?;
            if kind == "fato" {
                c.prepare_cached(
                    "UPDATE fact SET valid_to = NULL WHERE id = ?1 AND valid_to = ?2",
                )?
                .execute(params![id, since])?;
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// A linha do log de um «não vale mais» (ou da volta dele).
pub fn invalid_log(kind: &str, id: &str, at: i64, back: bool) -> String {
    json!({"t": "invalid", "kind": kind, "id": id, "at": at, "back": back}).to_string()
}

pub fn cursor(c: &Connection, file: &str) -> Res<(u64, u64)> {
    let mut st = c.prepare_cached("SELECT offset, line FROM cursor WHERE file = ?1")?;
    let mut rows = st.query([file])?;
    Ok(match rows.next()? {
        Some(r) => (r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64),
        None => (0, 0),
    })
}

pub fn set_cursor(c: &Connection, file: &str, offset: u64, line: u64) -> Res<()> {
    c.prepare_cached("INSERT OR REPLACE INTO cursor(file, offset, line) VALUES(?1, ?2, ?3)")?
        .execute(params![file, offset as i64, line as i64])?;
    Ok(())
}

/// O log só de acréscimo: um arquivo por mês do registro, `log/AAAA-MM.jsonl`, permissão 0600.
pub struct Log {
    dir: PathBuf,
    files: HashMap<String, BufWriter<File>>,
}

impl Log {
    pub fn new(dir: PathBuf) -> Log {
        Log {
            dir,
            files: HashMap::new(),
        }
    }

    /// Acrescenta a linha ao arquivo do mês de `at` (ms, em UTC).
    pub fn append(&mut self, at: i64, line: &str) -> Res<()> {
        let month = time::date(at, 0)[..7].to_string();
        if !self.files.contains_key(&month) {
            let f = crate::platform::open_private(
                std::fs::OpenOptions::new().create(true).append(true),
                &self.dir.join(format!("{month}.jsonl")),
            )?;
            self.files.insert(month.clone(), BufWriter::new(f));
        }
        let w = self.files.get_mut(&month).expect("aberto acima");
        writeln!(w, "{line}")?;
        Ok(())
    }

    pub fn sync(self) -> Res<()> {
        for (_, w) in self.files {
            w.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        }
        Ok(())
    }
}

/// Lê todos os registros do log, em ordem de arquivo.
pub fn read_log(log_dir: &Path, mut f: impl FnMut(Value) -> Res<()>) -> Res<()> {
    let mut files: Vec<_> = match std::fs::read_dir(log_dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    files.retain(|p| p.extension().is_some_and(|e| e == "jsonl"));
    files.sort();
    for p in files {
        for line in std::io::BufReader::new(File::open(&p)?).lines() {
            if let Ok(v) = serde_json::from_str(&line?) {
                f(v)?;
            }
        }
    }
    Ok(())
}

/// A rodada deixa de ser de uma frente (o `/mover` a tirou da errada); continua na memória. Pelo id,
/// nunca pelo texto.
pub fn unassign_round(c: &Connection, id: &str) -> Res<()> {
    c.execute("UPDATE round SET ws = NULL WHERE id = ?1", [id])?;
    Ok(())
}

/// O registro do log que o `rebuild` aplica por último para refazer `unassign_round`.
pub fn regroup_log(id: &str, at: i64) -> String {
    json!({"t": "regroup", "round": id, "at": at}).to_string()
}

/// Monta um banco novo só a partir do log e troca o antigo por ele: as rodadas, com as entidades
/// reextraídas, e os fatos e eventos, com os mesmos ids. Devolve quantas rodadas, fatos e eventos
/// entraram. Os cursores, o estado dos PRs e as propostas (os cartões que esperam a decisão, e os números
/// delas, que não recomeçam) do banco antigo são mantidos, se ele abrir; senão, o próximo ingest relê
/// tudo e descarta o que já está no log, e o vigia volta 14 dias e pula o que já é fato.
pub fn rebuild(db_path: &Path, log_dir: &Path, x: &Extractor) -> Res<(usize, usize, usize)> {
    let tmp = db_path.with_extension("db.novo");
    let _ = std::fs::remove_file(&tmp);
    let mut c = open(&tmp)?;
    let (mut rounds, mut facts, mut events) = (0, 0, 0);
    // O «não vale mais» vai depois de tudo: o fato que ele marca pode estar num arquivo de mês
    // posterior ao da marca (o log é por mês do registro).
    let mut marks: Vec<Value> = Vec::new();
    let mut regroups: Vec<Value> = Vec::new();
    let tx = c.transaction()?;
    read_log(log_dir, |v| {
        match v["t"].as_str() {
            Some("round") => {
                if let Some(r) = Round::from_log(&v) {
                    rounds += usize::from(insert(&tx, &r, &x.extract(&r.text), x)?);
                }
            }
            Some("fact") => {
                if let Some((f, ents)) = Fact::from_log(&v) {
                    facts += usize::from(insert_fact(&tx, &f, &ents, x)?);
                    // A frente do fato que o operador mandou guardar (`guardar_na_memoria`).
                    if let Some(ws) = v["ws"].as_str() {
                        tx.execute("UPDATE fact SET ws = ?2 WHERE id = ?1", params![f.id, ws])?;
                    }
                }
            }
            Some("event") => {
                if let Some(e) = Event::from_log(&v) {
                    events += usize::from(insert_event(&tx, &e)?);
                }
            }
            Some("invalid") => marks.push(v),
            Some("regroup") => regroups.push(v),
            _ => {}
        }
        Ok(())
    })?;
    // O `regroup` (o `/mover` tirou a rodada da frente errada) vai por último, depois de tudo.
    for v in &regroups {
        if let Some(id) = v["round"].as_str() {
            unassign_round(&tx, id)?;
        }
    }
    marks.sort_by_key(|v| v["at"].as_i64().unwrap_or(0));
    for v in marks {
        if let (Some(kind), Some(id), Some(at)) =
            (v["kind"].as_str(), v["id"].as_str(), v["at"].as_i64())
        {
            invalidate(&tx, kind, id, at, v["back"] == true)?;
        }
    }
    tx.commit()?;
    if db_path.exists()
        && c.execute("ATTACH DATABASE ?1 AS old", [db_path.display().to_string()])
            .is_ok()
    {
        let _ = c.execute("INSERT OR IGNORE INTO cursor SELECT * FROM old.cursor", []);
        let _ = c.execute("INSERT OR IGNORE INTO pr SELECT * FROM old.pr", []);
        let _ = c.execute(
            "INSERT OR IGNORE INTO proposal SELECT * FROM old.proposal",
            [],
        );
        let _ = c.execute(
            "INSERT OR IGNORE INTO request SELECT * FROM old.request",
            [],
        );
        let _ = c.execute("INSERT OR IGNORE INTO born SELECT * FROM old.born", []);
        c.execute("DETACH DATABASE old", [])?;
    }
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")?;
    drop(c);
    for ext in ["db-wal", "db-shm"] {
        let _ = std::fs::remove_file(db_path.with_extension(ext));
    }
    crate::platform::patient(|| std::fs::rename(&tmp, db_path))?;
    Ok((rounds, facts, events))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    /// Uma tabela criada depois da abertura derruba a busca que outra conexão está fazendo
    /// («vtable constructor failed: round_fts»).
    #[test]
    fn nothing_changes_the_schema_after_the_database_opens() {
        let cfg = config("db-schema");
        cfg.ensure_data_dir().unwrap();
        let c = open(&cfg.db_path()).unwrap();
        let version = || -> i64 {
            c.query_row("PRAGMA schema_version", [], |r| r.get(0))
                .unwrap()
        };
        let before = version();
        crate::fronts::sync(&c, &cfg).unwrap();
        crate::sessions::open_ones(&c).unwrap();
        c.execute_batch("SELECT 1 FROM brain").unwrap();
        assert_eq!(version(), before);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O banco novo (e o que o `rebuild` deixa) ainda não está em WAL: a abertura que encontra outra
    /// conexão com a escrita espera por ela, em vez de devolver «database is locked».
    #[test]
    fn open_waits_for_the_writer_of_a_database_not_yet_in_wal() {
        let cfg = config("db-sem-wal");
        cfg.ensure_data_dir().unwrap();
        let path = cfg.db_path();
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let opening = std::thread::spawn(move || open(&path).map(drop).map_err(|e| e.to_string()));
        // Se a abertura atrasar mais que isto, o teste passa sem provar; falhar à toa ele não falha.
        std::thread::sleep(Duration::from_millis(200));
        other.execute_batch("COMMIT").unwrap();
        assert_eq!(opening.join().unwrap(), Ok(()));
    }

    /// Quatro processos gravando eventos ao mesmo tempo: nenhum id se repete, nenhum evento some.
    #[test]
    fn concurrent_writers_never_share_an_id() {
        let cfg = config("db-concorrente");
        cfg.ensure_data_dir().unwrap();
        let path = cfg.db_path();
        open(&path).unwrap();
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let c = open(&path).unwrap();
                    for i in 0..25 {
                        let tx = write(&c).unwrap();
                        let e = Event {
                            id: next_id(&tx, "event").unwrap(),
                            ws: None,
                            at: 0,
                            kind: "teste".into(),
                            ref_: format!("{w}-{i}"),
                            payload: Value::Null,
                        };
                        assert!(insert_event(&tx, &e).unwrap(), "id repetido: {}", e.id);
                        tx.commit().unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let c = open(&path).unwrap();
        let n: i64 = c
            .query_row("SELECT count(*) FROM event WHERE kind = 'teste'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 100);
    }
}
