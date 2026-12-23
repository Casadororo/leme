//! O primeiro uso: as pastas de trabalho que o leme acha para a pessoa marcar o que ele pode ler. Antes de
//! ela escolher, ele só lista os lugares óbvios (`PLACES`), um nível, e olha se cada pasta tem um `.git` e
//! quando ele mudou: nenhum arquivo é aberto. A tela diz onde ele olhou (`looked`). O que ela marca vira o
//! `repos.toml` (um repositório) ou uma pasta das configurações (o resto).

use crate::config::{Config, expand};
use crate::{Res, platform, settings, time};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Onde se costuma guardar código, dentro da pasta pessoal.
const PLACES: [&str; 22] = [
    "Documents/GitHub",
    "Documents/Github",
    "Documents/github",
    "Documents",
    "Documentos",
    "GitHub",
    "Github",
    "github",
    "source/repos",
    "repos",
    "git",
    "src",
    "code",
    "Code",
    "dev",
    "Dev",
    "projects",
    "Projects",
    "projetos",
    "Projetos",
    "Developer",
    "workspace",
];
/// Mexida há menos que isto, a pasta já vem marcada.
const RECENT: i64 = 30 * time::DAY_MS;

/// Uma pasta de trabalho que a tela oferece.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Found {
    /// Como a pessoa a lê, e como ela volta em `In::Start` (`~/dev/loja`).
    pub path: String,
    pub name: String,
    /// Quando o git dela mudou pela última vez; sem valor na que a pessoa escolheu à mão.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub at: Option<i64>,
    /// Já vem marcada.
    pub on: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct First {
    /// Na ordem da tela: as que a pessoa escolheu à mão, e as achadas, a mexida mais recente primeiro.
    pub folders: Vec<Found>,
    /// Os lugares em que o leme olhou.
    pub looked: Vec<String>,
}

/// A pasta pessoal; no demo do primeiro uso, a de mentira.
fn home() -> Option<PathBuf> {
    std::env::var_os("LEME_CASA")
        .map(PathBuf::from)
        .or_else(platform::home_dir)
}

/// O que oferecer, se é o primeiro uso: nenhuma pasta configurada e nenhuma conversa ainda.
pub fn welcome(cfg: &Config, c: &Connection) -> Option<First> {
    let fresh = cfg.repos.is_empty()
        && settings::load(&cfg.conf_dir).folders.is_empty()
        && c.query_row("SELECT count(*) FROM brain", [], |r| r.get(0))
            .is_ok_and(|n: i64| n == 0);
    fresh.then(home)?.map(|h| find(&h, time::now_ms()))
}

fn find(home: &Path, now: i64) -> First {
    let mut first = First::default();
    let mut seen = Vec::new();
    for place in PLACES {
        let dir = home.join(place);
        // Num disco que não diferencia maiúsculas, `Dev` e `dev` são a mesma.
        let Ok(real) = std::fs::canonicalize(&dir) else {
            continue;
        };
        let Ok(inside) = std::fs::read_dir(&dir) else {
            continue;
        };
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        first.looked.push(shown(&dir, home));
        for e in inside.flatten() {
            // Uma ligação levaria para fora do nível que a tela diz.
            if !e.file_type().is_ok_and(|t| t.is_dir()) || !e.path().join(".git").is_dir() {
                continue;
            }
            let at = touched(&e.path());
            first.folders.push(Found {
                path: shown(&e.path(), home),
                name: e.file_name().to_string_lossy().into_owned(),
                at,
                on: at.is_some_and(|at| now - at < RECENT),
            });
        }
    }
    (first.folders).sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    first
}

/// Quando o git da pasta mudou, pela data dos arquivos dele, sem abrir nenhum.
fn touched(dir: &Path) -> Option<i64> {
    let at = |f: &str| {
        let t = std::fs::metadata(dir.join(".git").join(f)).ok()?.modified();
        let since = t.ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_millis()).ok()
    };
    at("index").or_else(|| at("HEAD"))
}

