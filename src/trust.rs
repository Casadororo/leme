//! A confiança de pasta do Claude Code. O CLI recusa o `--bg` numa pasta em que ninguém respondeu à
//! pergunta de confiança, e não há comando nem flag para responder por fora (conferido no `--help` do
//! 2.1.355): o que o CLI lê é `projects.<pasta>.hasTrustDialogAccepted` no `.claude.json` da conta.
//! O leme escreve só essa chave, só para a pasta de um repositório do `repos.toml` e só depois do Enter
//! no cartão que explica o que liberar quer dizer (`.claude/rules/seguranca.md`).
//!
//! A escrita convive com um `claude` aberto pela mesma trava que o CLI usa (a pasta
//! `.claude.json.lock`, medida com `strace`) e troca o arquivo de uma vez. Os bytes do resto do
//! arquivo ficam como estavam: só o valor daquela chave muda.

use crate::config::Config;
use crate::{Res, actions, db, tasks, time};
use rusqlite::Connection;
use serde_json::value::RawValue;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const KEY: &str = "hasTrustDialogAccepted";
/// Quanto esperar a trava de quem está gravando.
const WAIT: Duration = Duration::from_secs(5);
/// Trava parada há mais que isto é de um processo que morreu (o prazo do CLI).
const STALE: Duration = Duration::from_secs(10);

/// O arquivo em que o CLI guarda a confiança: `~/.claude.json` na conta padrão, ou o da pasta da
/// conta (o `.config.json` antigo, se ela tem um).
pub fn file(cfg: &Config) -> Option<PathBuf> {
    let home = crate::platform::home_dir()?;
    let old = cfg.claude_dir.join(".config.json");
    Some(if old.is_file() {
        old
    } else if cfg.claude_dir == home.join(".claude") {
        home.join(".claude.json")
    } else {
        cfg.claude_dir.join(".claude.json")
    })
}

