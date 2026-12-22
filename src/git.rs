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
        // Um nome fora do UTF-8 trocado por outro seria o nome de outra pasta.
        .then(|| String::from_utf8(out.stdout).ok())
        .flatten()
}

/// O repositório de uma pasta, se ela está numa árvore de trabalho.
struct Repo {
    /// A pasta do git.
    own: PathBuf,
    /// A do clone, num worktree; senão, a mesma.
    common: PathBuf,
    /// A raiz dos arquivos, como o `git` a escreve. O `core.worktree` pode pô-la noutro lugar.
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
    // Quatro linhas exatas: uma quebra de linha no nome de uma pasta faria o repositório responder por
    // outro. O `lines` não serve, porque tira o `\r` do fim de um nome.
    let lines: Vec<&str> = out.strip_suffix('\n')?.split('\n').collect();
    let ["true", own, common, top] = lines[..] else {
        return None;
    };
    let real = |p: &str| std::fs::canonicalize(Path::new(dir).join(p)).ok();
    Some(Repo {
        own: real(own)?,
        common: real(common)?,
        top: top.into(),
    })
}

/// É um worktree que o clone registrou? A pasta do git dele fica dentro da do clone e aponta de volta:
/// só quem escreve no clone põe isso lá.
fn linked(r: &Repo) -> bool {
    let back = std::fs::read_to_string(r.own.join("gitdir")).unwrap_or_default();
    let back = std::fs::canonicalize(r.own.join(back.trim())).ok();
    r.own.parent() == Some(&r.common.join("worktrees"))
        && back.is_some_and(|b| std::fs::canonicalize(r.top.join(".git")).is_ok_and(|g| g == b))
}

/// A pasta do git guarda tudo nela? Uma ligação ou os objetos emprestados de outro clone trariam um
/// histórico que o operador não liberou. Os hooks não contam: não rodam nem são lidos. Grande demais
/// para conferir, não: o portão tem prazo.
fn closed(git: &Path) -> bool {
    let (mut dirs, mut left) = (vec![git.to_path_buf()], 200_000);
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return false;
        };
        for e in entries {
            let Ok((e, kind)) = e.and_then(|e| e.file_type().map(|t| (e, t))) else {
                return false;
            };
            if dir == git && e.file_name() == "hooks" {
                continue;
            }
            left -= 1;
            if kind.is_symlink() || left == 0 {
                return false;
            }
            if kind.is_dir() {
                dirs.push(e.path());
            }
        }
    }
    !git.join("objects/info/alternates").exists()
}

/// O repositório de `dir` tem submódulo registrado? Sem conseguir saber, sim.
pub fn has_submodules(dir: &str) -> bool {
    ask(dir, &["ls-files", "-s", "-z", "--full-name", ":/"])
        .is_none_or(|l| l.split('\0').any(|e| e.starts_with("160000 ")))
}

