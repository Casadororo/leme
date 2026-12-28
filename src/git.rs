//! O `git` que lê pasta que pode ter vindo de outra pessoa: um PR ou uma dependência podem trazer um
//! repositório dentro do repositório, e o config dele manda o `git` executar programas. As duas
//! camadas valem para os dois backends:
//!
//! - [`guard`], no ambiente: recusa o repositório nu achado pelo caminho e desliga o que o config
//!   executaria com nome fixo. Vai em todo `git` do leme e no `claude` do cérebro e dos trabalhadores.
//! - [`check`], antes de o comando do modelo rodar: um repositório que não é o de uma pasta do
//!   operador só pode ter no config o que está em [`KNOWN`], e tudo dele fica dentro das pastas.
//!
//! O submódulo é mais um repositório, com o config dele, também dentro de um clone do operador: o
//! `git` não entra nele ([`STAY_OUT`]).

use crate::worker::inside;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const CONFIG: &[(&str, &str)] = &[
    ("safe.bareRepository", "explicit"),
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("log.showSignature", "false"),
    // Um formato com nome ou uma ordem do config também pediriam para conferir a assinatura.
    ("gpg.program", "false"),
    ("gpg.openpgp.program", "false"),
    ("gpg.x509.program", "false"),
    ("gpg.ssh.program", "false"),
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

/// O config que um repositório de fora pode trazer: o que o clone, o worktree, o submódulo e o clone
/// raso comuns gravam, quem faz os commits e as anotações de editores conhecidos. O resto é recusado,
/// porque o `git` tem centenas de chaves, e várias rodam programa, falam com um servidor ou gravam
/// arquivo. O `*` é o nome do meio, como o `origin` de `remote.origin.url`. O `core.worktree` tem a
/// própria conferência.
const KNOWN: &[&str] = &[
    "branch.*.gk-last-accessed",
    "branch.*.gk-last-modified",
    "branch.*.gk-merge-base",
    "branch.*.merge",
    "branch.*.rebase",
    "branch.*.remote",
    "branch.*.vscode-merge-base",
    "core.bare",
    "core.filemode",
    // O do husky. O [`guard`] o anula: nenhum hook roda.
    "core.hookspath",
    "core.ignorecase",
    "core.logallrefupdates",
    "core.precomposeunicode",
    "core.repositoryformatversion",
    "core.symlinks",
    "core.worktree",
    "extensions.objectformat",
    "extensions.refstorage",
    "extensions.worktreeconfig",
    "gk.maintenancelastrun",
    "lfs.repositoryformatversion",
    "remote.*.fetch",
    // Do `gh`; o `git` não a lê.
    "remote.*.gh-resolved",
    "remote.*.url",
    "submodule.*.active",
    "submodule.*.url",
    "submodule.active",
    "user.email",
    "user.name",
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

/// O que o `git` responde na conferência, ou nada se ele falha ou passa do prazo: um arquivo especial
/// no lugar do `HEAD` ou do config o faria esperar para sempre.
fn said(dir: &str, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = git()
        .args(["-C", dir])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut from = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = std::io::Read::read_to_end(&mut from, &mut out);
        let _ = tx.send(out);
    });
    let out = rx.recv_timeout(Duration::from_secs(5));
    if out.is_err() {
        let _ = child.kill();
    }
    child.wait().ok()?.success().then_some(out.ok()?)
}

/// Um nome fora do UTF-8 trocado por outro seria o nome de outra pasta: aqui ele não vale.
fn ask(dir: &str, args: &[&str]) -> Option<String> {
    String::from_utf8(said(dir, args)?).ok()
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
    let back = r.own.join("gitdir");
    if !back.is_file() {
        return false;
    }
    let back = std::fs::read_to_string(back).unwrap_or_default();
    let back = std::fs::canonicalize(r.own.join(back.trim())).ok();
    r.own.parent() == Some(&r.common.join("worktrees"))
        && back.is_some_and(|b| std::fs::canonicalize(r.top.join(".git")).is_ok_and(|g| g == b))
}

