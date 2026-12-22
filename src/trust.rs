//! A confiança de pasta do Claude Code. O CLI recusa o `--bg` numa pasta em que ninguém respondeu à
//! pergunta de confiança, e não há comando nem flag para responder por fora (conferido no `--help` do
//! 2.1.355): o que o CLI lê é `projects.<pasta>.hasTrustDialogAccepted` no `.claude.json` da conta.
//! O leme escreve só essa chave, só para a pasta de um repositório do `repos.toml` e só depois do Enter
//! no cartão que explica o que liberar quer dizer (`.claude/rules/seguranca.md`).
//!
//! A escrita convive com um `claude` aberto pela mesma trava que o CLI usa (a pasta
//! `.claude.json.lock`, medida com `strace`) e troca o arquivo de uma vez. Os bytes do resto do
//! arquivo ficam como estavam: só o valor daquela chave muda.

use crate::Res;
use crate::config::Config;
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
    let Some(text) = file(cfg).and_then(|f| std::fs::read_to_string(f).ok()) else {
        return false;
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    real.ancestors()
        .any(|d| v["projects"][name(d)][KEY] == true)
}

/// Libera a pasta. Sem efeito se ela já está liberada.
pub fn grant(cfg: &Config, dir: &Path) -> Res<()> {
    if trusted(cfg, dir) {
        return Ok(());
    }
    if !eligible(cfg, dir) {
        return Err(format!("o leme não libera a pasta {}", dir.display()).into());
    }
    let file = file(cfg).ok_or("não achei a pasta pessoal")?;
    let _lock = Lock::take(&file)?;
    // Relido com a trava: o que um `claude` aberto gravou até agora fica.
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}".into(),
        Err(e) => return Err(format!("não li {}: {e}", file.display()).into()),
    };
    let new = set_trust(&text, &name(dir))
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

/// O texto com `projects.<dir>.hasTrustDialogAccepted = true` e o resto igual, byte a byte. `None`
/// quando o arquivo não tem a forma esperada: melhor não mexer.
fn set_trust(text: &str, dir: &str) -> Option<String> {
    // Põe `entry` no começo do objeto que abre em `at`; `empty`: sem vírgula depois.
    let insert = |at: usize, entry: String, empty: bool| {
        let comma = if empty { "" } else { "," };
        format!("{}{entry}{comma}{}", &text[..=at], &text[at + 1..])
    };
    let key = serde_json::to_string(dir).ok()?;
    let top: Object = serde_json::from_str(text).ok()?;
    let Some(projects) = top.get("projects").map(|r| r.get()) else {
        let at = text.find('{')?;
        let entry = format!("\n  \"projects\": {{{key}: {{\"{KEY}\": true}}}}");
        return Some(insert(at, entry, top.is_empty()));
    };
    let all: Object = serde_json::from_str(projects).ok()?;
    let Some(one) = all.get(dir).map(|r| r.get()) else {
        let entry = format!("\n    {key}: {{\"{KEY}\": true}}");
        return Some(insert(offset(text, projects), entry, all.is_empty()));
    };
    let fields: Object = serde_json::from_str(one).ok()?;
    match fields.get(KEY).map(|r| r.get()) {
        Some(old) => {
            let at = offset(text, old);
            Some(format!("{}true{}", &text[..at], &text[at + old.len()..]))
        }
        None => {
            let entry = format!("\n      \"{KEY}\": true");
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
            let after = set_trust(before, "/x").unwrap();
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
        assert_eq!(set_trust("[]", "/x"), None);
        assert_eq!(set_trust("{\"projects\": 3}", "/x"), None);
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
}
