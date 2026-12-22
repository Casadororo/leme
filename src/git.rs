//! O `git` que lê pasta que pode ter vindo de outra pessoa: um PR ou uma dependência podem trazer um
//! repositório dentro do repositório, e o config dele manda o `git` executar programas. As duas
//! camadas valem para os dois backends:
//!
//! - [`guard`], no ambiente: recusa o repositório nu achado pelo caminho e desliga o que o config
//!   executaria com nome fixo. Vai em todo `git` do leme e no `claude` do cérebro e dos trabalhadores.
//! - [`check`], antes de o comando do modelo rodar: um repositório que não é o de uma pasta do
//!   operador não pode ter no config nada que execute um programa.
//!
//! O submódulo é mais um repositório, com o config dele, também dentro de um clone do operador: o
//! `git` não entra nele ([`STAY_OUT`]).

use crate::worker::inside;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const CONFIG: &[(&str, &str)] = &[
    ("safe.bareRepository", "explicit"),
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("log.showSignature", "false"),
    ("diff.ignoreSubmodules", "dirty"),
    ("diff.submodule", "short"),
    ("submodule.recurse", "false"),
];
/// A opção que todo `git diff` leva num repositório com submódulo. O [`guard`] não basta: o `ignore`
/// do `.gitmodules`, que vem com o repositório, vence o config, e só a linha de comando vence os dois.
/// O submódulo que mudou de commit continua aparecendo.
pub const STAY_OUT: &str = "--ignore-submodules=dirty";
const ENV: &[(&str, &str)] = &[
    // Sem `ext::` e os outros transportes que são um comando.
    ("GIT_ALLOW_PROTOCOL", "https:ssh:file:git"),
    // Sem gravar o índice, nenhum hook roda numa leitura.
    ("GIT_OPTIONAL_LOCKS", "0"),
];
/// O que o próprio `git` usa para passar o `-c` adiante. O `GIT_CONFIG_COUNT` não serve: a conta pode
/// já ter o dela, e o `env` das configurações do Claude Code vence o ambiente que o leme passa.
const PARAMS: &str = "GIT_CONFIG_PARAMETERS";

/// O fim do nome das chaves de config que executam um programa numa leitura.
const RUNS: &[&str] = &[
    "alternaterefscommand",
    "askpass",
    "clean",
    "command",
    "defaultkeycommand",
    "external",
    "gitproxy",
    "helper",
    "process",
    "program",
    "smudge",
    "sshcommand",
    "textconv",
    "uploadpack",
    "vcs",
];

fn params() -> String {
    let quoted: Vec<String> = CONFIG.iter().map(|(k, v)| format!("'{k}={v}'")).collect();
    quoted.join(" ")
}

/// Protege todo `git` que este processo, ou um filho dele, rodar.
pub fn guard(cmd: &mut Command) -> &mut Command {
    let ours = params();
    let all = match std::env::var(PARAMS) {
        Ok(v) if v.ends_with(&ours) => v,
        Ok(v) if !v.trim().is_empty() => format!("{v} {ours}"),
        _ => ours,
    };
    cmd.env(PARAMS, all).envs(ENV.iter().copied())
}

/// Tira o que o [`guard`] pôs: um trabalho, uma análise e um comando do operador rodam o `git` como
/// ele o configurou (os hooks do commit, os repositórios nus de um gerenciador de pacotes).
pub fn unguard(cmd: &mut Command) -> &mut Command {
    let now = std::env::var(PARAMS).unwrap_or_default();
    let Some(before) = now.strip_suffix(&params()).map(str::trim) else {
        return cmd;
    };
    for (k, _) in ENV {
        cmd.env_remove(k);
    }
    match before.is_empty() {
        true => cmd.env_remove(PARAMS),
        false => cmd.env(PARAMS, before),
    }
}

/// O `git` do leme, protegido.
pub fn git() -> Command {
    let mut cmd = crate::platform::program("git");
    guard(&mut cmd);
    cmd
}