fn shown(dir: &Path, home: &Path) -> String {
    match dir.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()).replace('\\', "/"),
        Err(_) => dir.display().to_string(),
    }
}

/// A pasta que a pessoa quer que o leme leia. A pessoal, ou uma acima dela, abriria tudo o que ela tem; uma
/// escondida dentro dela é de configuração, e guarda chaves de outros programas.
fn chosen(folder: &str, home: &Path) -> Res<PathBuf> {
    let dir = expand(folder, home);
    let real = std::fs::canonicalize(&dir)
        .ok()
        .filter(|d| dir.is_absolute() && d.is_dir())
        .ok_or_else(|| format!("não achei a pasta {folder}"))?;
    for h in [Some(home.to_path_buf()), platform::home_dir()] {
        let Some(h) = h.and_then(|h| std::fs::canonicalize(h).ok()) else {
            continue;
        };
        if h.starts_with(&real) {
            return Err(format!(
                "{folder} abriria tudo o que você tem: escolha uma pasta de trabalho dentro dela"
            )
            .into());
        }
        let hidden = |d: &Path| {
            let first = d.components().next();
            first.is_some_and(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        };
        if real.strip_prefix(&h).is_ok_and(hidden) {
            return Err(
                format!("{folder} guarda configurações de programas, e não trabalho").into(),
            );
        }
    }
    Ok(dir)
}

/// «Escolher outra»: a pasta entra na lista, marcada.
pub fn pick(first: &mut First, folder: &str) -> Res<()> {
    let home = home().ok_or("não achei a pasta pessoal")?;
    let dir = chosen(folder, &home)?;
    let path = shown(&dir, &home);
    match first.folders.iter_mut().find(|f| f.path == path) {
        Some(f) => f.on = true,
        None => first.folders.insert(
            0,
            Found {
                name: dir
                    .file_name()
                    .unwrap_or(dir.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
                at: None,
                on: true,
                path,
            },
        ),
    }
    Ok(())
}

/// «Começar»: grava as pastas marcadas. O leme as lê ao subir de novo.
pub fn start(cfg: &Config, folders: &[String]) -> Res<()> {
    let home = home().ok_or("não achei a pasta pessoal")?;
    let (mut repos, mut other): (BTreeMap<String, String>, Vec<String>) = Default::default();
    for f in folders {
        let dir = chosen(f, &home)?;
        let text = dir.display().to_string();
        if !dir.join(".git").is_dir() {
            other.push(text);
            continue;
        }
        if repos.values().any(|r| *r == text) {
            continue;
        }
        let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
        // Dois clones do mesmo repositório: o segundo fica com o nome da pasta.
        let mut key = remote(&dir)
            .filter(|k| !repos.contains_key(k))
            .unwrap_or_else(|| name.clone().into_owned());
        while repos.contains_key(&key) {
            key += "-2";
        }
        repos.insert(key, text);
    }
    if repos.is_empty() && other.is_empty() {
        return Err("marque ao menos uma pasta".into());
    }
    std::fs::create_dir_all(&cfg.conf_dir)?;
    if !other.is_empty() {
        let mut set = settings::load(&cfg.conf_dir);
        set.folders.extend(other);
        settings::save(&cfg.conf_dir, set)?;
    }
    if !repos.is_empty() {
        let file = cfg.conf_dir.join("repos.toml");
        // O que já houver no arquivo (um comentário) fica, depois das pastas.
        let old = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("não li {}: {e}", file.display()).into()),
        };
        platform::replace(&file, &(toml::to_string(&repos)? + &old), true)?;
    }
    Ok(())
}