/// O modelo pode ler o repositório de `dir`? O de uma pasta da regra, com os worktrees e os
/// submódulos dele, é do operador. Outro, que pode ter vindo num PR ou numa dependência, só com tudo
/// dentro das pastas e nada no config que execute um programa. Na dúvida, recusa e diz o que fazer.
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
        let p = std::fs::canonicalize(p).unwrap_or_default();
        folders
            .iter()
            .filter_map(|f| std::fs::canonicalize(f.as_str()?).ok())
            .any(|f| p.starts_with(f))
    };
    let refuse = |why: &str, folder: &Path| {
        Err(format!(
            "{why}, e o leme não sabe se o repositório de {dir} é do operador. Leia os arquivos com as \
             ferramentas de leitura e diga ao operador: se o repositório é dele, basta acrescentar {} \
             em Configurações, «Pastas que o leme lê»",
            folder.display()
        ))
    };
    // O clone de um worktree pode ficar fora das pastas. Só isso: o resto se confere igual.
    if !within(&r.top) || !(linked(&r) || within(&r.own) && within(&r.common)) {
        return Err(format!(
            "o repositório de {dir} fica fora das pastas desta sessão"
        ));
    }
    // Vista da raiz dos arquivos, a pasta do git é a mesma? Senão, o `git diff` mostraria os arquivos
    // de outra pasta, como um `.env` que nem versionado é.
    if r.top.to_str().and_then(repo).is_none_or(|t| t.own != r.own) {
        return refuse("o config põe os arquivos noutra pasta", Path::new(dir));
    }
    if !closed(&r.common) || !(r.own.starts_with(&r.common) || closed(&r.own)) {
        return refuse(
            "a pasta do git tem uma ligação ou usa os objetos de outro clone",
            &r.top,
        );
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
        Some(key) => refuse(
            &format!("o config ({key}) faria o git executar um programa"),
            &r.top,
        ),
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

        // Feito o que a recusa diz, passa: num clone e num worktree de clone de fora.
        for (clone, dir) in [(&loja, &loja), (&fora, &tree)] {
            sh(clone, &["config", "core.sshCommand", "ssh -i chave"]);
            let why = ok(dir).unwrap_err();
            assert!(why.contains("«Pastas que o leme lê»"), "{why}");
            let both = [json!(all), json!(dir)];
            assert_eq!(check(dir.to_str().unwrap(), &both), Ok(()));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Um clone do operador (`loja`), outro que ele não liberou (`fora`) e um repositório que veio
    /// dentro do primeiro, ainda sem nada de errado.
    fn embedded(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let root = folder(name);
        let (loja, fora) = (root.join("loja"), root.join("fora"));
        let dep = loja.join("vendor/dep");
        for dir in [&loja, &fora, &dep] {
            repo(dir);
        }
        assert_eq!(check(dep.to_str().unwrap(), &[json!(loja)]), Ok(()));
        (root, loja, fora, dep)
    }

    fn refused(dir: &Path, loja: &Path, why: &str) {
        let said = check(dir.to_str().unwrap(), &[json!(loja)]).unwrap_err();
        assert!(said.contains(why), "{said}");
    }

    /// O worktree de um clone que fica fora das pastas não dispensa a conferência do config.
    #[test]
    fn a_worktree_from_elsewhere_has_its_config_read() {
        let (root, loja, fora, _) = embedded("git-worktree-config");
        let tree = loja.join("vendor/x");
        let at = tree.to_str().unwrap();
        sh(&fora, &["worktree", "add", "-q", "--detach", at]);
        assert_eq!(check(at, &[json!(loja)]), Ok(()));
        sh(&fora, &["config", "filter.x.clean", "true"]);
        refused(&tree, &loja, "executar um programa");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nem se diz de um clone que não o registrou.
    #[test]
    fn a_worktree_its_clone_did_not_register_is_refused() {
        let (root, loja, fora, _) = embedded("git-worktree-falso");
        let (real, fake) = (root.join("x"), loja.join("vendor/y"));
        let away = root.join("longe");
        let at = real.to_str().unwrap();
        sh(&fora, &["worktree", "add", "-q", "--detach", at]);
        copy(&fora.join(".git/worktrees/x"), &away);
        std::fs::create_dir_all(&fake).unwrap();
        let text = |p: &Path| p.display().to_string().replace('\\', "/");
        let write = |p: PathBuf, said: String| std::fs::write(p, said).unwrap();
        write(fake.join(".git"), format!("gitdir: {}\n", text(&away)));
        write(away.join("gitdir"), text(&fake.join(".git")));
        write(away.join("commondir"), text(&fora.join(".git")));
        refused(&fake, &loja, "fora das pastas");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// O repositório lê os arquivos da pasta dele, e não os da de cima, que podem ser segredos.
    #[test]
    fn a_repository_reads_only_its_own_files() {
        let (root, loja, _, dep) = embedded("git-raiz");
        for top in ["../../..", "../.."] {
            sh(&dep, &["config", "core.worktree", top]);
            refused(&dep, &loja, "os arquivos noutra pasta");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// O histórico de um clone que o operador não liberou não chega por objetos emprestados.
    #[test]
    fn a_repository_borrows_no_objects() {
        let (root, loja, fora, dep) = embedded("git-emprestado");
        let lent = fora.join(".git/objects");
        let list = dep.join(".git/objects/info/alternates");
        std::fs::write(list, lent.to_str().unwrap()).unwrap();
        refused(&dep, &loja, "objetos de outro clone");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nem por uma ligação. Um hook por ligação é comum, e nenhum roda.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_git_folder_is_refused() {
        use std::os::unix::fs::symlink;
        let (root, loja, fora, dep) = embedded("git-ligacao");
        symlink("/bin/true", dep.join(".git/hooks/pre-commit")).unwrap();
        assert_eq!(check(dep.to_str().unwrap(), &[json!(loja)]), Ok(()));
        symlink(fora.join(".git/refs/heads"), dep.join(".git/refs/fora")).unwrap();
        refused(&dep, &loja, "ligação");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Um repositório com um programa no config e a pasta do git chamada `name`, ao lado de uma ligação
    /// para a do operador com o nome que se leria no lugar, não passa por ela.
    #[cfg(unix)]
    fn name_is_refused(test: &str, name: &[u8], other: &str, why: &str) {
        use std::os::unix::{ffi::OsStrExt, fs::symlink};
        let (root, loja, _, dep) = embedded(test);
        sh(&dep, &["config", "filter.x.clean", "true"]);
        let x = loja.join("vendor/x");
        std::fs::create_dir_all(x.join("b")).unwrap();
        let git = x.join(std::ffi::OsStr::from_bytes(name));
        copy(&dep.join(".git"), &git);
        symlink(loja.join(".git"), x.join(other)).unwrap();
        std::fs::write(x.join(".git"), [b"gitdir: ", name, b"/."].concat()).unwrap();
        refused(&x, &loja, why);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_a_line_break_does_not_pass_for_another() {
        name_is_refused("git-nome-linha", b"a\nb", "a", "não está num repositório");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_a_carriage_return_does_not_pass_for_another() {
        // Aqui o leme acha o repositório certo, e o config dele é que é recusado.
        name_is_refused("git-nome-retorno", b"a\r", "a", "executar um programa");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_outside_utf8_does_not_pass_for_another() {
        name_is_refused(
            "git-nome-utf8",
            b"a\xff",
            "a\u{fffd}",
            "não está num repositório",
        );
    }
}
