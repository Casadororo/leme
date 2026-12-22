//! O `git` que lê pasta que pode ter vindo de outra pessoa: um PR ou uma dependência podem trazer um
//! repositório dentro do repositório, e o config dele manda o `git` executar programas. As duas
//! camadas valem para os dois backends:
//!
//! - [`guard`], no ambiente: recusa o repositório nu achado pelo caminho e desliga o que o config
//!   executaria com nome fixo. Vai em todo `git` do leme e no `claude` do cérebro e dos trabalhadores.
//! - [`check`], antes de o comando do modelo rodar: um repositório que não é o de uma pasta do
//!   operador não pode ter no config nada que execute um programa.

use crate::worker::inside;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const CONFIG: &[(&str, &str)] = &[
    ("safe.bareRepository", "explicit"),
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("log.showSignature", "false"),
];
const ENV: &[(&str, &str)] = &[
    // Sem `ext::` e os outros transportes que são um comando.
    ("GIT_ALLOW_PROTOCOL", "https:ssh:file:git"),
    // Sem gravar o índice, nenhum hook roda numa leitura.
    ("GIT_OPTIONAL_LOCKS", "0"),
];
/// O que o próprio `git` usa para passar o `-c` adiante. O `GIT_CONFIG_COUNT` não serve: a conta pode
/// já ter o dela, e o `env` das configurações do Claude Code vence o ambiente que o leme passa.
const PARAMS: &str = "GIT_CONFIG_PARAMETERS";

/// O fim do nome das chaves de config que executam um programa numa leitura ou, `worktree`, levam a
/// leitura para outra pasta.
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
    "worktree",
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

/// A pasta do git e a comum (a do clone, num worktree), se `dir` está numa árvore de trabalho.
fn dirs(dir: &str) -> Option<(PathBuf, PathBuf)> {
    let out = ask(
        dir,
        &[
            "rev-parse",
            "--is-inside-work-tree",
            "--git-dir",
            "--git-common-dir",
        ],
    )?;
    let mut lines = out.lines();
    if lines.next() != Some("true") {
        return None;
    }
    let mut real = || std::fs::canonicalize(Path::new(dir).join(lines.next()?)).ok();
    Some((real()?, real()?))
}

/// O modelo pode ler o repositório de `dir`? O de uma pasta da regra, com os worktrees e os
/// submódulos dele, é do operador. Outro, que pode ter vindo num PR ou numa dependência, só dentro
/// das pastas e sem nada no config que execute um programa.
pub fn check(dir: &str, folders: &[Value]) -> Result<(), String> {
    let (own, common) = dirs(dir).ok_or_else(|| format!("{dir} não está num repositório git"))?;
    let mine = folders
        .iter()
        .filter(|f| inside(dir, std::slice::from_ref(f)))
        .filter_map(|f| dirs(f.as_str()?))
        .any(|(_, theirs)| own.starts_with(theirs));
    if mine {
        return Ok(());
    }
    let within = |p: &Path| {
        folders
            .iter()
            .filter_map(|f| std::fs::canonicalize(f.as_str()?).ok())
            .any(|f| p.starts_with(f))
    };
    if !within(&own) || !within(&common) {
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
            "o repositório de {dir} não é o de uma pasta do operador, e o config dele ({key}) faria \
             o git executar um programa ou ler outra pasta. Leia os arquivos com as ferramentas de \
             leitura; se o repositório é do operador, ele pode pôr a pasta nas configurações do leme"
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
        for (key, value) in [("include.path", "../mais"), ("core.worktree", "../../..")] {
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
}