/// O nome da pasta como o CLI o escreve: o caminho real, com `/`.
pub(crate) fn name(dir: &Path) -> String {
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let s = real.to_string_lossy();
    match cfg!(windows) {
        true => s.trim_start_matches(r"\\?\").replace('\\', "/"),
        false => s.into_owned(),
    }
}

/// A pasta pode ser liberada pelo leme? Só a de um repositório do `repos.toml` que é a raiz do próprio
/// repositório (o CLI julga pela raiz: marcar outra alargaria a confiança), e nunca a pasta pessoal
/// nem uma acima dela, que cobriria tudo.
pub fn eligible(cfg: &Config, dir: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(dir) else {
        return false;
    };
    let listed = cfg
        .repos
        .iter()
        .any(|(_, d)| std::fs::canonicalize(d).is_ok_and(|d| d == real));
    let home = crate::platform::home_dir().and_then(|h| std::fs::canonicalize(h).ok());
    listed && !home.is_some_and(|h| h.starts_with(&real)) && real.join(".git").is_dir()
}

/// A pasta, ou uma acima dela, já está liberada.
#[cfg(test)]
pub fn trusted(cfg: &Config, dir: &Path) -> bool {
    !marked(cfg, dir).is_empty()
}

/// As pastas com a marca que valem para `dir`: ela e as de cima.
fn marked(cfg: &Config, dir: &Path) -> Vec<String> {
    let text = file(cfg).and_then(|f| std::fs::read_to_string(f).ok());
    let v: serde_json::Value = text
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    real.ancestors()
        .map(name)
        .filter(|d| v["projects"][d][KEY] == true)
        .collect()
}

/// Nas pré-condições de um cartão de «só desta vez»: desde quando a pasta está aberta para o trabalho dele,
/// e o leme ainda a fecha.
const OPENED: &str = "aberta";
/// Quanto esperar o trabalho do cartão chegar ao painel, se o leme caiu enquanto ele começava.
const STARTING: i64 = 10 * 60_000;

struct Opened {
    card: i64,
    folder: String,
    at: i64,
}

/// As pastas abertas só para o trabalho de um cartão.
fn opened(c: &Connection) -> Res<Vec<Opened>> {
    let sql = format!(
        "SELECT id, json_extract(args, '$.pasta'), json_extract(preconditions, '$.{OPENED}')
         FROM proposal WHERE kind = 'liberar' AND json_extract(preconditions, '$.{OPENED}') > 0"
    );
    let rows = (c.prepare_cached(&sql)?)
        .query_map([], |r| {
            Ok(Opened {
                card: r.get(0)?,
                folder: name(Path::new(&r.get::<_, String>(1)?)),
                at: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Grava desde quando a pasta do cartão está aberta (0: não está). `was`: só se ainda for a de antes, porque
/// outra thread pode tê-la aberto de novo.
fn set_opened(c: &Connection, card: i64, at: i64, was: Option<i64>) -> Res<()> {
    c.execute(
        &format!(
            "UPDATE proposal SET preconditions =
               json_set(coalesce(preconditions, '{{}}'), '$.{OPENED}', ?2)
             WHERE id = ?1 AND (?3 IS NULL OR json_extract(preconditions, '$.{OPENED}') = ?3)"
        ),
        rusqlite::params![card, at, was],
    )?;
    Ok(())
}

/// Liberada de vez, pela pasta ou por uma acima dela: a que o leme só abriu para um trabalho não conta.
pub fn released(cfg: &Config, c: &Connection, dir: &Path) -> Res<bool> {
    let once = opened(c)?;
    Ok((marked(cfg, dir).iter()).any(|d| once.iter().all(|o| o.folder != *d)))
}

/// Um trabalho do leme pode subir em `dir`? A pasta aberta só para o trabalho de um cartão é dele, e de mais
/// nenhum. `card`: o cartão que abriu a pasta para este. A que ninguém liberou, quem recusa é o CLI.
pub fn allows(cfg: &Config, c: &Connection, dir: &Path, card: Option<i64>) -> Res<bool> {
    let marked = marked(cfg, dir);
    Ok(marked.is_empty()
        || released(cfg, c, dir)?
        || (opened(c)?.iter()).any(|o| Some(o.card) == card && marked.contains(&o.folder)))
}

/// Libera a pasta do cartão `p`, que o operador aprovou. «Só desta vez» deixa gravado, antes de abrir, que o
/// leme a fecha: se ele cair no meio, ela se fecha mesmo assim. A que já está liberada de vez não muda, e
/// a liberação de sempre vale por cima da de uma vez.
pub fn open(cfg: &Config, c: &Connection, p: &actions::Proposal) -> Res<()> {
    let dir = Path::new(p.args["pasta"].as_str().ok_or("o cartão sem a pasta")?);
    if released(cfg, c, dir)? {
        return Ok(());
    }
    if p.once {
        set_opened(c, p.id, time::now_ms(), None)?;
    }
    grant(cfg, dir)?;
    if !p.once {
        let dir = name(dir);
        for o in opened(c)?.into_iter().filter(|o| o.folder == dir) {
            set_opened(c, o.card, 0, None)?;
        }
    }
    Ok(())
}

/// O trabalho do cartão não começou: a pasta que o leme abriu para ele se fecha na próxima passada
/// (`close_once`).
pub fn unused(c: &Connection, card: i64) -> Res<()> {
    match opened(c)?.iter().find(|o| o.card == card) {
        Some(o) => set_opened(c, card, 1, Some(o.at)),
        None => Ok(()),
    }
}

/// Um trabalho que volta com uma mensagem. O da pasta aberta só para ele a abre de novo, até acabar outra
/// vez, porque a decisão do operador foi para ele; outro não aproveita a pasta que não é dele.
pub fn again(cfg: &Config, s: &tasks::Saved) -> Res<()> {
    let repo = cfg.repos.iter().find(|(k, _)| s.repos.first() == Some(k));
    let Some((_, dir)) = repo else {
        return Ok(());
    };
    let c = db::open(&cfg.db_path())?;
    if let Some(card) = s.liberou {
        open(cfg, &c, &actions::get(&c, card)?)?;
    }
    match allows(cfg, &c, dir, s.liberou)? {
        true => Ok(()),
        false => Err(format!(
            "a pasta {} está liberada só para outro trabalho. Peça um trabalho novo com o que falta: o \
             cartão dele libera a pasta.",
            dir.display()
        )
        .into()),
    }
}

/// Fecha de novo cada pasta aberta «só desta vez», assim que o trabalho dela acaba.
pub fn close_once(cfg: &Config) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let once = opened(&c)?;
    if once.is_empty() {
        return Ok(());
    }
    let jobs = tasks::all(cfg);
    let alive = |o: &Opened| {
        let mut own = (jobs.iter())
            .filter(|s| s.liberou == Some(o.card))
            .peekable();
        match own.peek() {
            Some(_) => own.any(|s| !tasks::ENDED.contains(&s.task.state.as_str())),
            None => time::now_ms() - o.at < STARTING,
        }
    };
    let (live, over): (Vec<_>, Vec<_>) = once.into_iter().partition(alive);
    for o in over {
        let dir = Path::new(&o.folder);
        if live.iter().all(|l| l.folder != o.folder) && marked(cfg, dir).contains(&o.folder) {
            write(cfg, dir, false)?;
        }
        set_opened(&c, o.card, 0, Some(o.at))?;
    }
    Ok(())
}

/// Põe a marca na pasta. Sem efeito se ela já a tem.
pub fn grant(cfg: &Config, dir: &Path) -> Res<()> {
    if marked(cfg, dir).contains(&name(dir)) {
        return Ok(());
    }
    if !eligible(cfg, dir) {
        return Err(format!("o leme não libera a pasta {}", dir.display()).into());
    }
    write(cfg, dir, true)
}

fn write(cfg: &Config, dir: &Path, on: bool) -> Res<()> {
    let file = file(cfg).ok_or("não achei a pasta pessoal")?;
    let _lock = Lock::take(&file)?;
    // Relido com a trava: o que um `claude` aberto gravou até agora fica.
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".into(),
        Err(e) => return Err(format!("não li {}: {e}", file.display()).into()),
    };
    let new = set_trust(&text, &name(dir), on)
        .ok_or_else(|| format!("não entendi {}; não mudei nada", file.display()))?;
    let tmp = file.with_extension(format!("json.tmp.leme.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| -> std::io::Result<()> {
        let mut f = crate::platform::open_private(
            std::fs::OpenOptions::new().write(true).create_new(true),
            &tmp,
        )?;
        f.write_all(new.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map_err(|e| format!("não gravei {}: {e}", file.display()).into())
}

struct Lock(PathBuf);

impl Lock {
    fn take(file: &Path) -> Res<Lock> {
        let mut dir = file.as_os_str().to_owned();
        dir.push(".lock");
        let dir = PathBuf::from(dir);
        let until = std::time::Instant::now() + WAIT;
        loop {
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Lock(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&dir)
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| {
                            SystemTime::now().duration_since(t).is_ok_and(|a| a > STALE)
                        });
                    if stale {
                        let _ = std::fs::remove_dir(&dir);
                    }
                }
                Err(e) => return Err(format!("não travei {}: {e}", file.display()).into()),
            }
            if std::time::Instant::now() >= until {
                return Err("o Claude Code está gravando a configuração; tente de novo".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

type Object<'a> = HashMap<String, &'a RawValue>;

/// Onde `part`, um pedaço de `whole`, começa nele.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

/// O texto com `projects.<dir>.hasTrustDialogAccepted = <on>` e o resto igual, byte a byte. `None`
/// quando o arquivo não tem a forma esperada: melhor não mexer.
fn set_trust(text: &str, dir: &str, on: bool) -> Option<String> {
    // Põe `entry` no começo do objeto que abre em `at`; `empty`: sem vírgula depois.
    let insert = |at: usize, entry: String, empty: bool| {
        let comma = if empty { "" } else { "," };
        format!("{}{entry}{comma}{}", &text[..=at], &text[at + 1..])
    };
    let key = serde_json::to_string(dir).ok()?;
    let top: Object = serde_json::from_str(text).ok()?;
    let Some(projects) = top.get("projects").map(|r| r.get()) else {
        let at = text.find('{')?;
        let entry = format!("\n  \"projects\": {{{key}: {{\"{KEY}\": {on}}}}}");
        return Some(insert(at, entry, top.is_empty()));
    };
    let all: Object = serde_json::from_str(projects).ok()?;
    let Some(one) = all.get(dir).map(|r| r.get()) else {
        let entry = format!("\n    {key}: {{\"{KEY}\": {on}}}");
        return Some(insert(offset(text, projects), entry, all.is_empty()));
    };
    let fields: Object = serde_json::from_str(one).ok()?;
    match fields.get(KEY).map(|r| r.get()) {
        Some(old) => {
            let at = offset(text, old);
            Some(format!("{}{on}{}", &text[..at], &text[at + old.len()..]))
        }
        None => {
            let entry = format!("\n      \"{KEY}\": {on}");
            Some(insert(offset(text, one), entry, fields.is_empty()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    #[test]
    fn only_that_key_of_that_folder_changes() {
        let cases = [
            "{\n  \"a\": 0.10000000000000001,\n  \"projects\": {\n    \"/x\": {\n      \"hasTrustDialogAccepted\": false,\n      \"z\": [1,2]\n    },\n    \"/y\": {}\n  }\n}",
            "{\n  \"projects\": {\n    \"/x\": {\"z\": 1}\n  },\n  \"b\": 9007199254740993\n}",
            "{\"projects\": {\"/x\": {}}}",
            "{\"projects\": {}}",
            "{\"projects\": {\"/y\": {\"hasTrustDialogAccepted\": true}}}",
            "{\"b\": 1}",
            "{}",
        ];
        for before in cases {
            let after = set_trust(before, "/x", true).unwrap();
            let v: serde_json::Value =
                serde_json::from_str(&after).unwrap_or_else(|e| panic!("{e}: {after}"));
            assert_eq!(v["projects"]["/x"][KEY], true, "{after}");
            // Tirado o que entrou, sobra o arquivo de antes, byte a byte.
            let head = before
                .bytes()
                .zip(after.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let tail = before[head..]
                .bytes()
                .rev()
                .zip(after[head..].bytes().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let gone = &before[head..before.len() - tail];
            assert!(["", "fals"].contains(&gone), "saiu «{gone}» de {before}");
        }
        assert_eq!(set_trust("[]", "/x", true), None);
        assert_eq!(set_trust("{\"projects\": 3}", "/x", true), None);
    }

    /// Só a pasta de um repositório do `repos.toml`, raiz dele; a trava de um `claude` é respeitada, a
    /// parada há muito é retirada.
    #[test]
    fn grants_only_a_listed_repository_and_respects_the_lock() {
        let mut cfg = config("confianca");
        cfg.claude_dir = cfg.data_dir.join("conta");
        let repo = cfg.data_dir.join("loja");
        let other = cfg.data_dir.join("outra");
        for d in [&repo, &other] {
            std::fs::create_dir_all(d.join(".git")).unwrap();
        }
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        std::fs::create_dir_all(&cfg.claude_dir).unwrap();
        cfg.repos = vec![
            ("acme/loja".into(), repo.clone()),
            ("acme/sub".into(), repo.join("sub")),
        ];
        assert!(eligible(&cfg, &repo));
        assert!(!eligible(&cfg, &other), "fora do repos.toml");
        assert!(!eligible(&cfg, &repo.join("sub")), "não é a raiz");
        assert!(grant(&cfg, &other).is_err());

        let f = file(&cfg).unwrap();
        assert_eq!(f, cfg.claude_dir.join(".claude.json"));
        std::fs::write(&f, "{\"numStartups\": 3}").unwrap();
        let lock = cfg.claude_dir.join(".claude.json.lock");
        std::fs::create_dir(&lock).unwrap();
        let held = lock.clone();
        let other_claude = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_dir(held).unwrap();
        });
        let started = std::time::Instant::now();
        grant(&cfg, &repo).unwrap();
        other_claude.join().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300), "esperou");
        assert!(!lock.exists(), "soltou a trava");
        assert!(trusted(&cfg, &repo) && trusted(&cfg, &repo.join("sub")));
        assert!(!trusted(&cfg, &other));
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("\"numStartups\": 3"), "{text}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// «Só desta vez»: a pasta é do trabalho daquele cartão. Ela fecha quando ele acaba, também na cópia em
    /// que ele trabalha e depois de um começo que falhou, e volta a abrir só para ele. Outro trabalho nela
    /// não sobe nem continua. A que o operador já tinha aberto não é do leme fechar.
    #[test]
    fn a_folder_opened_once_is_only_for_its_job() {
        let mut cfg = config("confianca-uma-vez");
        cfg.claude_dir = cfg.data_dir.join("conta");
        std::fs::create_dir_all(&cfg.claude_dir).unwrap();
        let repo = cfg.data_dir.join("loja");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        cfg.repos = vec![("acme/loja".into(), repo.clone())];
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(cfg.data_dir.join("run")).unwrap();
        std::fs::create_dir_all(tasks::dir(&cfg)).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let account = file(&cfg).unwrap();
        std::fs::write(&account, "{\"b\": 1}").unwrap();
        let approved = |once: bool| {
            actions::open_turn(&cfg, "geral", "arruma a loja").unwrap();
            let a = serde_json::json!({"pasta": repo});
            let id = actions::propose(&c, &cfg, "liberar", &a, "", true).unwrap();
            actions::set_once(&c, id, once).unwrap();
            actions::decide(&c, &cfg, id, "aprovada").unwrap();
            open(&cfg, &c, &actions::get(&c, id).unwrap()).unwrap();
            id
        };
        let job = |n: i64, card: Option<i64>, state: &str| {
            let s = tasks::Saved {
                task: tasks::Task {
                    id: format!("trabalho:{n}"),
                    kind: "trabalho".into(),
                    state: state.into(),
                    ..Default::default()
                },
                repos: vec!["acme/loja".into()],
                // A cópia dele, e não a pasta do repositório.
                pasta: Some(repo.join(".claude/worktrees/x").display().to_string()),
                liberou: card,
                ..Default::default()
            };
            tasks::save(&tasks::path(&cfg, &s.task.id), &s).unwrap();
            s
        };
        let open_now = || {
            close_once(&cfg).unwrap();
            trusted(&cfg, &repo)
        };
        let may = |card: Option<i64>| allows(&cfg, &c, &repo, card).unwrap();

        let card = approved(true);
        assert!(open_now(), "o trabalho ainda está começando");
        assert!(may(Some(card)) && !may(None) && !may(Some(card + 1)));
        assert!(!released(&cfg, &c, &repo).unwrap());
        // O começo falhou e ele tentou de novo: a pasta continua sendo só dele.
        open(&cfg, &c, &actions::get(&c, card).unwrap()).unwrap();
        assert!(!may(None));
        job(1, Some(card), "rodando");
        let other = job(2, None, "rodando");
        assert!(open_now());
        assert!(again(&cfg, &other).is_err(), "outro não aproveita");
        let mine = job(1, Some(card), "pronto");
        assert!(!open_now(), "acabou, com outro trabalho ainda rodando");
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&account).unwrap()).unwrap();
        assert_eq!(v["b"], 1);

        // Continuado, ela abre só para ele, e fecha outra vez.
        again(&cfg, &mine).unwrap();
        assert!(may(Some(card)) && !may(None));
        job(1, Some(card), "rodando");
        assert!(open_now());
        job(1, Some(card), "parado");
        assert!(!open_now());

        // O começo que falhou de vez, e o leme que caiu no meio de um.
        let failed = approved(true);
        unused(&c, failed).unwrap();
        assert!(!open_now());
        let lost = approved(true);
        set_opened(&c, lost, time::now_ms() - STARTING, None).unwrap();
        assert!(!open_now());

        // Dois cartões: a pasta fica até o último acabar.
        let (one, two) = (approved(true), approved(true));
        job(3, Some(one), "pronto");
        job(4, Some(two), "rodando");
        assert!(open_now());
        assert!(may(Some(two)) && !may(Some(one)) && !may(None));
        // A de sempre vale por cima da de uma vez, e depois dela o leme não fecha mais nada.
        approved(false);
        job(4, Some(two), "pronto");
        assert!(open_now() && may(None));
        let late = approved(true);
        unused(&c, late).unwrap();
        assert!(open_now() && may(None), "a que ele já tinha liberado");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
