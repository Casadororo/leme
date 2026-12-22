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
pub fn trusted(cfg: &Config, dir: &Path) -> bool {
    let v = account(cfg);
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    real.ancestors()
        .any(|d| v["projects"][name(d)][KEY] == true)
}

/// A marca está nesta pasta, e não numa acima dela.
fn trusted_itself(cfg: &Config, dir: &Path) -> bool {
    account(cfg)["projects"][name(dir)][KEY] == true
}

fn account(cfg: &Config) -> serde_json::Value {
    let text = file(cfg).and_then(|f| std::fs::read_to_string(f).ok());
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Nas pré-condições do cartão de liberar: o leme abriu a pasta só para o trabalho dele, e ainda a fecha.
const OPENED: &str = "aberta";

/// Libera a pasta do cartão `p`, que o operador acabou de aprovar. «Só desta vez» deixa a marca de que o
/// leme a fecha depois (`close_once`), gravada antes de abrir: se ele cair no meio, ela se fecha mesmo
/// assim. A liberação de sempre vale por cima da de uma vez.
pub fn open(cfg: &Config, c: &Connection, p: &actions::Proposal) -> Res<()> {
    let folder = p.args["pasta"].as_str().ok_or("o cartão sem a pasta")?;
    if p.once {
        actions::mark(c, p.id, OPENED, true)?;
        // Já aberta por fora: não é o leme quem a fecha.
        if !grant(cfg, Path::new(folder))?
            && opened(c)?.iter().all(|o| o.0 == p.id || o.1 != folder)
        {
            actions::mark(c, p.id, OPENED, false)?;
        }
        return Ok(());
    }
    grant(cfg, Path::new(folder))?;
    for (id, _) in opened(c)?.into_iter().filter(|o| o.1 == folder) {
        actions::mark(c, id, OPENED, false)?;
    }
    Ok(())
}

/// Os cartões cuja pasta o leme ainda vai fechar: a proposta e a pasta.
fn opened(c: &Connection) -> Res<Vec<(i64, String)>> {
    let sql = format!(
        "SELECT id, json_extract(args, '$.pasta') FROM proposal
         WHERE kind = 'liberar' AND json_extract(preconditions, '$.{OPENED}') = 1"
    );
    let rows = (c.prepare_cached(&sql)?)
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A pasta está aberta só para o trabalho de um cartão: outro trabalho nela pede o cartão dele. Na
/// dúvida (o banco não respondeu), está.
pub fn only_once(c: &Connection, folder: &str) -> bool {
    opened(c).map_or(true, |l| l.iter().any(|o| o.1 == folder))
}

/// Fecha de novo as pastas liberadas «só desta vez»: quando nenhum trabalho do leme nela está vivo. Um que
/// acabou ainda pode ser continuado até o leme o encerrar (`agents::sweep`), ou por um dia.
pub fn close_once(cfg: &Config) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let now = time::now_ms();
    let alive = |s: &tasks::Saved| match s.task.ended_at {
        Some(at) if tasks::ENDED.contains(&s.task.state.as_str()) => {
            s.limpo != Some(true) && now - at < time::DAY_MS
        }
        _ => true,
    };
    let mut jobs: Option<Vec<tasks::Saved>> = None;
    for (id, folder) in opened(&c)? {
        // O Enter acabou de ser dado, e o trabalho ainda não está no painel.
        let starting: bool = c.query_row(
            "SELECT status = 'aprovada' AND decided_at > ?2 FROM proposal WHERE id = ?1",
            rusqlite::params![id, now - 120_000],
            |r| r.get(0),
        )?;
        let jobs = jobs.get_or_insert_with(|| tasks::all(cfg));
        let busy = |s: &tasks::Saved| {
            s.task.kind == "trabalho" && s.pasta.as_deref() == Some(&*folder) && alive(s)
        };
        if starting || jobs.iter().any(busy) {
            continue;
        }
        revoke(cfg, Path::new(&folder))?;
        actions::mark(&c, id, OPENED, false)?;
    }
    Ok(())
}

/// Tira a marca que o leme pôs na pasta.
fn revoke(cfg: &Config, dir: &Path) -> Res<()> {
    match trusted_itself(cfg, dir) {
        true => write(cfg, dir, false),
        false => Ok(()),
    }
}

/// Libera a pasta. Sem efeito (`false`) se ela já está liberada.
pub fn grant(cfg: &Config, dir: &Path) -> Res<bool> {
    if trusted(cfg, dir) {
        return Ok(false);
    }
    if !eligible(cfg, dir) {
        return Err(format!("o leme não libera a pasta {}", dir.display()).into());
    }
    write(cfg, dir, true)?;
    Ok(true)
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

    /// «Só desta vez»: a pasta fica aberta enquanto o trabalho dela está vivo, e fecha quando o leme o
    /// encerra, sem mexer no resto do arquivo. A que o operador já tinha aberto não é do leme fechar, e a
    /// liberação de sempre vale por cima.
    #[test]
    fn a_folder_opened_once_closes_after_its_job() {
        let mut cfg = config("confianca-uma-vez");
        cfg.claude_dir = cfg.data_dir.join("conta");
        std::fs::create_dir_all(&cfg.claude_dir).unwrap();
        let repo = cfg.data_dir.join("loja");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        cfg.repos = vec![("acme/loja".into(), repo.clone())];
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(cfg.data_dir.join("run")).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let folder = repo.display().to_string();
        let account = file(&cfg).unwrap();
        std::fs::write(&account, "{\"b\": 1}").unwrap();
        let approved = |once: bool| {
            actions::open_turn(&cfg, "geral", "arruma a loja").unwrap();
            let a = serde_json::json!({"pasta": folder});
            let id = actions::propose(&c, &cfg, "liberar", &a, "", true).unwrap();
            actions::mark(&c, id, actions::ONCE, once).unwrap();
            actions::decide(&c, &cfg, id, "aprovada").unwrap();
            open(&cfg, &c, &actions::get(&c, id).unwrap()).unwrap();
        };
        let old = || {
            c.execute("UPDATE proposal SET decided_at = 1", []).unwrap();
        };
        let now = || {
            close_once(&cfg).unwrap();
            (trusted(&cfg, &repo), only_once(&c, &folder))
        };
        approved(true);
        assert_eq!(now(), (true, true), "o trabalho ainda está começando");
        old();
        let mut job = tasks::Saved {
            task: tasks::Task {
                id: "trabalho:1".into(),
                kind: "trabalho".into(),
                state: "rodando".into(),
                ..Default::default()
            },
            pasta: Some(folder.clone()),
            limpo: Some(false),
            ..Default::default()
        };
        std::fs::create_dir_all(tasks::dir(&cfg)).unwrap();
        let mut set = |state: &str, ended: Option<i64>, clean: bool| {
            (job.task.state, job.task.ended_at) = (state.into(), ended);
            job.limpo = Some(clean);
            tasks::save(&tasks::path(&cfg, "trabalho:1"), &job).unwrap();
        };
        set("rodando", None, false);
        assert_eq!(now(), (true, true));
        set("pronto", Some(time::now_ms()), false);
        assert_eq!(now(), (true, true), "ainda dá para continuá-lo");
        set("pronto", Some(time::now_ms()), true);
        assert_eq!(now(), (false, false), "encerrado");
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&account).unwrap()).unwrap();
        assert_eq!(v["b"], 1);

        // A de sempre, por cima da de uma vez.
        approved(true);
        approved(false);
        old();
        assert_eq!(now(), (true, false));
        // Já aberta por fora: a de uma vez não a fecha.
        approved(true);
        old();
        assert_eq!(now(), (true, false));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