/// A pasta do git guarda tudo nela? Uma ligação ou os objetos emprestados de outro clone trariam um
/// histórico que o operador não liberou, e um arquivo especial (um FIFO) faria o `git` esperar para
/// sempre. Os hooks não contam: não rodam nem são lidos. Grande demais para conferir, não: o portão tem
/// prazo.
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
            if !(kind.is_file() || kind.is_dir()) || left == 0 {
                return false;
            }
            if kind.is_dir() {
                dirs.push(e.path());
            }
        }
    }
    !git.join("objects/info/alternates").exists()
}

/// O índice do repositório inteiro: `<modo> <id> <estágio>\t<nome>`, separados por NUL.
fn index(dir: &str) -> Option<String> {
    let list = said(dir, &["ls-files", "-s", "-z", "--full-name", ":/"])?;
    Some(String::from_utf8_lossy(&list).into_owned())
}

/// O repositório de `dir` tem submódulo registrado? Sem conseguir saber, sim.
pub fn has_submodules(dir: &str) -> bool {
    index(dir).is_none_or(|l| l.split('\0').any(|e| e.starts_with("160000 ")))
}

/// Um nome do índice que leva para fora do repositório: absoluto, com `..` ou, no Windows, com `\` ou
/// letra de unidade. O `git` não os confere ao ler, e o `git diff` mostraria o arquivo de lá.
fn astray(name: &str) -> bool {
    let dots = |c: &str| c.trim_matches(['.', ' ']).is_empty();
    name.split('/').any(dots) || cfg!(windows) && name.contains(['\\', ':'])
}

/// A chave de config com `*` no lugar do nome do meio, que é texto de quem a escreveu.
fn shape(key: &str) -> String {
    let (section, rest) = key.split_once('.').unwrap_or((key, ""));
    let shape = match rest.rsplit_once('.') {
        Some((_, name)) => format!("{section}.*.{name}"),
        None => format!("{section}.{rest}"),
    };
    shape.to_ascii_lowercase()
}

/// As chaves que o config do repositório de `dir` traz e não estão em [`KNOWN`].
fn strange(dir: &str) -> Option<Vec<String>> {
    let args = ["config", "--list", "--show-scope", "--name-only", "-z"];
    let list = ask(dir, &args)?;
    let words: Vec<&str> = list.split('\0').collect();
    let theirs = words
        .as_chunks()
        .0
        .iter()
        .filter(|[scope, _]| !matches!(*scope, "system" | "global" | "command"))
        .map(|[_, key]| shape(key));
    Some(theirs.filter(|k| !KNOWN.contains(&k.as_str())).collect())
}

/// A recusa, e o que o operador pode fazer. Acrescentar a pasta é confiar em tudo o que ela traz.
fn refuse(why: &str, folder: &Path) -> Result<(), String> {
    Err(format!(
        "{why}. O leme só aceita isso num repositório que o operador liberou. Leia os arquivos com as \
         ferramentas de leitura e diga ao operador: se ele conhece e confia no que está em {}, pode \
         acrescentar essa pasta em Configurações, «Pastas que o leme lê»; só se confia, porque a \
         partir daí o git obedece às configurações que vieram nela",
        folder.display()
    ))
}

/// O repositório é o de uma pasta da regra, com os worktrees e os submódulos dele?
fn listed(r: &Repo, dir: &str, folders: &[Value]) -> bool {
    folders
        .iter()
        .filter(|f| inside(dir, std::slice::from_ref(f)))
        .filter_map(|f| repo(f.as_str()?))
        .any(|f| r.own.starts_with(f.common))
}