/// O `dono/nome` do GitHub no `origin` da pasta escolhida. Só o nome: o endereço pode levar uma credencial.
fn remote(dir: &Path) -> Option<String> {
    let file = dir.join(".git/config");
    let text = std::fs::metadata(&file)
        .is_ok_and(|m| m.is_file())
        .then(|| std::fs::read_to_string(&file).ok())??;
    let origin = text.split_once("[remote \"origin\"]")?.1;
    let url = (origin.split("\n[").next()?.lines())
        .find_map(|l| l.trim().strip_prefix("url")?.trim_start().strip_prefix('='))?
        .trim();
    // `https://github.com/dono/nome.git`, `git@github.com:dono/nome`, `git@github.com-trabalho:dono/nome`.
    let path = url.split_once("github.com")?.1.split_once([':', '/'])?.1;
    let path = path.trim_end_matches('/');
    let (owner, name) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
    let plain = |s: &str| {
        let ok = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        !s.is_empty() && !s.starts_with('.') && s.chars().all(ok)
    };
    (plain(owner) && plain(name)).then(|| format!("{owner}/{name}"))
}

/// A pasta pessoal do demo: dois repositórios num lugar óbvio, um esquecido há meses e um fora deles, que o
/// «Escolher outra» devolve.
pub fn demo_home(home: &Path) -> Res<()> {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(240 * 86_400);
    for (dir, repo, late) in [
        ("Documents/GitHub/loja", "acme/loja", false),
        ("Documents/GitHub/fretes", "acme/fretes", false),
        ("dev/etiquetas", "acme/etiquetas", true),
        ("acme/atendimento", "acme/atendimento", false),
    ] {
        let git = home.join(dir).join(".git");
        if git.exists() {
            continue;
        }
        for d in ["objects", "refs"] {
            std::fs::create_dir_all(git.join(d))?;
        }
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
        std::fs::write(
            git.join("config"),
            format!(
                "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = https://github.com/{repo}.git\n"
            ),
        )?;
        if late {
            (std::fs::File::options()
                .write(true)
                .open(git.join("HEAD"))?)
            .set_modified(old)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    #[test]
    fn the_first_use_looks_one_level_and_keeps_only_what_was_chosen() {
        let mut cfg = config("primeiro-uso");
        cfg.repos.clear();
        cfg.ensure_data_dir().unwrap();
        let home = cfg.data_dir.join("casa");
        demo_home(&home).unwrap();
        let git = |dir: &str, config: &str| {
            std::fs::create_dir_all(home.join(dir).join(".git")).unwrap();
            std::fs::write(home.join(dir).join(".git/HEAD"), "x").unwrap();
            std::fs::write(home.join(dir).join(".git/config"), config).unwrap();
        };
        // Um nível só: nem o de dentro de um repositório, nem a pasta sem git.
        git("Documents/GitHub/loja/dentro", "");
        std::fs::create_dir_all(home.join("dev/notas")).unwrap();
        std::fs::create_dir_all(home.join(".config/gh")).unwrap();
        let now = time::now_ms();
        let first = find(&home, now);
        assert_eq!(first.looked, ["~/Documents/GitHub", "~/Documents", "~/dev"]);
        let mut got: Vec<(&str, bool)> = (first.folders.iter())
            .map(|f| (f.path.as_str(), f.on))
            .collect();
        assert_eq!(got.pop(), Some(("~/dev/etiquetas", false)), "a esquecida");
        got.sort_unstable();
        assert_eq!(
            got,
            [
                ("~/Documents/GitHub/fretes", true),
                ("~/Documents/GitHub/loja", true)
            ]
        );

        for bad in ["~", "/", "~/.config", "~/.config/gh", "~/sumiu", "dev"] {
            assert!(chosen(bad, &home).is_err(), "{bad}");
        }
        assert!(chosen("~/dev/notas", &home).is_ok());

        // O nome do repositório, sem o endereço, que pode levar a credencial.
        for (n, (url, name)) in [
            ("https://x:senha@github.com/acme/a.git", Some("acme/a")),
            ("git@github.com:acme/b", Some("acme/b")),
            ("git@github.com-trabalho:acme/c.git", Some("acme/c")),
            ("https://git.acme.dev/acme/d.git", None),
            ("https://github.com/acme/../d", None),
        ]
        .into_iter()
        .enumerate()
        {
            let dir = format!("dev/r{n}");
            git(&dir, &format!("[remote \"origin\"]\n\turl = {url}\n[x]\n"));
            assert_eq!(remote(&home.join(dir)).as_deref(), name, "{url}");
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
