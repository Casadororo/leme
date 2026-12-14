//! O livro-razão: `leme.db` (índice) reconstruível a partir do log JSONL (a verdade).

use crate::Res;
use crate::entities::Extractor;
use rusqlite::{Connection, OpenFlags, params};
use std::io::BufRead;
use std::path::Path;

/// O schema de `docs/desenho.md`. Além dele: `round` guarda origem, sessão, pasta e a citação
/// (`src`) e tem um índice FTS5 externo; `round_entity` liga rodada e entidade; `cursor` guarda
/// até onde o ingest leu cada arquivo.
const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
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
CREATE TABLE IF NOT EXISTS cursor(file TEXT PRIMARY KEY, offset INTEGER NOT NULL, line INTEGER NOT NULL);
"#;

/// Uma rodada: um prompt e a prosa que o seguiu, já redigidos.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    pub id: String,
    pub at: i64,
    /// `operador` (só o prompt, do histórico) ou `sessão` (prompt e resposta, do transcript).
    pub origin: &'static str,
    pub session: String,
    pub project: String,
    /// A citação: `arquivo:linha` ou `arquivo:linha-linha`, relativo à pasta da conta.
    pub src: String,
    pub text: String,
}

impl Round {
    pub fn to_log(&self) -> String {
        serde_json::json!({
            "t": "round", "id": self.id, "at": self.at, "origin": self.origin,
            "session": self.session, "project": self.project, "src": self.src, "text": self.text,
        })
        .to_string()
    }

    fn from_log(line: &str) -> Option<Round> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if v["t"] != "round" {
            return None;
        }
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Some(Round {
            id: s("id"),
            at: v["at"].as_i64()?,
            origin: if v["origin"] == "operador" {
                "operador"
            } else {
                "sessão"
            },
            session: s("session"),
            project: s("project"),
            src: s("src"),
            text: s("text"),
        })
    }
}

pub fn open(path: &Path) -> Res<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(SCHEMA)?;
    Ok(c)
}

pub fn open_ro(path: &Path) -> Res<Connection> {
    if !path.exists() {
        return Err(format!("{} não existe: rode `leme ingest`", path.display()).into());
    }
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

/// Grava a rodada e as entidades dela; devolve `false` se o id já estava.
pub fn insert(c: &Connection, r: &Round, entities: &[String], x: &Extractor) -> Res<bool> {
    let added = c
        .prepare_cached(
            "INSERT OR IGNORE INTO round(id, at, origin, session, project, src, text) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )?
        .execute(params![r.id, r.at, r.origin, r.session, r.project, r.src, r.text])?;
    if added == 0 {
        return Ok(false);
    }
    let n = c.last_insert_rowid();
    c.prepare_cached("INSERT INTO round_fts(rowid, text) VALUES(?1, ?2)")?
        .execute(params![n, r.text])?;
    for e in entities {
        let kind = e.split_once(':').map_or(e.as_str(), |k| k.0);
        c.prepare_cached(
            "INSERT INTO entity(id, kind, first_seen, last_seen, uses, stability) VALUES(?1,?2,?3,?3,1,?4)
             ON CONFLICT(id) DO UPDATE SET first_seen = min(first_seen, excluded.first_seen),
               last_seen = max(last_seen, excluded.last_seen), uses = uses + 1",
        )?
        .execute(params![e, kind, r.at, x.stability(kind)])?;
        c.prepare_cached("INSERT OR IGNORE INTO round_entity(entity, round) VALUES(?1, ?2)")?
            .execute(params![e, n])?;
    }
    Ok(true)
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

/// Lê todas as rodadas do log, em ordem de arquivo.
pub fn read_log(log_dir: &Path, mut f: impl FnMut(Round) -> Res<()>) -> Res<()> {
    let mut files: Vec<_> = match std::fs::read_dir(log_dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    files.retain(|p| p.extension().is_some_and(|e| e == "jsonl"));
    files.sort();
    for p in files {
        for line in std::io::BufReader::new(std::fs::File::open(&p)?).lines() {
            if let Some(r) = Round::from_log(&line?) {
                f(r)?;
            }
        }
    }
    Ok(())
}

/// Monta um banco novo só a partir do log, reextraindo as entidades, e troca o antigo por ele.
/// Os cursores do banco antigo são mantidos, se ele abrir; senão, o próximo ingest relê tudo e
/// descarta o que já está no log.
pub fn rebuild(db_path: &Path, log_dir: &Path, x: &Extractor) -> Res<usize> {
    let tmp = db_path.with_extension("db.novo");
    let _ = std::fs::remove_file(&tmp);
    let mut c = open(&tmp)?;
    let mut n = 0;
    let tx = c.transaction()?;
    read_log(log_dir, |r| {
        n += usize::from(insert(&tx, &r, &x.extract(&r.text), x)?);
        Ok(())
    })?;
    tx.commit()?;
    if db_path.exists()
        && c.execute("ATTACH DATABASE ?1 AS old", [db_path.display().to_string()])
            .is_ok()
    {
        let _ = c.execute("INSERT OR IGNORE INTO cursor SELECT * FROM old.cursor", []);
        c.execute("DETACH DATABASE old", [])?;
    }
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")?;
    drop(c);
    for ext in ["db-wal", "db-shm"] {
        let _ = std::fs::remove_file(db_path.with_extension(ext));
    }
    std::fs::rename(&tmp, db_path)?;
    Ok(n)
}
