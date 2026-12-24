//! O primeiro uso: as pastas de trabalho que o leme acha para a pessoa marcar o que ele pode ler. Antes de
//! ela escolher, ele só lista os lugares óbvios (`PLACES`), um nível, e olha se cada pasta tem um `.git` e
//! quando ele mudou: nenhum arquivo é aberto. A tela diz onde ele olhou (`looked`). O que ela marca vira o
//! `repos.toml` (um repositório) ou uma pasta das configurações (o resto).

use crate::config::{Config, expand};
use crate::{Res, db, platform, settings, time};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Onde se costuma guardar código, dentro da pasta pessoal.
const PLACES: [&str; 27] = [
    "Documents/GitHub",
    "Documents/Github",
    "Documents/github",
    "Documents",
    "Documentos",
    "OneDrive/Documents/GitHub",
    "OneDrive/Documents/Github",
    "OneDrive/Documents/github",
    "OneDrive/Documents",
    "OneDrive/Documentos",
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
pub fn home() -> Res<PathBuf> {
    std::env::var_os("LEME_CASA")
        .map(PathBuf::from)
        .or_else(platform::home_dir)
        .ok_or_else(|| "não achei a pasta pessoal".into())
}

/// Já houve uma conversa ou uma mensagem.
fn said(c: &Connection) -> Res<bool> {
    let any = "SELECT EXISTS(SELECT 1 FROM brain) OR EXISTS(SELECT 1 FROM request)";
    Ok(c.query_row(any, [], |r| r.get(0))?)
}

/// O primeiro uso: nenhuma pasta configurada, e nenhuma conversa nem mensagem ainda.
fn fresh(cfg: &Config, c: &Connection) -> Res<bool> {
    Ok(cfg.repos.is_empty() && settings::load(&cfg.conf_dir).folders.is_empty() && !said(c)?)
}

/// O que oferecer, se é o primeiro uso.
pub fn welcome(cfg: &Config, c: &Connection) -> Res<Option<First>> {
    let home = fresh(cfg, c)?.then(|| home().ok()).flatten();
    Ok(home.map(|h| find(&h, time::now_ms())))
}

/// Espera a pessoa escolher as pastas, ou seguir sem elas e mandar uma mensagem. Até lá, as conversas antigas
/// não se leem: sem saber quais são os repositórios, cada arquivo citado nelas ficaria na memória com o caminho
/// inteiro, e ninguém o acharia depois pelo do repositório. Uma pasta que entra nas configurações durante a
/// espera não a acaba: o leme só conhece as pastas quando sobe de novo.
pub fn wait(cfg: &Config, quit: &AtomicBool) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    if fresh(cfg, &c)? {
        while !quit.load(Ordering::SeqCst) && !said(&c)? {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    Ok(())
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
            // Uma ligação aqui dentro levaria para fora do nível que a tela diz.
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
    if let Ok(rest) = dir.strip_prefix(home) {
        return format!("~/{}", rest.display()).replace('\\', "/");
    }
    #[cfg(windows)]
    if let (Ok(real_dir), Ok(real_home)) = (std::fs::canonicalize(dir), std::fs::canonicalize(home))
        && let Ok(rest) = real_dir.strip_prefix(&real_home)
    {
        return format!("~/{}", rest.display()).replace('\\', "/");
    }
    dir.display().to_string()
}

/// A pasta que a pessoa quer que o leme leia. A pessoal, ou uma acima dela, abriria tudo o que ela tem; uma
/// escondida dentro dela é de configuração, e guarda chaves de outros programas.
fn chosen(folder: &str, home: &Path) -> Res<PathBuf> {
    let dir = expand(folder, home);
    let real = std::fs::canonicalize(&dir)
        .ok()
        .filter(|d| dir.is_absolute() && d.is_dir())
        .ok_or_else(|| format!("não achei a pasta {folder}"))?;
    let home = std::fs::canonicalize(home)?;
    if home.starts_with(&real) {
        return Err(format!(
            "{folder} abriria tudo o que você tem: escolha uma pasta de trabalho dentro dela"
        )
        .into());
    }
    let hidden = |d: &Path| {
        let first = d.components().next();
        first.is_some_and(|c| {
            let c = c.as_os_str().to_string_lossy();
            c.starts_with('.') || cfg!(windows) && c.eq_ignore_ascii_case("AppData")
        })
    };
    if real.strip_prefix(&home).is_ok_and(hidden) {
        return Err(format!("{folder} guarda configurações de programas, e não trabalho").into());
    }
    Ok(dir)
}

/// «Escolher outra»: a pasta entra na lista, marcada.
pub fn pick(first: &mut First, folder: &str) -> Res<()> {
    let home = home()?;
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

/// O nome curto, por que um repositório também se acha (`agents::launch_args`).
fn short(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// «Começar»: grava as pastas marcadas, que são da lista. O leme as lê ao subir de novo.
pub fn start(cfg: &Config, home: &Path, first: &First, folders: &[String]) -> Res<()> {
    let (mut found, mut other) = (Vec::new(), Vec::new());
    for f in &first.folders {
        if !folders.contains(&f.path) {
            continue;
        }
        let dir = chosen(&f.path, home)?;
        match dir.join(".git").is_dir() {
            true => found.push((remote(&dir), dir)),
            false => other.push(dir.display().to_string()),
        }
    }
    let mut repos = BTreeMap::new();
    let mut unnamed = Vec::new();
    for (name, dir) in found {
        match name.filter(|n| !repos.contains_key(n)) {
            Some(name) => drop(repos.insert(name, dir.display().to_string())),
            None => unnamed.push(dir),
        }
    }
    // Sem o nome do GitHub, ou o segundo clone do mesmo repositório: o nome da pasta, que não pode ser também
    // o nome curto de outro, senão um dos dois não se acharia.
    for dir in unnamed {
        let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
        let taken = |key: &str| repos.keys().any(|k| short(k) == key);
        let key = (1..)
            .map(|n| match n {
                1 => name.to_string(),
                n => format!("{name}-{n}"),
            })
            .find(|key| !taken(key))
            .unwrap_or_default();
        repos.insert(key, dir.display().to_string());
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
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    // Sem o usuário e a senha, que vêm antes, nem a porta. Um GitHub da empresa é outro servidor.
    let host = host.rsplit('@').next()?.split(':').next()?;
    let alias = host.starts_with("github.com-");
    if !alias && !["github.com", "www.github.com", "ssh.github.com"].contains(&host) {
        return None;
    }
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
            ("ssh://git@ssh.github.com:443/acme/e.git", Some("acme/e")),
            ("https://git.acme.dev/acme/d.git", None),
            ("git@github.acme.dev:acme/d.git", None),
            ("https://github.com.acme.dev/acme/d.git", None),
            ("https://acme.dev/github.com/acme/d.git", None),
            ("https://github.com/acme/../d", None),
        ]
        .into_iter()
        .enumerate()
        {
            let dir = format!("dev/r{n}");
            git(&dir, &format!("[remote \"origin\"]\n\turl = {url}\n[x]\n"));
            assert_eq!(remote(&home.join(dir)).as_deref(), name, "{url}");
        }

        // Só o que a lista oferece. O segundo clone de um repositório, e a pasta com o nome curto de outro,
        // ficam com um nome que se acha.
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        for dir in ["dev/loja", "dev/a", "Documents/loja"] {
            git(
                dir,
                "[remote \"origin\"]\n\turl = git@github.com:acme/loja\n",
            );
        }
        git("dev/b", "");
        let at = |dir: &str| home.join(dir).display().to_string();
        let offered = |dirs: &[&str]| First {
            folders: (dirs.iter())
                .map(|d| Found {
                    path: at(d),
                    name: String::new(),
                    at: None,
                    on: true,
                })
                .collect(),
            looked: vec![],
        };
        let list = offered(&["dev/b", "Documents/loja", "dev/loja", "dev/a", "dev/r1"]);
        assert!(start(&cfg, &home, &list, &["/etc".into()]).is_err());
        let all: Vec<String> = list.folders.iter().map(|f| f.path.clone()).collect();
        start(&cfg, &home, &list, &all).unwrap();
        let text = std::fs::read_to_string(cfg.conf_dir.join("repos.toml")).unwrap();
        let repos: BTreeMap<String, String> = toml::from_str(&text).unwrap();
        let want = [
            ("a", "dev/a"),
            ("acme/b", "dev/r1"),
            ("acme/loja", "Documents/loja"),
            ("b-2", "dev/b"),
            ("loja-2", "dev/loja"),
        ];
        assert_eq!(repos, want.map(|(k, d)| (k.to_string(), at(d))).into());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Quem já mandou uma mensagem não está mais no primeiro uso, mesmo sem a resposta.
    #[test]
    fn a_message_ends_the_first_use() {
        let mut cfg = config("primeiro-uso-mensagem");
        cfg.repos.clear();
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        assert!(welcome(&cfg, &c).unwrap().is_some());
        c.execute(SAID, []).unwrap();
        assert!(welcome(&cfg, &c).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    const SAID: &str = "INSERT INTO request(id, ws, text, images, deep, at, core)
        VALUES('a','geral','oi','[]',0,1,1)";

    /// As conversas antigas esperam a escolha: nem uma pasta posta nas configurações as solta, porque os
    /// repositórios ainda não se conhecem. Uma mensagem, sim: a pessoa seguiu sem escolher.
    #[test]
    fn past_conversations_wait_for_the_choice() {
        let mut cfg = config("primeiro-uso-espera");
        cfg.repos.clear();
        cfg.claude_dir = cfg.data_dir.join("claude");
        cfg.ensure_data_dir().unwrap();
        let old = cfg.claude_dir.join("projects/-src-loja");
        std::fs::create_dir_all(&old).unwrap();
        let path = old.join("s1.jsonl");
        let line = |kind: &str, text: &str| {
            serde_json::json!({"type": kind, "uuid": kind, "sessionId": "s1", "cwd": "/src/loja",
                "timestamp": "2026-05-01T12:00:00Z",
                "message": {"role": kind, "content": [{"type": "text", "text": text}]}})
        };
        let text = format!(
            "{}\n{}\n",
            line("user", "revisa o frete da loja"),
            line("assistant", "o frete está certo")
        );
        std::fs::write(&path, text).unwrap();
        let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(day_ago).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let read = || c.query_row("SELECT count(*) FROM round", [], |r| r.get::<_, i64>(0));
        let quit = AtomicBool::new(false);
        let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let (early, late) = std::thread::scope(|s| {
            s.spawn(|| crate::chat::watcher(&cfg, &quit));
            // Um erro aqui dentro não pode deixar o vigia rodando: a prova esperaria por ele para sempre.
            let seen = || -> Res<(i64, i64)> {
                pause(800);
                let mut set = settings::load(&cfg.conf_dir);
                set.folders.push("/src/notas".into());
                settings::save(&cfg.conf_dir, set)?;
                pause(1200);
                let early = read()?;
                c.execute(SAID, [])?;
                for _ in 0..100 {
                    if read()? > 0 {
                        break;
                    }
                    pause(100);
                }
                Ok((early, read()?))
            };
            let seen = seen();
            quit.store(true, Ordering::SeqCst);
            seen.unwrap()
        });
        assert_eq!(early, 0, "leu antes da escolha");
        assert!(late > 0, "não leu depois da mensagem");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn onedrive_documents_and_drive_letter_casing_still_show_under_home() {
        let cfg = config("primeiro-uso-onedrive");
        cfg.ensure_data_dir().unwrap();
        let home = cfg.data_dir.join("Casa");
        let repo = home.join("OneDrive/Documents/GitHub/loja");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();

        let found = find(&home, time::now_ms());
        assert!(
            found
                .looked
                .contains(&"~/OneDrive/Documents/GitHub".to_string()),
            "{:?}",
            found.looked
        );
        assert!(
            found
                .folders
                .iter()
                .any(|f| f.path == "~/OneDrive/Documents/GitHub/loja"),
            "{:?}",
            found.folders
        );

        #[cfg(windows)]
        {
            let alt_home = PathBuf::from(home.to_string_lossy().to_lowercase());
            assert!(repo.strip_prefix(&alt_home).is_err());
            assert_eq!(shown(&repo, &alt_home), "~/OneDrive/Documents/GitHub/loja");
            let verbatim_repo = std::fs::canonicalize(&repo).unwrap();
            assert!(verbatim_repo.strip_prefix(&home).is_err());
            assert_eq!(
                shown(&verbatim_repo, &home),
                "~/OneDrive/Documents/GitHub/loja"
            );
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