/// O modelo pode perguntar ao servidor de um remoto (`ls-remote`)? Só no repositório do operador, a um
/// remoto que ele configurou, e se um erro do `git` não mostraria a credencial do endereço: quando ela
/// vem sozinha, no lugar do usuário, o `git` a trata como o nome dele.
pub fn check_remote(dir: &str, name: &str, folders: &[Value]) -> Result<(), String> {
    let r = repo(dir).ok_or_else(|| format!("{dir} não está num repositório git"))?;
    if !listed(&r, dir, folders) {
        return refuse(
            &format!("o ls-remote falaria com o servidor que o repositório de {dir} escolhe"),
            &r.top,
        );
    }
    let url = ask(dir, &["ls-remote", "--get-url", name]).unwrap_or_default();
    let url = url.trim();
    if url.is_empty() || url == name {
        return Err(format!("{name} não é um remoto do repositório de {dir}"));
    }
    let user = url
        .split_once("://")
        .filter(|(kind, _)| kind.to_ascii_lowercase().starts_with("http"))
        .and_then(|(_, rest)| rest.split('/').next()?.rsplit_once('@'));
    if user.is_some_and(|(user, _)| !user.contains(':')) {
        return Err(format!(
            "o endereço do remoto {name} leva um usuário que pode ser uma credencial, e um erro do git o \
             mostraria. Pergunte ao GitHub pelo gh"
        ));
    }
    Ok(())
}

