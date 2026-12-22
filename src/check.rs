//! Conferência na fonte: selos de `gh` e `git` para as entidades de um trecho lembrado.
//! Mergeado nunca é dito como em produção.

use crate::time;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(600);
const TIMEOUT: Duration = Duration::from_secs(8);
/// No máximo tantos selos por resposta: cada `gh` custa ~0,35 s, e correm em paralelo.
pub const MAX: usize = 8;

type Cache = Mutex<HashMap<String, (Instant, Option<String>)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Roda um dos programas permitidos (`gh`, `git`) com prazo; `None` se falhar ou demorar. O `gh`
/// é o de `LEME_GH` nos testes e no demo, como em `merge.rs`.
pub fn run(prog: &str, args: &[&str]) -> Option<String> {
    let prog = match prog {
        "gh" => std::env::var("LEME_GH").unwrap_or_else(|_| prog.into()),
        _ => prog.into(),
    };
    output(crate::git::guard(&mut crate::platform::program(&prog)).args(args))
}

/// A saída de um comando curto, com prazo; `None` se falhar ou demorar. Ela é lida enquanto ele roda,
/// para uma resposta maior que o pipe não travá-lo.
pub fn output(cmd: &mut Command) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut out).map(|_| out)
    });
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(st) if st.success() => break,
            Some(_) => return None,
            None if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    }
    Some(reader.join().ok()?.ok()?.trim().to_string())
}

/// A pasta git da sessão; se era um worktree que já foi removido, a raiz do repositório.
fn repo_dir(project: &str) -> Option<PathBuf> {
    let p = Path::new(project);
    if p.join(".git").exists() {
        return Some(p.to_path_buf());
    }
    let norm = project.replace('\\', "/");
    let root = norm.split_once("/.claude/worktrees/")?.0;
    Path::new(root)
        .join(".git")
        .exists()
        .then(|| PathBuf::from(root))
}

/// O selo de uma entidade citada numa rodada de `at` (ms), ou `None` se não há o que conferir.
fn seal(entity: &str, project: &str, at: i64, tz: i64) -> Option<String> {
    let (kind, val) = entity.split_once(':')?;
    match kind {
        "pr" => {
            let (repo, num) = val.split_once('#')?;
            let v: serde_json::Value = serde_json::from_str(&run(
                "gh",
                &["pr", "view", num, "-R", repo, "--json", "state,mergedAt"],
            )?)
            .ok()?;
            Some(match v["state"].as_str()? {
                "MERGED" => {
                    let at = v["mergedAt"].as_str().and_then(time::parse_iso_ms);
                    format!(
                        "mergeado ✓ {}",
                        at.map(|a| time::date(a, tz)).unwrap_or_default()
                    )
                }
                "OPEN" => "aberto".into(),
                _ => "fechado sem merge".into(),
            })
        }
        "commit" | "arquivo" => {
            let dir = repo_dir(project)?;
            let d = dir.to_str()?;
            if kind == "commit" {
                run(
                    "git",
                    &["-C", d, "cat-file", "-e", &format!("{val}^{{commit}}")],
                )?;
                let main = run(
                    "git",
                    &["-C", d, "rev-parse", "--abbrev-ref", "origin/HEAD"],
                )
                .unwrap_or_else(|| "origin/main".into());
                let inside =
                    run("git", &["-C", d, "merge-base", "--is-ancestor", val, &main]).is_some();
                let branch = main.trim_start_matches("origin/");
                Some(if inside {
                    format!("na {branch} ✓")
                } else {
                    format!("fora da {branch}")
                })
            } else {
                let ct: i64 = run("git", &["-C", d, "log", "-1", "--format=%ct", "--", val])?
                    .parse()
                    .ok()?;
                Some(if ct * 1000 > at {
                    format!("⚠ arquivo mudou em {}", time::date(ct * 1000, tz))
                } else {
                    "arquivo igual desde então ✓".into()
                })
            }
        }
        _ => None,
    }
}

/// Selos das entidades que dão para conferir, em paralelo, com cache de 10 min.
pub fn seals(entities: &[&str], project: &str, at: i64, tz: i64) -> Vec<(String, String)> {
    let wanted: Vec<&str> = entities
        .iter()
        .copied()
        .filter(|e| e.starts_with("pr:") || e.starts_with("commit:") || e.starts_with("arquivo:"))
        .take(MAX)
        .collect();
    let found: Vec<Option<String>> = std::thread::scope(|s| {
        let hs: Vec<_> = wanted
            .iter()
            .map(|e| {
                s.spawn(move || {
                    let key = format!(
                        "{e}|{project}|{}",
                        if e.starts_with("arquivo:") { at } else { 0 }
                    );
                    if let Some((t, v)) = cache().lock().ok()?.get(&key)
                        && t.elapsed() < TTL
                    {
                        return v.clone();
                    }
                    let v = seal(e, project, at, tz);
                    cache()
                        .lock()
                        .ok()?
                        .insert(key, (Instant::now(), v.clone()));
                    v
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    wanted
        .into_iter()
        .zip(found)
        .filter_map(|(e, s)| Some((e.to_string(), s?)))
        .collect()
}
