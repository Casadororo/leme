//! A confiança de pasta do Claude Code. O CLI recusa o `--bg` numa pasta em que ninguém respondeu à
//! pergunta de confiança, e não há comando nem flag para responder por fora (conferido no `--help` do
//! 2.1.355): o que o CLI lê é `projects.<pasta>.hasTrustDialogAccepted` no `.claude.json` da conta.
//! O leme escreve só essa chave, só para a pasta de um repositório do `repos.toml` e só depois do Enter
//! no cartão que explica o que liberar quer dizer (`.claude/rules/seguranca.md`).
//!
//! A escrita convive com um `claude` aberto pela mesma trava que o CLI usa (a pasta
//! `.claude.json.lock`, medida com `strace`) e troca o arquivo de uma vez. Os bytes do resto do
//! arquivo ficam como estavam: só o valor daquela chave muda.

use crate::agents::{self, Untrusted};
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
/// nem uma acima dela, que cobriria tudo. O `.git` que é ligação, ou que usa os objetos do de outra pasta
/// (`commondir`), também não: o repositório é o de lá, e a liberação de lá deixaria um segundo trabalho usar a
/// que se abriu aqui só para um.
pub fn eligible(cfg: &Config, dir: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(dir) else {
        return false;
    };
    let is = |d: &Path| std::fs::canonicalize(d).is_ok_and(|d| d == real);
    let listed = cfg.repos.iter().any(|(_, d)| is(d));
    let home = crate::platform::home_dir().and_then(|h| std::fs::canonicalize(h).ok());
    listed
        && !home.is_some_and(|h| h.starts_with(&real))
        && std::fs::symlink_metadata(real.join(".git")).is_ok_and(|m| m.is_dir())
        && agents::root(&real).is_none_or(|r| is(&r))
}

/// Alguma marca vale para a pasta.
#[cfg(test)]
pub fn trusted(cfg: &Config, dir: &Path) -> bool {
    !marked(&file(cfg).unwrap(), &[dir.to_path_buf()])
        .unwrap()
        .is_empty()
}

/// O arquivo da conta. O que não existe é o de quem não liberou nada; o que não se lê é um erro, porque não
/// diz se há marca nem se ela saiu.
fn account(file: &Path) -> Res<serde_json::Value> {
    let text = match crate::platform::read(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(serde_json::json!({})),
        Err(e) => return Err(format!("não li {}: {e}", file.display()).into()),
    };
    serde_json::from_str(&text).map_err(|e| format!("não entendi {}: {e}", file.display()).into())
}

/// As pastas com a marca que valem para `dirs`. O CLI sobe de cada uma até a raiz do repositório e para ali:
/// a marca da pasta que guarda os clones não libera nenhum deles (medido no 2.1.356). Fora de um
/// repositório, ele sobe até o fim.
fn marked(file: &Path, dirs: &[PathBuf]) -> Res<Vec<String>> {
    let v = account(file)?;
    let mut all = Vec::new();
    for dir in dirs {
        let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        for d in real.ancestors() {
            all.extend(Some(name(d)).filter(|n| v["projects"][n.as_str()][KEY] == true));
            if d.join(".git").exists() {
                break;
            }
        }
    }
    Ok(all)
}

/// Nas pré-condições de um cartão de «só desta vez»: a pasta que o leme abriu para o trabalho dele e ainda
/// fecha, com o arquivo da conta e o nome que ela tem lá. Só por eles ela se fecha: a conta configurada e o
/// caminho da pasta podem mudar antes de o trabalho acabar.
///
/// Este registro e a marca mudam juntos, com a trava do arquivo na mão, e se leem do mesmo jeito: fora dela,
/// a pasta aberta para um trabalho poderia parecer liberada de vez, e a liberada de vez, só aberta.
const OPENED: &str = "aberta";
/// Quanto esperar o trabalho do cartão chegar ao painel, se o leme caiu enquanto ele começava.
const STARTING: i64 = 10 * 60_000;

#[derive(PartialEq)]
struct Opened {
    card: i64,
    at: i64,
    file: PathBuf,
    folder: String,
}