fn ask(dir: &str, args: &[&str]) -> Option<String> {
    let out = git().args(["-C", dir]).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// O repositório de uma pasta, se ela está numa árvore de trabalho.
struct Repo {
    /// A pasta do git.
    own: PathBuf,
    /// A do clone, num worktree; senão, a mesma.
    common: PathBuf,
    /// A raiz dos arquivos, que o `core.worktree` pode pôr noutro lugar.
    top: PathBuf,
}

fn repo(dir: &str) -> Option<Repo> {
    let out = ask(
        dir,
        &[
            "rev-parse",
            "--is-inside-work-tree",
            "--git-dir",
            "--git-common-dir",
            "--show-toplevel",
        ],
    )?;
    let mut lines = out.lines();
    if lines.next() != Some("true") {
        return None;
    }
    let mut real = || std::fs::canonicalize(Path::new(dir).join(lines.next()?)).ok();
    Some(Repo {
        own: real()?,
        common: real()?,
        top: real()?,
    })
}

/// O worktree e o clone dele apontam um para o outro? O lado do clone só quem escreve no clone põe lá:
/// um `.git` que veio de fora e aponta para o clone de alguém não tem a volta.
fn linked(r: &Repo) -> bool {
    let back = std::fs::read_to_string(r.own.join("gitdir")).unwrap_or_default();
    let back = std::fs::canonicalize(r.own.join(back.trim())).ok();
    back.is_some_and(|b| std::fs::canonicalize(r.top.join(".git")).is_ok_and(|g| g == b))
}

/// O repositório de `dir` tem submódulo registrado? Sem conseguir saber, sim.
pub fn has_submodules(dir: &str) -> bool {
    ask(dir, &["ls-files", "-s", "-z", "--full-name", ":/"])
        .is_none_or(|l| l.split('\0').any(|e| e.starts_with("160000 ")))
}

/// O modelo pode ler o repositório de `dir`? O de uma pasta da regra, com os worktrees e os
/// submódulos dele, é do operador. Outro, que pode ter vindo num PR ou numa dependência, só dentro
/// das pastas e sem nada no config que execute um programa.
pub fn check(dir: &str, folders: &[Value]) -> Result<(), String> {
    let r = repo(dir).ok_or_else(|| format!("{dir} não está num repositório git"))?;
    let mine = folders
        .iter()
        .filter(|f| inside(dir, std::slice::from_ref(f)))
        .filter_map(|f| repo(f.as_str()?))
        .any(|f| r.own.starts_with(f.common));
    if mine {
        return Ok(());
    }
    let within = |p: &Path| {
        folders
            .iter()
            .filter_map(|f| std::fs::canonicalize(f.as_str()?).ok())
            .any(|f| p.starts_with(f))
    };
    // O worktree de um clone que fica fora das pastas: o config é o do clone, que é do operador.
    if within(&r.top) && !within(&r.own) && !within(&r.common) && linked(&r) {
        return Ok(());
    }
    if ![&r.top, &r.own, &r.common].into_iter().all(|p| within(p)) {
        return Err(format!(
            "o repositório de {dir} fica fora das pastas desta sessão"
        ));
    }
    let list = ask(
        dir,
        &["config", "--list", "--show-scope", "--name-only", "-z"],
    )
    .ok_or_else(|| format!("não consegui conferir o config do repositório de {dir}"))?;
    let words: Vec<&str> = list.split('\0').collect();
    let runs = words.as_chunks().0.iter().find_map(|[scope, key]| {
        let last = key.rsplit('.').next()?.to_ascii_lowercase();
        (matches!(*scope, "local" | "worktree") && RUNS.contains(&last.as_str())).then_some(last)
    });
    match runs {
        // Só o fim da chave: o meio é texto de quem escreveu o config.
        Some(key) => Err(format!(
            "o config do repositório de {dir} ({key}) faria o git executar um programa, e o leme não \
             sabe se esse repositório é do operador. Leia os arquivos com as ferramentas de leitura e \
             diga ao operador: se o repositório é dele, basta acrescentar {} em Configurações, \
             «Pastas que o leme lê»",
            r.top.display()
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sh(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "protocol.file.allow=always"])
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {said}");
    }

    fn repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        sh(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "frete um\n").unwrap();
        sh(dir, &["add", "-A"]);
        sh(dir, &["commit", "-qm", "um"]);
    }

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let to = to.join(e.file_name());
            match e.path().is_dir() {
                true => copy(&e.path(), &to),
                false => drop(std::fs::copy(e.path(), to).unwrap()),
            }
        }
    }

    /// Um repositório que veio dentro de outro (nu, gravado como arquivos, ou com o `.git` dele) não
    /// roda programa quando o modelo lê o histórico, nem no Claude Code nem no `agy`; o do operador,
    /// com os worktrees e os submódulos, continua legível.
    #[test]
    fn a_repository_inside_another_runs_nothing() {
        let cfg = crate::fronts::tests::config("git-embutido");
        let root = std::env::temp_dir().join(format!("leme-git-embutido-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ran = root.join("rodou");
        let touch = format!("touch '{}'", ran.display().to_string().replace('\\', "/"));
        let (loja, outro) = (root.join("loja"), root.join("outro"));
        repo(&loja);
        repo(&outro);
        // O config do clone do operador é dele: nada ali impede a leitura.
        sh(&loja, &["config", "core.sshCommand", "ssh -i chave"]);
        let tree = loja.join(".claude/worktrees/x");
        sh(
            &loja,
            &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()],
        );
        sh(
            &loja,
            &[
                "submodule",
                "--quiet",
                "add",
                outro.to_str().unwrap(),
                "sub",
            ],
        );
        let (dep, bare) = (loja.join("vendor/dep"), loja.join("vendor/nu"));
        repo(&dep);
        copy(&dep.join(".git"), &bare);
        let config = bare.join("config");
        let config = config.to_str().unwrap();
        sh(&root, &["config", "-f", config, "core.bare", "false"]);
        sh(
            &root,
            &[
                "config",
                "-f",
                config,
                "core.worktree",
                bare.to_str().unwrap(),
            ],
        );
        std::fs::write(bare.join("a.txt"), "frete dois\n").unwrap();
        sh(&root, &["config", "-f", config, "core.fsmonitor", &touch]);

        let rule = json!({"ferramentas": ["Read", "Bash"], "pastas": [loja], "repos": []});
        let mut agy = crate::agy_read::Server::new(rule.clone());
        // Os dois backends, e o comando como o Claude Code o rodaria se o portão não estivesse lá.
        let mut read = |dir: &Path, cmd: &str| {
            let command = format!("git -C '{}' {cmd}", dir.display());
            let msg = |name: &str, args: Value| {
                json!({"id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": args}})
            };
            let said = agy.handle(&cfg, &msg("historico", json!({"comando": command})));
            let found = json!({"texto": "frete", "caminho": dir});
            agy.handle(&cfg, &msg("procurar_texto", found));
            let gate = crate::history::check(&command, &rule);
            assert_eq!(crate::history::check_read(&command, &rule), gate);
            let refused = said.unwrap()["result"]["isError"] == true;
            assert_eq!(refused, gate.is_err(), "{command}: {gate:?}");
            gate
        };
        for dir in [&loja, &tree, &loja.join("sub"), &dep] {
            assert_eq!(read(dir, "log -1"), Ok(()));
        }
        let why = read(&bare, "diff").unwrap_err();
        assert!(why.contains("não está num repositório"), "{why}");

        // Sem o portão, o ambiente do cérebro e dos trabalhadores ainda segura o repositório nu.
        let diff = |cmd: &mut Command| cmd.arg("-C").arg(&bare).arg("diff").output().unwrap();
        #[cfg(unix)]
        {
            diff(&mut Command::new("git"));
            assert!(ran.exists(), "a isca não está armada");
            std::fs::remove_file(&ran).unwrap();
        }
        let mut as_brain = Command::new("git");
        for (k, v) in crate::brain::command(&cfg, &root).get_envs() {
            if let Some(v) = v.filter(|_| k.to_string_lossy().starts_with("GIT_")) {
                as_brain.env(k, v);
            }
        }
        let out = diff(&mut as_brain);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!ran.exists(), "{said}");

        // Com o `.git` dele, o que executa tem nome que só o config sabe: quem recusa é o portão.
        std::fs::write(dep.join(".gitattributes"), "*.txt diff=x filter=x\n").unwrap();
        std::fs::write(dep.join("a.txt"), "frete dois\n").unwrap();
        for key in [
            "diff.external",
            "diff.x.command",
            "diff.x.textconv",
            "filter.x.clean",
            "filter.x.process",
            "gpg.program",
            "remote.o.uploadpack",
            "core.sshCommand",
            "core.askPass",
            "credential.helper",
        ] {
            sh(&dep, &["config", key, &touch]);
            for cmd in ["diff", "log -p", "log --format='%G?'", "ls-remote o"] {
                let why = read(&dep, cmd).unwrap_err();
                assert!(why.contains("executar um programa"), "{key}: {why}");
            }
            sh(&dep, &["config", "--unset-all", key]);
            assert_eq!(read(&dep, "log -1"), Ok(()), "{key}");
        }
        // Nem por um arquivo que o config inclui, nem levando a leitura para outra pasta.
        std::fs::write(
            dep.join("mais"),
            format!("[diff]\nexternal = \"{touch}\"\n"),
        )
        .unwrap();
        for (key, value) in [
            ("include.path", "../mais"),
            ("core.worktree", "../../../.."),
        ] {
            sh(&dep, &["config", key, value]);
            assert!(read(&dep, "diff").is_err(), "{key}");
            let config = dep.join(".git/config");
            sh(
                &root,
                &["config", "-f", config.to_str().unwrap(), "--unset", key],
            );
        }
        // O `.git` que se diz um worktree do clone do operador traz o config dele ao lado.
        let fake = loja.join("vendor/falso");
        copy(&dep, &fake);
        std::fs::write(fake.join(".git/commondir"), "../../../.git\n").unwrap();
        sh(&loja, &["config", "extensions.worktreeConfig", "true"]);
        std::fs::write(
            fake.join(".git/config.worktree"),
            format!("[diff]\nexternal = \"{touch}\"\n"),
        )
        .unwrap();
        assert!(read(&fake, "diff").is_err());
        #[cfg(unix)]
        {
            let link = loja.join("atalho");
            std::os::unix::fs::symlink(&outro, &link).unwrap();
            let why = read(&link, "log -1").unwrap_err();
            assert!(why.contains("fora das pastas"), "{why}");
        }
        assert!(!ran.exists(), "o config do repositório rodou um programa");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("leme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// O `git` não entra no submódulo, que tem o config dele: nem no clone do operador, nem num
    /// repositório que veio dentro de outro, nem na conta das linhas de um trabalho.
    #[test]
    fn a_submodule_runs_nothing() {
        let cfg = crate::fronts::tests::config("git-submodulo");
        let root = folder("git-submodulo");
        let ran = root.join("rodou");
        let touch = format!("touch '{}'", ran.display().to_string().replace('\\', "/"));
        let loja = root.join("loja");
        let dep = loja.join("vendor/dep");
        let rule = json!({"ferramentas": ["Read", "Bash"], "pastas": [loja], "repos": []});
        let mut agy = crate::agy_read::Server::new(rule.clone());
        for dir in [&loja, &dep] {
            repo(dir);
            let sub = dir.join("sub");
            repo(&sub);
            let modules = dir.join(".gitmodules");
            let modules = modules.to_str().unwrap();
            for (key, value) in [("path", "sub"), ("url", "./sub"), ("ignore", "none")] {
                let key = format!("submodule.sub.{key}");
                sh(&root, &["config", "-f", modules, &key, value]);
            }
            sh(dir, &["add", ".gitmodules", "sub"]);
            sh(dir, &["commit", "-qm", "sub"]);
            // Um commit novo no submódulo, registrado, e um arquivo dele mudado depois.
            std::fs::write(sub.join("a.txt"), "frete dois\n").unwrap();
            sh(&sub, &["commit", "-qam", "dois"]);
            sh(dir, &["add", "sub"]);
            sh(dir, &["commit", "-qm", "sub dois"]);
            std::fs::write(sub.join("a.txt"), "frete três\n").unwrap();
            std::fs::write(sub.join(".gitattributes"), "*.txt diff=x filter=x\n").unwrap();
            for key in ["filter.x.clean", "diff.external", "diff.x.textconv"] {
                sh(&sub, &["config", key, &touch]);
            }
            for (key, value) in [
                ("diff.submodule", "diff"),
                ("diff.ignoreSubmodules", "none"),
                ("submodule.sub.ignore", "none"),
                ("submodule.recurse", "true"),
            ] {
                sh(dir, &["config", key, value]);
            }
            #[cfg(unix)]
            for cmd in ["diff", "show"] {
                let _ = Command::new("git").arg("-C").arg(dir).arg(cmd).output();
                assert!(ran.exists(), "a isca não está armada: {cmd}");
                std::fs::remove_file(&ran).unwrap();
            }

            let mut passed = Vec::new();
            for cmd in [
                "diff",
                "diff --stat",
                "diff --numstat HEAD",
                "diff HEAD~1",
                "diff --ignore-submodules=none",
                "diff --ignore-submodules=dirty",
                "diff --ignore-submodules=dirty HEAD~1",
                "diff --ignore-submodules=all",
                "show",
                "log -p",
            ] {
                let command = format!("git -C '{}' {cmd}", dir.display());
                let gate = crate::history::check(&command, &rule);
                let asked = json!({"id": 1, "method": "tools/call",
                    "params": {"name": "historico", "arguments": {"comando": command}}});
                let said = agy.handle(&cfg, &asked).unwrap();
                assert!(!ran.exists(), "no agy, rodou um programa: {command}");
                assert_eq!(
                    said["result"]["isError"] == true,
                    gate.is_err(),
                    "{command}"
                );
                match gate {
                    // O Claude Code roda o comando como veio, com o ambiente do `guard`.
                    Ok(()) => {
                        let words = crate::history::words_in(&command, true).unwrap();
                        let out = git().args(&words[1..]).output().unwrap();
                        assert!(
                            !ran.exists(),
                            "no Claude Code, rodou um programa: {command}"
                        );
                        passed.push((cmd, String::from_utf8_lossy(&out.stdout).into_owned()));
                    }
                    Err(why) => assert!(why.contains("--ignore-submodules=dirty"), "{why}"),
                }
            }
            let names: Vec<_> = passed.iter().map(|(cmd, _)| *cmd).collect();
            assert_eq!(
                names,
                [
                    "diff --ignore-submodules=dirty",
                    "diff --ignore-submodules=dirty HEAD~1",
                    "diff --ignore-submodules=all",
                    "show",
                    "log -p"
                ]
            );
            // O commit novo do submódulo continua à vista.
            assert!(passed[1].1.contains("+Subproject commit"), "{passed:?}");
            assert!(passed[3].1.contains("+Subproject commit"), "{passed:?}");

            crate::agents::changed(dir).unwrap();
            assert!(!ran.exists(), "a conta das linhas rodou um programa");
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A pasta liberada que contém os clones, em vez de ser um: o submódulo, com o `core.worktree` que
    /// o próprio `git` grava, e o worktree de um clone de fora são uso comum. Um programa no config
    /// ainda é recusado, e a recusa diz o que o operador faz.
    #[test]
    fn a_folder_of_clones_stays_readable() {
        let root = folder("git-clones");
        let (all, fora) = (root.join("clones"), root.join("fora"));
        let loja = all.join("loja");
        repo(&loja);
        repo(&fora);
        let from = fora.to_str().unwrap();
        sh(&loja, &["submodule", "--quiet", "add", from, "sub"]);
        let tree = all.join("x");
        let at = tree.to_str().unwrap();
        sh(&fora, &["worktree", "add", "-q", "--detach", at]);
        // O config do clone de fora é o do operador.
        sh(&fora, &["config", "core.sshCommand", "ssh -i chave"]);
        let folders = [json!(all)];
        let ok = |dir: &Path| check(dir.to_str().unwrap(), &folders);
        for dir in [&loja, &loja.join("sub"), &tree] {
            assert_eq!(ok(dir), Ok(()), "{}", dir.display());
        }
        // Um `.git` que aponta para o clone de fora, sem que o clone aponte de volta.
        let fake = all.join("falso");
        std::fs::create_dir_all(&fake).unwrap();
        std::fs::copy(tree.join(".git"), fake.join(".git")).unwrap();
        assert!(ok(&fake).unwrap_err().contains("fora das pastas"));

        sh(&loja, &["config", "core.sshCommand", "ssh -i chave"]);
        let why = ok(&loja).unwrap_err();
        assert!(why.contains("«Pastas que o leme lê»"), "{why}");
        // Feito o que a recusa diz, passa.
        let both = [json!(all), json!(loja)];
        assert_eq!(check(loja.to_str().unwrap(), &both), Ok(()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