/// O modelo pode ler o repositório de `dir`? O de uma pasta da regra, com os worktrees e os
/// submódulos dele, é do operador. Outro, que pode ter vindo num PR ou numa dependência, só com tudo
/// dentro das pastas e um config comum ([`KNOWN`]). Na dúvida, recusa e diz o que fazer.
pub fn check(dir: &str, folders: &[Value]) -> Result<(), String> {
    let r = repo(dir).ok_or_else(|| format!("{dir} não está num repositório git"))?;
    if listed(&r, dir, folders) {
        return Ok(());
    }
    let within = |p: &Path| {
        let p = std::fs::canonicalize(p).unwrap_or_default();
        folders
            .iter()
            .filter_map(|f| std::fs::canonicalize(f.as_str()?).ok())
            .any(|f| p.starts_with(f))
    };
    // O clone de um worktree pode ficar fora das pastas. Só isso: o resto se confere igual.
    if !within(&r.top) || !(linked(&r) || within(&r.own) && within(&r.common)) {
        return refuse(
            &format!("o repositório de {dir} fica fora das pastas que o leme lê"),
            &r.top,
        );
    }
    // Vista da raiz dos arquivos, a pasta do git é a mesma? Senão, o `git diff` mostraria os arquivos
    // de outra pasta, como um `.env` que nem versionado é.
    if r.top.to_str().and_then(repo).is_none_or(|t| t.own != r.own) {
        return refuse(
            &format!("o repositório de {dir} mostraria os arquivos de outra pasta"),
            Path::new(dir),
        );
    }
    if !closed(&r.common) || !(r.own.starts_with(&r.common) || closed(&r.own)) {
        return refuse(
            &format!(
                "o repositório de {dir} guarda parte do histórico fora dele, ou tem um arquivo especial"
            ),
            &r.top,
        );
    }
    let strange = strange(dir)
        .ok_or_else(|| format!("não consegui conferir o config do repositório de {dir}"))?;
    if let Some(key) = strange.first() {
        return refuse(
            &format!(
                "o repositório de {dir} traz uma configuração do git fora do comum («{key}»), que pode \
                 rodar um programa ou falar com um servidor"
            ),
            &r.top,
        );
    }
    let names = index(dir)
        .ok_or_else(|| format!("não consegui conferir os arquivos do repositório de {dir}"))?;
    if names
        .split('\0')
        .filter_map(|e| e.split_once('\t'))
        .any(|(_, name)| astray(name))
    {
        return refuse(
            &format!("o repositório de {dir} aponta para arquivos fora dele"),
            &r.top,
        );
    }
    Ok(())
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
                assert!(why.contains("fora do comum"), "{key}: {why}");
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
            // Do mesmo tamanho: de outro, o git nem chama o filtro para saber que mudou.
            std::fs::write(sub.join("a.txt"), "frete seis\n").unwrap();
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
                // No que veio de fora, a conferência já recusaria essas chaves.
                if dir == &loja {
                    sh(dir, &["config", key, value]);
                }
            }
            #[cfg(unix)]
            for cmd in ["diff", "show"]
                .iter()
                .take(if dir == &loja { 2 } else { 1 })
            {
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

            let files = crate::agents::changed(dir, 0).unwrap();
            assert!(files.iter().any(|f| f.file == "sub"), "{files:?}");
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
        refused(&tree, &loja, "fora do comum");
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
            refused(&dep, &loja, "arquivos de outra pasta");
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
        refused(&dep, &loja, "histórico fora dele");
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
        refused(&dep, &loja, "histórico fora dele");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Um FIFO na pasta do git faria a conferência ou o `git` esperar para sempre: o teste tem prazo.
    #[cfg(unix)]
    #[test]
    fn a_special_file_in_the_git_folder_is_refused() {
        crate::worker::in_time(Duration::from_secs(90), special_files)
            .expect("a conferência falhou ou esperou o arquivo especial");
    }

    #[cfg(unix)]
    fn special_files() {
        let (root, loja, _, dep) = embedded("git-especial");
        let fifo = |at: PathBuf| {
            let _ = std::fs::remove_file(&at);
            assert!(Command::new("mkfifo").arg(at).status().unwrap().success());
        };
        let copied = |name: &str| {
            let to = loja.join("vendor").join(name);
            copy(&dep, &to);
            to
        };
        for (i, at) in ["index", "packed-refs", "info/attributes", "refs/x"]
            .iter()
            .enumerate()
        {
            let x = copied(&format!("f{i}"));
            fifo(x.join(".git").join(at));
            refused(&x, &loja, "arquivo especial");
        }
        // Antes do próximo FIFO, que travaria a cópia.
        let head = copied("head");
        let tree = loja.join("vendor/wt");
        let at = tree.to_str().unwrap();
        sh(&dep, &["worktree", "add", "-q", "--detach", at]);
        assert_eq!(check(at, &[json!(loja)]), Ok(()));
        // O config hostil que a conferência travada não chegaria a ler.
        sh(&dep, &["config", "filter.x.clean", "true"]);
        fifo(dep.join(".git/worktrees/wt/gitdir"));
        refused(&tree, &loja, "arquivo especial");
        // Aqui quem espera é o `git`, e ele tem prazo.
        fifo(head.join(".git/HEAD"));
        refused(&head, &loja, "não está num repositório");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// O `core.hooksPath` de um repositório de fora (o do husky) é aceito porque nenhum hook roda.
    #[cfg(unix)]
    #[test]
    fn an_embedded_hooks_path_is_accepted_and_runs_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (root, loja, _, dep) = embedded("git-husky");
        let ran = root.join("rodou");
        let hook = dep.join(".husky/post-index-change");
        std::fs::create_dir_all(dep.join(".husky")).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        sh(&dep, &["config", "core.hooksPath", ".husky"]);
        // O arquivo com outra data: o `git diff` atualiza o índice, e isso chama o hook.
        let touch = || {
            let f = std::fs::File::options().write(true).open(dep.join("a.txt"));
            let old = std::time::SystemTime::now() - Duration::from_secs(3600);
            f.unwrap().set_modified(old).unwrap();
        };
        touch();
        sh(&dep, &["diff"]);
        assert!(ran.exists(), "a isca não está armada");
        std::fs::remove_file(&ran).unwrap();

        let rule = json!({"ferramentas": ["Bash"], "pastas": [loja], "repos": []});
        for cmd in ["diff", "show", "log -p", "branch", "tag"] {
            let asked = format!("git -C '{}' {cmd}", dep.display());
            assert_eq!(crate::history::check(&asked, &rule), Ok(()));
            touch();
            let words: Vec<&str> = cmd.split(' ').collect();
            assert!(ask(dep.to_str().unwrap(), &words).is_some(), "{cmd}");
            assert!(!ran.exists(), "{cmd}");
        }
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
        name_is_refused("git-nome-retorno", b"a\r", "a", "fora do comum");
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

    /// O que um clone, um clone raso, um submódulo, os editores e quem faz os commits gravam no config é
    /// lido sem ninguém liberar nada.
    #[test]
    fn a_common_config_is_accepted() {
        let (root, loja, fora, dep) = embedded("git-comum");
        let from = format!("file://{}", fora.display().to_string().replace('\\', "/"));
        let from = from
            .replace("file://C:", "file:///C:")
            .replace("file://D:", "file:///D:");
        let raso = loja.join("vendor/raso");
        sh(
            &loja,
            &["clone", "-q", "--depth", "1", &from, raso.to_str().unwrap()],
        );
        sh(&raso, &["submodule", "--quiet", "add", &from, "sub"]);
        for dir in [&raso, &raso.join("sub")] {
            assert_eq!(check(dir.to_str().unwrap(), &[json!(loja)]), Ok(()));
        }
        let config = dep.join(".git/config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        for key in KNOWN
            .iter()
            .filter(|k| !k.starts_with("core.") && !k.starts_with("extensions."))
        {
            text += &entry(key, "x");
        }
        std::fs::write(&config, text).unwrap();
        assert_eq!(check(dep.to_str().unwrap(), &[json!(loja)]), Ok(()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `remote.*.url` como se escreve no arquivo de config.
    fn entry(key: &str, value: &str) -> String {
        let (section, rest) = key.split_once('.').unwrap();
        match rest.rsplit_once('.') {
            Some((middle, name)) => format!("[{section} \"{middle}\"]\n\t{name} = {value}\n"),
            None => format!("[{section}]\n\t{rest} = {value}\n"),
        }
    }

    /// Toda chave que o `git` instalado conhece, uma por vez, no config de um repositório que veio de
    /// fora: só as da lista passam. É o que garante que uma chave nova do `git` nasce recusada.
    #[test]
    fn every_other_key_git_knows_is_refused() {
        let known = Command::new("git")
            .args(["help", "--config"])
            .output()
            .unwrap();
        let known = String::from_utf8(known.stdout).unwrap();
        let mut keys: Vec<String> = known
            .lines()
            .filter(|l| l.contains('.') && !l.contains(' '))
            // `branch.<name>.merge` e `advice.*`: um nome qualquer no lugar.
            .map(|l| {
                let parts = l.split('.').map(|p| match p.contains(['<', '*']) {
                    true => "x",
                    false => p,
                });
                parts.collect::<Vec<_>>().join(".")
            })
            .filter(|k| !KNOWN.contains(&shape(k).as_str()))
            .collect();
        keys.sort();
        keys.dedup();
        assert!(keys.len() > 500, "o git listou só {} chaves", keys.len());
        let one = |k: &str| keys.iter().any(|x| x.eq_ignore_ascii_case(k));
        assert!(one("http.proxy") && one("remote.x.promisor") && one("include.path"));

        // Todas juntas, e cada uma tem de ser citada: uma por vez, o Windows leva mais de um minuto.
        let (root, loja, _, dep) = embedded("git-chaves");
        let (dir, config) = (dep.to_str().unwrap(), dep.join(".git/config"));
        let clean = std::fs::read_to_string(&config).unwrap();
        // Com uma destas, o próprio `git` não lê o arquivo, por causa do nome: vão sozinhas. A segunda
        // é uma condição do `includeIf`, que a ajuda do git novo lista junto.
        let broken = ["gitweb.remote_heads", "hasconfig:remote.x.url"];
        keys.retain(|k| !broken.contains(&k.as_str()));
        let all: String = keys.iter().map(|k| entry(k, "1")).collect();
        std::fs::write(&config, clean.clone() + &all).unwrap();
        let said = strange(dir).unwrap_or_else(|| {
            let alone = |k: &&String| {
                std::fs::write(&config, clean.clone() + &entry(k, "1")).unwrap();
                strange(dir).is_none()
            };
            let more: Vec<_> = keys.iter().filter(alone).collect();
            panic!("o git também não abre o repositório com {more:?}: ponha em `broken`");
        });
        let passed: Vec<_> = keys.iter().filter(|k| !said.contains(&shape(k))).collect();
        assert!(passed.is_empty(), "passaram: {passed:?}");
        for key in broken.into_iter().chain(["alias.x", "http.proxy"]) {
            std::fs::write(&config, clean.clone() + &entry(key, "1")).unwrap();
            assert!(check(dir, &[json!(loja)]).is_err(), "{key}");
        }
        std::fs::write(&config, clean).unwrap();
        assert_eq!(check(dir, &[json!(loja)]), Ok(()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Um servidor de mentira em 127.0.0.1: guarda o que recebe e responde sempre o mesmo.
    fn server(reply: &'static str) -> (u16, std::sync::Arc<std::sync::Mutex<String>>) {
        use std::io::{Read, Write};
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = at.local_addr().unwrap().port();
        let log = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let heard = std::sync::Arc::clone(&log);
        std::thread::spawn(move || {
            for mut c in at.incoming().flatten() {
                let (mut asked, mut buf) = (Vec::new(), [0; 4096]);
                while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf) {
                        Ok(n) if n > 0 => asked.extend_from_slice(&buf[..n]),
                        _ => break,
                    }
                }
                heard
                    .lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&asked));
                let _ = c.write_all(reply.as_bytes());
            }
        });
        (port, log)
    }

    /// O `git` sem o portão, com a credencial de mentira do operador. O `http` puro fica liberado só
    /// aqui: o `guard` o barra, e o `https` do ataque pediria um certificado ao teste.
    fn unchecked(root: &Path, dir: &Path, args: &[&str]) -> String {
        let global = root.join("global");
        let helper = "[credential]\n\thelper =\n\thelper = \"!f() { echo username=op; echo password=isca; }; f\"\n";
        std::fs::write(&global, helper).unwrap();
        let mut cmd = git();
        for k in ["no_proxy", "NO_PROXY", "http_proxy", "GIT_CONFIG_COUNT"] {
            cmd.env_remove(k);
        }
        cmd.env("GIT_CONFIG_GLOBAL", &global)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "http:file")
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("-C")
            .arg(dir)
            .args(args);
        let out = cmd.output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// O config de um repositório de fora não leva a credencial do operador a um servidor.
    #[test]
    fn an_embedded_config_takes_no_credential() {
        let (root, loja, _, dep) = embedded("git-credencial");
        let (port, heard) = server(
            "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
        sh(&dep, &["config", "remote.o.url", "http://git.example/r"]);
        sh(
            &dep,
            &["config", "http.proxy", &format!("http://127.0.0.1:{port}")],
        );
        unchecked(&root, &dep, &["ls-remote", "o"]);
        let sent = heard.lock().unwrap().clone();
        assert!(
            sent.contains("Authorization: Basic"),
            "a isca não está armada: {sent}"
        );
        refused(&dep, &loja, "«http.proxy»");
        // Nem com o config limpo o modelo pergunta a um servidor que o repositório escolheu.
        sh(&dep, &["config", "--unset", "http.proxy"]);
        assert_eq!(check(dep.to_str().unwrap(), &[json!(loja)]), Ok(()));
        let rule = json!({"ferramentas": ["Bash"], "pastas": [loja], "repos": []});
        let cmd = format!("git -C '{}' ls-remote o", dep.display());
        let why = crate::history::check(&cmd, &rule).unwrap_err();
        assert!(why.contains("falaria com o servidor"), "{why}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nem grava um arquivo com o que um servidor respondeu.
    #[test]
    fn an_embedded_config_writes_no_file() {
        let (root, loja, _, dep) = embedded("git-cookie");
        // Uma resposta válida: num erro, o git sai sem gravar.
        let (port, _) = server(concat!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n",
            "Set-Cookie: isca=1; Max-Age=9999\r\n",
            "Content-Length: 57\r\nConnection: close\r\n\r\n",
            "1111111111111111111111111111111111111111\trefs/heads/main\n"
        ));
        let file = root.join("gravado");
        std::fs::write(&file, "").unwrap();
        let at = file.display().to_string().replace('\\', "/");
        sh(
            &dep,
            &[
                "config",
                "remote.o.url",
                &format!("http://127.0.0.1:{port}/r"),
            ],
        );
        sh(&dep, &["config", "http.cookieFile", &at]);
        sh(&dep, &["config", "http.saveCookies", "true"]);
        unchecked(&root, &dep, &["ls-remote", "o"]);
        let got = std::fs::read_to_string(&file).unwrap();
        assert!(got.contains("isca"), "a isca não está armada: {got}");
        refused(&dep, &loja, "«http.cookiefile»");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nem busca sozinho o histórico de um clone que o operador não liberou.
    #[test]
    fn an_embedded_config_fetches_no_other_history() {
        let (root, loja, fora, dep) = embedded("git-promisor");
        std::fs::write(fora.join("privado.txt"), "isca de fora\n").unwrap();
        sh(&fora, &["add", "-A"]);
        sh(&fora, &["commit", "-qm", "privado"]);
        let commit = ask(fora.to_str().unwrap(), &["rev-parse", "HEAD"]).unwrap();
        for (key, value) in [
            ("core.repositoryformatversion", "1"),
            ("remote.o.url", "../../../fora"),
            ("remote.o.promisor", "true"),
            ("extensions.partialClone", "o"),
        ] {
            sh(&dep, &["config", key, value]);
        }
        let lazy = loja.join("vendor/isca");
        copy(&dep, &lazy);
        let shown = unchecked(&root, &lazy, &["show", commit.trim()]);
        assert!(
            shown.contains("isca de fora"),
            "a isca não está armada: {shown}"
        );
        refused(&dep, &loja, "fora do comum");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// O índice de um repositório de fora não aponta para um arquivo fora dele.
    #[test]
    fn an_index_names_only_its_own_files() {
        let (root, loja, _, dep) = embedded("git-indice");
        std::fs::write(loja.join(".env"), "isca da loja\n").unwrap();
        let blob = ask(dep.to_str().unwrap(), &["rev-parse", "HEAD:a.txt"]).unwrap();
        // O `update-index` não aceita o nome: entra outro do mesmo tamanho, trocado no arquivo.
        let (put, name) = (b"--/--/.env", b"../../.env");
        let info = format!("100644,{},{}", blob.trim(), String::from_utf8_lossy(put));
        sh(&dep, &["update-index", "--add", "--cacheinfo", &info]);
        let path = dep.join(".git/index");
        let mut bytes = std::fs::read(&path).unwrap();
        let at = bytes.windows(put.len()).position(|w| w == put).unwrap();
        bytes[at..at + name.len()].copy_from_slice(name);
        std::fs::write(&path, bytes).unwrap();
        let shown = unchecked(&root, &dep, &["diff"]);
        assert!(
            shown.contains("isca da loja"),
            "a isca não está armada: {shown}"
        );
        refused(&dep, &loja, "arquivos fora dele");

        for name in ["/etc/x", "../x", "a/../x", "a/..", "a//x", "a/.. /x"] {
            assert!(astray(name), "{name}");
        }
        for name in ["a.txt", ".env", "a/.b/c", "a/..b", "a b/c.", "a/...x"] {
            assert!(!astray(name), "{name}");
        }
        for name in ["C:x", "a\\..\\x", "\\\\s\\x"] {
            assert_eq!(astray(name), cfg!(windows), "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// O `ls-remote` no clone do operador: só num remoto que ele configurou, e nunca num endereço em que
    /// um erro do `git` mostraria a credencial.
    #[test]
    fn a_remote_address_with_a_credential_stays_hidden() {
        let (root, loja, _, _) = embedded("git-endereco");
        let rule = json!({"ferramentas": ["Bash"], "pastas": [loja], "repos": []});
        let ask = |rest: &str| {
            crate::history::check(
                &format!("git -C '{}' ls-remote {rest}", loja.display()),
                &rule,
            )
        };
        for (url, ok) in [
            ("https://git.example/r", true),
            ("https://op:isca@git.example/r", true),
            ("git@git.example:r", true),
            ("ssh://git@git.example/r", true),
            ("https://isca@git.example/r", false),
            ("HTTPS://isca@git.example/r@x", false),
        ] {
            sh(&loja, &["config", "remote.origin.url", url]);
            let said = ask("--heads origin");
            assert_eq!(said.is_ok(), ok, "{url}: {said:?}");
            assert!(!said.is_err_and(|e| e.contains("isca")), "{url}");
        }
        assert!(ask("vendor/dep").unwrap_err().contains("não é um remoto"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