impl Opened {
    /// A mesma conta: o arquivo pode ter dois caminhos.
    fn of(&self, file: &Path) -> bool {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        self.file == file || real(&self.file) == real(file)
    }
}

/// As pastas abertas só para o trabalho de um cartão.
fn opened(c: &Connection) -> Res<Vec<Opened>> {
    let sql = format!(
        "SELECT id, json_extract(preconditions, '$.{OPENED}.em'),
                json_extract(preconditions, '$.{OPENED}.conta'),
                json_extract(preconditions, '$.{OPENED}.pasta')
         FROM proposal
         WHERE kind = 'liberar' AND json_extract(preconditions, '$.{OPENED}.em') IS NOT NULL"
    );
    let rows = (c.prepare_cached(&sql)?)
        .query_map([], |r| {
            Ok(Opened {
                card: r.get(0)?,
                at: r.get(1)?,
                file: PathBuf::from(r.get::<_, String>(2)?),
                folder: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn note(c: &Connection, o: &Opened) -> Res<()> {
    let at = serde_json::json!({"em": o.at, "conta": o.file, "pasta": o.folder});
    c.execute(
        &format!(
            "UPDATE proposal SET preconditions =
               json_set(coalesce(preconditions, '{{}}'), '$.{OPENED}', json(?2)) WHERE id = ?1"
        ),
        rusqlite::params![o.card, at.to_string()],
    )?;
    Ok(())
}

fn forget(c: &Connection, card: i64) -> Res<()> {
    c.execute(
        &format!(
            "UPDATE proposal SET preconditions = json_remove(preconditions, '$.{OPENED}') WHERE id = ?1"
        ),
        [card],
    )?;
    Ok(())
}

/// As marcas que valem para `dirs`, e as pastas que o leme abriu para um trabalho só, nesta conta.
fn now(cfg: &Config, c: &Connection, dirs: &[PathBuf]) -> Res<(Vec<String>, Vec<Opened>)> {
    let file = file(cfg).ok_or("não achei a pasta pessoal")?;
    let _lock = file.exists().then(|| Lock::take(&file)).transpose()?;
    let once = opened(c)?.into_iter().filter(|o| o.of(&file)).collect();
    Ok((marked(&file, dirs)?, once))
}

/// Uma das marcas é de sempre: a que o leme só pôs para um trabalho não conta.
fn for_good(marks: &[String], once: &[Opened]) -> bool {
    (marks.iter()).any(|d| once.iter().all(|o| o.folder != *d))
}

/// Liberada de vez.
pub fn released(cfg: &Config, c: &Connection, dir: &Path) -> Res<bool> {
    let (marks, once) = now(cfg, c, &[dir.to_path_buf()])?;
    Ok(for_good(&marks, &once))
}

/// Um trabalho do leme pode subir em `dir`? A pasta aberta só para o trabalho de um cartão é dele, e de mais
/// nenhum. `card`: o cartão que abriu a pasta para este. A que ninguém liberou já se recusa aqui, sem
/// esperar o CLI: até ele olhar, o cartão de outro trabalho poderia abri-la. Só a que o leme nunca abre
/// (`eligible`) fica para o CLI julgar.
pub fn check(cfg: &Config, c: &Connection, dir: &Path, card: Option<i64>) -> Res<()> {
    // Numa cópia do repositório, vale também a raiz dele.
    let mut dirs = vec![dir.to_path_buf()];
    dirs.extend(agents::root(dir));
    let (marks, once) = now(cfg, c, &dirs)?;
    let own = |o: &Opened| Some(o.card) == card && marks.contains(&o.folder);
    let ours = || (dirs.iter().flat_map(|d| d.ancestors())).any(|d| eligible(cfg, d));
    if for_good(&marks, &once) || once.iter().any(own) || marks.is_empty() && !ours() {
        return Ok(());
    }
    Err(Untrusted {
        folder: dir.display().to_string(),
        other: !marks.is_empty(),
    }
    .into())
}

/// Libera a pasta do cartão `p`, que o operador aprovou. «Só desta vez» deixa gravado, antes de abrir, que o
/// leme a fecha: se ele cair no meio, ela se fecha mesmo assim. A que já está liberada de vez não muda, e
/// a liberação de sempre vale por cima da de uma vez.
pub fn open(cfg: &Config, c: &Connection, p: &actions::Proposal) -> Res<()> {
    let dir = Path::new(p.args["pasta"].as_str().ok_or("o cartão sem a pasta")?);
    let file = file(cfg).ok_or("não achei a pasta pessoal")?;
    let folder = name(dir);
    // O que este cartão abriu noutra conta, ou por outro caminho: o registro é um só, e o novo o apagaria.
    for old in opened(c)? {
        if old.card == p.id && !(old.folder == folder && old.of(&file)) {
            close(c, &old)?;
        }
    }
    let _lock = Lock::take(&file)?;
    let marks = marked(&file, &[dir.to_path_buf()])?;
    let once: Vec<_> = (opened(c)?.into_iter()).filter(|o| o.of(&file)).collect();
    if for_good(&marks, &once) {
        return Ok(());
    }
    if !eligible(cfg, dir) {
        return Err(format!("o leme não libera a pasta {}", dir.display()).into());
    }
    if p.once {
        note(
            c,
            &Opened {
                card: p.id,
                at: time::now_ms(),
                file: file.clone(),
                folder: folder.clone(),
            },
        )?;
    }
    if !marks.contains(&folder)
        && let Err(e) = write(&file, &folder, true)
    {
        // Não abriu: a marca que aparecer depois é do operador, e não é do leme fechar.
        forget(c, p.id)?;
        return Err(e);
    }
    if !p.once {
        for o in once.iter().filter(|o| o.folder == folder) {
            forget(c, o.card)?;
        }
    }
    Ok(())
}

/// O trabalho do cartão não começou: a pasta que o leme abriu para ele se fecha na próxima passada
/// (`close_once`).
pub fn unused(c: &Connection, card: i64) -> Res<()> {
    c.execute(
        &format!(
            "UPDATE proposal SET preconditions = json_set(preconditions, '$.{OPENED}.em', 0)
             WHERE id = ?1 AND json_extract(preconditions, '$.{OPENED}.em') IS NOT NULL"
        ),
        [card],
    )?;
    Ok(())
}

/// Um trabalho que volta com uma mensagem. O da pasta aberta só para ele a abre de novo, até acabar outra
/// vez, porque a decisão do operador foi para ele; outro não aproveita a pasta que não é dele. A pasta é a
/// do trabalho, e não a que o `repos.toml` diz hoje: o repositório pode ter mudado de nome lá.
pub fn again(cfg: &Config, s: &tasks::Saved) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    if let Some(card) = s.liberou {
        open(cfg, &c, &actions::get(&c, card)?)?;
    }
    let dir = agents::folder(cfg, s);
    check(cfg, &c, &dir, s.liberou).map_err(|e| match e.downcast_ref::<Untrusted>() {
        Some(u) if !u.other => agents::closed_since(&dir).into(),
        _ => e,
    })
}

/// Fecha de novo cada pasta aberta «só desta vez», assim que o trabalho dela acaba. A que não deu para
/// fechar continua registrada, e a próxima passada tenta de novo.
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
    let mut ran = Ok(());
    for o in once.iter().filter(|o| !alive(o)) {
        if let Err(e) = close(&c, o) {
            ran = Err(e);
        }
    }
    ran
}

fn close(c: &Connection, o: &Opened) -> Res<()> {
    let _lock = Lock::take(&o.file)?;
    let once = opened(c)?;
    // Enquanto a trava não vinha, o trabalho pode ter continuado, e o operador, liberado a pasta de vez.
    if !once.contains(o) {
        return Ok(());
    }
    let shared = (once.iter()).any(|x| x.card != o.card && x.folder == o.folder && x.of(&o.file));
    if !shared && account(&o.file)?["projects"][o.folder.as_str()][KEY] == true {
        write(&o.file, &o.folder, false)?;
    }
    forget(c, o.card)
}

/// O operador que responde à pergunta de confiança no `claude`.
#[cfg(test)]
pub fn grant(cfg: &Config, dir: &Path) -> Res<()> {
    let file = file(cfg).unwrap();
    let _lock = Lock::take(&file)?;
    write(&file, &name(dir), true)
}

/// Põe ou tira a marca da pasta, com a trava na mão.
fn write(file: &Path, folder: &str, on: bool) -> Res<()> {
    // Relido com a trava: o que um `claude` aberto gravou até agora fica.
    let text = match crate::platform::read(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".into(),
        Err(e) => return Err(format!("não li {}: {e}", file.display()).into()),
    };
    let new = set_trust(&text, folder, on)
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
        drop(f);
        crate::platform::patient(|| std::fs::rename(&tmp, file))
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

    struct Lab {
        cfg: Config,
        c: Connection,
        repo: PathBuf,
    }

    /// Uma conta à parte e um repositório do `repos.toml`, que ninguém liberou.
    fn lab(name: &str) -> Lab {
        let mut cfg = config(name);
        cfg.claude_dir = cfg.data_dir.join("conta");
        let repo = cfg.data_dir.join("loja");
        cfg.ensure_data_dir().unwrap();
        for d in [
            repo.join(".git"),
            cfg.claude_dir.clone(),
            cfg.data_dir.join("run"),
            tasks::dir(&cfg),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        cfg.repos = vec![("acme/loja".into(), repo.clone())];
        std::fs::write(file(&cfg).unwrap(), "{\"b\": 1}").unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        Lab { cfg, c, repo }
    }

    impl Lab {
        fn card_for(&self, dir: &Path, once: bool) -> actions::Proposal {
            actions::open_turn(&self.cfg, "geral", "arruma a loja").unwrap();
            let a = serde_json::json!({"pasta": dir});
            let id = actions::propose(&self.c, &self.cfg, "liberar", &a, "", true).unwrap();
            actions::set_once(&self.c, id, once).unwrap();
            actions::decide(&self.c, &self.cfg, id, "aprovada").unwrap();
            actions::get(&self.c, id).unwrap()
        }

        fn card(&self, once: bool) -> actions::Proposal {
            self.card_for(&self.cfg.repos[0].1, once)
        }

        fn open(&self, p: &actions::Proposal) -> Res<()> {
            open(&self.cfg, &self.c, p)
        }

        fn approved(&self, once: bool) -> i64 {
            let p = self.card(once);
            self.open(&p).unwrap();
            p.id
        }

        fn job(&self, n: i64, card: Option<i64>, state: &str) -> tasks::Saved {
            // A cópia dele, e não a pasta do repositório.
            let copy = self.repo.join(".claude/worktrees/x");
            std::fs::create_dir_all(&copy).unwrap();
            let s = tasks::Saved {
                task: tasks::Task {
                    id: format!("trabalho:{n}"),
                    kind: "trabalho".into(),
                    state: state.into(),
                    ..Default::default()
                },
                repos: vec!["acme/loja".into()],
                pasta: Some(copy.display().to_string()),
                liberou: card,
                ..Default::default()
            };
            tasks::save(&tasks::path(&self.cfg, &s.task.id), &s).unwrap();
            s
        }

        /// A pasta tem a marca, depois de o leme fechar o que já acabou.
        fn open_now(&self) -> bool {
            close_once(&self.cfg).unwrap();
            trusted(&self.cfg, &self.repo)
        }

        fn may(&self, card: Option<i64>) -> bool {
            check(&self.cfg, &self.c, &self.repo, card).is_ok()
        }

        fn lock(&self) -> PathBuf {
            self.cfg.claude_dir.join(".claude.json.lock")
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.cfg.data_dir);
        }
    }

    /// Só a pasta de um repositório do `repos.toml`, raiz dele; a trava de um `claude` é respeitada, a
    /// parada há muito é retirada.
    #[test]
    fn opens_only_a_listed_repository_and_respects_the_lock() {
        let mut l = lab("confianca");
        let (other, sub) = (l.cfg.data_dir.join("outra"), l.repo.join("sub"));
        std::fs::create_dir_all(other.join(".git")).unwrap();
        std::fs::create_dir_all(&sub).unwrap();
        l.cfg.repos.push(("acme/sub".into(), sub.clone()));
        assert!(eligible(&l.cfg, &l.repo));
        assert!(!eligible(&l.cfg, &other), "fora do repos.toml");
        assert!(!eligible(&l.cfg, &sub), "não é a raiz");
        assert!(l.open(&l.card_for(&other, false)).is_err());

        let f = file(&l.cfg).unwrap();
        assert_eq!(f, l.cfg.claude_dir.join(".claude.json"));
        std::fs::write(&f, "{\"numStartups\": 3}").unwrap();
        std::fs::create_dir(l.lock()).unwrap();
        let held = l.lock();
        let other_claude = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_dir(held).unwrap();
        });
        let started = std::time::Instant::now();
        l.approved(false);
        other_claude.join().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300), "esperou");
        assert!(!l.lock().exists(), "soltou a trava");
        assert!(trusted(&l.cfg, &l.repo) && trusted(&l.cfg, &sub));
        assert!(!trusted(&l.cfg, &other));
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("\"numStartups\": 3"), "{text}");
    }

    /// «Só desta vez»: a pasta é do trabalho daquele cartão. Ela fecha quando ele acaba, também na cópia em
    /// que ele trabalha e depois de um começo que falhou, e volta a abrir só para ele. Outro trabalho nela
    /// não sobe nem continua. A que o operador já tinha aberto não é do leme fechar.
    #[test]
    fn a_folder_opened_once_is_only_for_its_job() {
        let mut l = lab("confianca-uma-vez");
        assert!(!l.may(None), "a que ninguém liberou não espera o CLI");
        let card = l.approved(true);
        assert!(l.open_now(), "o trabalho ainda está começando");
        assert!(l.may(Some(card)) && !l.may(None) && !l.may(Some(card + 1)));
        assert!(!released(&l.cfg, &l.c, &l.repo).unwrap());
        // O começo falhou e ele tentou de novo: a pasta continua sendo só dele.
        l.open(&actions::get(&l.c, card).unwrap()).unwrap();
        assert!(!l.may(None));
        l.job(1, Some(card), "rodando");
        let other = l.job(2, None, "rodando");
        assert!(l.open_now());
        let refused = || again(&l.cfg, &other).unwrap_err().to_string();
        assert!(refused().contains("só para outro trabalho"));
        // Também com o repositório de outro nome no `repos.toml`.
        l.cfg.repos[0].0 = "acme/store".into();
        assert!(again(&l.cfg, &other).is_err());
        l.cfg.repos[0].0 = "acme/loja".into();
        let mine = l.job(1, Some(card), "pronto");
        assert!(!l.open_now(), "acabou, com outro trabalho ainda rodando");
        let e = again(&l.cfg, &other).unwrap_err().to_string();
        assert!(e.contains("não está mais liberada"), "{e}");
        assert_eq!(account(&file(&l.cfg).unwrap()).unwrap()["b"], 1);

        // Continuado, ela abre só para ele, e fecha outra vez.
        again(&l.cfg, &mine).unwrap();
        assert!(l.may(Some(card)) && !l.may(None));
        l.job(1, Some(card), "rodando");
        assert!(l.open_now());
        l.job(1, Some(card), "parado");
        assert!(!l.open_now());

        // O começo que falhou de vez, e o leme que caiu no meio de um.
        unused(&l.c, l.approved(true)).unwrap();
        assert!(!l.open_now());
        let lost = l.approved(true);
        let mut o = opened(&l.c).unwrap().remove(0);
        assert_eq!(o.card, lost);
        o.at -= STARTING;
        note(&l.c, &o).unwrap();
        assert!(!l.open_now());

        // Dois cartões: a pasta fica até o último acabar.
        let (one, two) = (l.approved(true), l.approved(true));
        l.job(3, Some(one), "pronto");
        l.job(4, Some(two), "rodando");
        assert!(l.open_now());
        assert!(l.may(Some(two)) && !l.may(Some(one)) && !l.may(None));
        // A de sempre vale por cima da de uma vez, e depois dela o leme não fecha mais nada.
        l.approved(false);
        l.job(4, Some(two), "pronto");
        assert!(l.open_now() && l.may(None));
        unused(&l.c, l.approved(true)).unwrap();
        assert!(l.open_now() && l.may(None), "a que ele já tinha liberado");
    }

    /// O CLI não aceita, para um repositório, a marca da pasta que o guarda: só com ela, ele está fechado, o
    /// cartão abre de verdade, e aberto para um trabalho não serve a outro. Uma cópia fora do repositório
    /// vale o que vale a raiz dele, e tentar de novo confere a pasta em que o trabalho vai subir.
    #[test]
    fn the_mark_of_the_folder_above_releases_nothing() {
        crate::brain::tests::use_fake_claude();
        let mut l = lab("confianca-de-cima");
        let git = |at: &Path, args: &[&str]| {
            let id = ["-c", "user.name=x", "-c", "user.email=x@x"];
            let mut cmd = crate::platform::program("git");
            let ran = cmd.arg("-C").arg(at).args(id).args(args).output().unwrap();
            assert!(ran.status.success(), "{args:?}");
        };
        std::fs::remove_dir(l.repo.join(".git")).unwrap();
        git(&l.repo, &["init", "-q"]);
        git(&l.repo, &["commit", "-q", "--allow-empty", "-m", "x"]);
        let copy = l.cfg.data_dir.join("copia");
        git(&l.repo, &["worktree", "add", "-q", copy.to_str().unwrap()]);
        let may = |l: &Lab, dir: &Path| check(&l.cfg, &l.c, dir, None).is_ok();

        grant(&l.cfg, &l.cfg.data_dir).unwrap();
        assert!(trusted(&l.cfg, &l.cfg.claude_dir), "fora de um repositório");
        assert!(!trusted(&l.cfg, &l.repo) && !may(&l, &l.repo) && !may(&l, &copy));
        let card = l.approved(true);
        assert!(trusted(&l.cfg, &l.repo) && l.may(Some(card)));
        assert!(!may(&l, &l.repo) && !may(&l, &copy));
        l.job(1, Some(card), "pronto");
        assert!(!l.open_now());
        l.approved(false);
        assert!(may(&l, &l.repo) && may(&l, &copy) && may(&l, &l.repo.join(".claude")));

        // O nome passou a ser de outra pasta, aberta só para outro cartão.
        let mut s = l.job(2, None, tasks::ASKS);
        (s.cli, s.briefing) = (Some("1a2b3c4d".into()), Some("/nada/b.md".into()));
        s.pasta = Some(l.repo.display().to_string());
        let path = tasks::path(&l.cfg, &s.task.id);
        tasks::save(&path, &s).unwrap();
        let other = l.cfg.data_dir.join("outra");
        std::fs::create_dir_all(other.join(".git")).unwrap();
        l.cfg.repos[0].1 = other.clone();
        l.approved(true);
        let e = agents::retry(&l.cfg, &path).unwrap_err().to_string();
        assert!(e.contains("só para outro trabalho"), "{e}");
        assert!(!other.join("args-bg.txt").exists());
    }

    /// A pasta cujo `.git` é o de outra, por uma ligação ou pelo `commondir`: com a outra liberada de vez, a que se
    /// abrisse aqui só para um trabalho serviria a qualquer um. O leme não a abre.
    #[test]
    fn a_folder_with_the_git_of_another_is_never_opened() {
        let mut l = lab("confianca-git-ligacao");
        let git = l.repo.join(".git");
        let init = |dir: &Path| {
            let done = std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(dir)
                .status();
            assert!(done.unwrap().success());
        };
        init(&l.repo);
        let twin = l.cfg.data_dir.join("gemea");
        init(&twin);
        l.cfg.repos.push(("acme/gemea".into(), twin.clone()));
        assert!(eligible(&l.cfg, &l.repo) && eligible(&l.cfg, &twin));
        l.approved(false);
        let refused = |l: &Lab| {
            assert!(l.may(None) && !eligible(&l.cfg, &twin));
            for once in [true, false] {
                let e = l.open(&l.card_for(&twin, once)).unwrap_err().to_string();
                assert!(e.contains("não libera a pasta"), "{e}");
            }
            assert!(!trusted(&l.cfg, &twin) && opened(&l.c).unwrap().is_empty());
        };
        std::fs::write(twin.join(".git/commondir"), git.to_str().unwrap()).unwrap();
        refused(&l);
        #[cfg(unix)]
        {
            std::fs::remove_dir_all(twin.join(".git")).unwrap();
            std::os::unix::fs::symlink(&git, twin.join(".git")).unwrap();
            refused(&l);
        }
    }

    /// O que não deu para fechar na hora se fecha depois: o arquivo da conta ilegível, a conta trocada nas
    /// configurações e a ligação cujo destino saiu do ar. Na outra conta, nada muda.
    #[test]
    fn a_folder_that_could_not_be_closed_is_closed_later() {
        let mut l = lab("confianca-depois");
        let card = l.approved(true);
        l.job(1, Some(card), "pronto");
        let f = file(&l.cfg).unwrap();
        let good = std::fs::read_to_string(&f).unwrap();
        std::fs::write(&f, &good[..good.len() / 2]).unwrap();
        assert!(close_once(&l.cfg).is_err() && !l.may(None));
        std::fs::write(&f, good).unwrap();
        assert!(!l.open_now());

        // A outra conta, em que o operador a liberou de vez.
        let (a, b) = (l.cfg.claude_dir.clone(), l.cfg.data_dir.join("conta-b"));
        std::fs::create_dir_all(&b).unwrap();
        let card = l.approved(true);
        l.job(2, Some(card), "rodando");
        l.cfg.claude_dir = b.clone();
        grant(&l.cfg, &l.repo).unwrap();
        assert!(l.may(None));
        l.job(2, Some(card), "pronto");
        assert!(l.open_now(), "a da outra conta não é do leme fechar");
        l.cfg.claude_dir = a.clone();
        assert!(!trusted(&l.cfg, &l.repo));
        // Continuado na outra conta, o que ele abriu nesta se fecha.
        let card = l.approved(true);
        let mine = l.job(3, Some(card), "rodando");
        l.cfg.claude_dir = b;
        again(&l.cfg, &mine).unwrap();
        l.cfg.claude_dir = a;
        assert!(!trusted(&l.cfg, &l.repo));

        #[cfg(unix)]
        {
            let link = l.cfg.data_dir.join("atalho");
            std::os::unix::fs::symlink(&l.repo, &link).unwrap();
            l.cfg.repos[0].1 = link;
            let card = l.approved(true);
            assert!(!l.may(None), "pelo atalho");
            l.job(4, Some(card), "pronto");
            let away = l.cfg.data_dir.join("fora-do-ar");
            std::fs::rename(&l.repo, &away).unwrap();
            close_once(&l.cfg).unwrap();
            std::fs::rename(&away, &l.repo).unwrap();
            assert!(!trusted(&l.cfg, &l.repo));
        }
    }

    /// O que o operador liberou de vez o leme não fecha: nem o que ele liberou enquanto o leme esperava a
    /// trava para fechar, nem o que ele aceitou no `claude` depois de um «só desta vez» que não abriu.
    #[test]
    fn a_folder_released_for_good_stays_open() {
        let l = lab("confianca-de-vez");
        let card = l.approved(true);
        l.job(1, Some(card), "pronto");
        // Os dois já decidiram e esperam a trava: o que chegar primeiro não estraga o outro.
        let good = l.card(false);
        std::fs::create_dir(l.lock()).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| close_once(&l.cfg).unwrap());
            scope.spawn(|| open(&l.cfg, &db::open(&l.cfg.db_path()).unwrap(), &good).unwrap());
            std::thread::sleep(Duration::from_millis(200));
            std::fs::remove_dir(l.lock()).unwrap();
        });
        assert!(l.open_now() && l.may(None));

        let l = lab("confianca-a-mao");
        std::fs::create_dir(l.lock()).unwrap();
        assert!(l.open(&l.card(true)).is_err());
        std::fs::remove_dir(l.lock()).unwrap();
        grant(&l.cfg, &l.repo).unwrap();
        assert!(l.may(None) && opened(&l.c).unwrap().is_empty());
        // E com a trava na mão, mas o arquivo ilegível: nada se abriu, e nada ficou registrado.
        let f = file(&l.cfg).unwrap();
        std::fs::write(&f, "{\"projects\": 3}").unwrap();
        assert!(l.open(&l.card(true)).is_err());
        assert!(opened(&l.c).unwrap().is_empty());
    }
}
