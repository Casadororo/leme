//! Os comandos de conferência do operador (`[[verificar]]` no `config.toml`): o turno difícil
//! confere o que escreveu (o validador de uma consulta, a consulta num banco só de leitura) rodando
//! um deles pelo nome, pela ferramenta `verificar` do `leme mcp`. O comando vem inteiro da
//! configuração e roda sem shell; o cérebro manda só o texto, que o leme grava num arquivo novo
//! (`{arquivo}` no comando). Nenhum por padrão: sem a lista, o cérebro nem vê a ferramenta.
//!
//! ```toml
//! [[verificar]]
//! nome = "validar_consulta"
//! sobre = "valida o formato da consulta genérica"
//! comando = ["node", "~/notas/consulta/validar.mjs", "{arquivo}"]
//! extensao = "sql"
//!
//! [[verificar]]
//! nome = "consulta_leitura"
//! sobre = "roda a consulta no banco local, só leitura, com 30 s de teto"
//! comando = ["psql", "-X", "-v", "ON_ERROR_STOP=1", "-U", "leme_leitura", "-d", "loja_dev", "-f", "{arquivo}"]
//! extensao = "sql"
//! prazo_s = 40
//! ambiente = { PGOPTIONS = "-c default_transaction_read_only=on -c statement_timeout=30000" }
//! ```
//!
//! Quem garante que a consulta só lê é o usuário do banco (`leme_leitura`: só `SELECT`, nunca
//! superusuário). O `default_transaction_read_only` pega um engano, não uma consulta escrita para
//! sair dele: um `SET` no próprio texto o desliga. No `psql`, a `\` abre os comandos do programa, e
//! um deles roda o shell: um texto com ela não roda (`accept`).

use crate::config::{Config, expand};
use crate::worker::BLOCKED;
use crate::{Res, redact};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// O que volta ao modelo da saída de um comando: o começo, se for maior.
const OUT_MAX: usize = 6_000;
/// O texto que o cérebro manda para conferir (uma consulta, um trecho).
const IN_MAX: usize = 100_000;

/// Um comando de conferência, como o operador o escreveu.
#[derive(Debug, Clone, PartialEq)]
pub struct Verify {
    pub name: String,
    /// O que ele confere, para o cérebro escolher.
    pub about: String,
    argv: Vec<String>,
    env: Vec<(String, String)>,
    ext: String,
    secs: u64,
}

/// Os comandos do `config.toml` do operador. Um sem `nome` ou sem `comando` fica fora.
pub fn list(cfg: &Config) -> Vec<Verify> {
    let home = crate::platform::home_dir();
    let Ok(t) = std::fs::read_to_string(cfg.conf_dir.join("config.toml"))
        .map_err(|e| e.to_string())
        .and_then(|s| s.parse::<toml::Table>().map_err(|e| e.to_string()))
    else {
        return Vec::new();
    };
    let s = |v: &toml::Table, k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    t.get("verificar")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_table())
        .filter_map(|v| {
            let argv: Vec<String> = v
                .get("comando")?
                .as_array()?
                .iter()
                .filter_map(|w| w.as_str())
                .map(|w| match &home {
                    Some(h) if w.starts_with('~') => expand(w, h).display().to_string(),
                    _ => w.to_string(),
                })
                .collect();
            Some(Verify {
                name: s(v, "nome").filter(|n| !n.trim().is_empty())?,
                about: s(v, "sobre").unwrap_or_default(),
                argv: Some(argv).filter(|a| !a.is_empty())?,
                env: v
                    .get("ambiente")
                    .and_then(|e| e.as_table())
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                    .collect(),
                ext: s(v, "extensao").unwrap_or_else(|| "txt".into()),
                secs: v
                    .get("prazo_s")
                    .and_then(|x| x.as_integer())
                    .map_or(30, |x| x.clamp(1, 600) as u64),
            })
        })
        .collect()
}

/// O comando `name` da lista, se o texto pode ir para ele: só os comandos do operador, e nem um texto
/// que cita arquivo de segredo nem um com `\` para o `psql`. Devolve o texto como o cartão o mostra e o
/// comando o recebe (`actions::plain_text`).
// ponytail: só o `psql`; `mysql` e `sqlite3` também têm comandos próprios que rodam o shell, e para
// eles a trava é o comando do operador (o README avisa).
pub fn accept(cfg: &Config, name: &str, text: &str) -> Res<(Verify, String)> {
    let v = list(cfg)
        .into_iter()
        .find(|v| v.name == name)
        .ok_or_else(|| format!("{BLOCKED} «{name}» não é um comando de conferência do operador"))?;
    if text.len() > IN_MAX {
        return Err(format!("{BLOCKED} o texto passa de {IN_MAX} bytes").into());
    }
    let text = crate::actions::plain_text(text)?;
    // Só o que parece caminho: `t.key_id` numa consulta não é a chave `*.key`.
    if let Some(w) = text
        .split(|c: char| c.is_whitespace() || "'\"`(),;=".contains(c))
        .filter(|w| w.contains(['/', '\\']) || w.starts_with('.'))
        .find(|w| crate::history::secret(w))
    {
        return Err(format!("{BLOCKED} {w} é arquivo de segredo: o leme não lê").into());
    }
    let psql = |w: &String| w.to_ascii_lowercase().contains("psql");
    if text.contains('\\') && v.argv.iter().any(psql) {
        return Err(format!(
            "{BLOCKED} no psql, a «\\» abre comandos do programa, e o leme não a manda: escreva a \
             consulta sem ela ([0-9] no lugar de \\d, chr(10) no lugar de \\n)"
        )
        .into());
    }
    Ok((v, text))
}

/// Roda o comando `name` com o texto num arquivo (`{arquivo}`), sem shell, numa pasta nova dentro da
/// `run/`, com prazo, e devolve a saída redigida. Só o que `accept` deixa.
pub fn run(cfg: &Config, name: &str, text: &str) -> Res<String> {
    let (v, text) = accept(cfg, name, text)?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = crate::brain::run_dir(cfg)?.join(format!(
        "verificar-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    crate::platform::create_dir_private(&dir)?;
    let out = exec(&v, &dir, &text);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn exec(v: &Verify, dir: &Path, text: &str) -> Res<String> {
    let input = dir.join(format!("entrada.{}", v.ext));
    crate::platform::open_private(
        std::fs::OpenOptions::new().write(true).create_new(true),
        &input,
    )
    .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))?;
    let path = input.display().to_string();
    let argv: Vec<String> = v
        .argv
        .iter()
        .map(|w| w.replace("{arquivo}", &path))
        .collect();
    let log = dir.join("saida.txt");
    let file = std::fs::File::create(&log)?;
    let mut child = crate::git::unguard(&mut crate::platform::program(&argv[0]))
        .args(&argv[1..])
        .envs(v.env.iter().map(|(k, x)| (k, x)))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(file)
        .spawn()
        .map_err(|e| format!("«{}» não rodou: {e}", v.name))?;
    let t0 = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if t0.elapsed() > Duration::from_secs(v.secs) {
            // ponytail: mata só o processo do comando; um que suba outros (um `sh -c`) os deixa
            // órfãos até terminarem. Matar o grupo pede a libc ou o `kill`, que o leme não chama.
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let said = crate::context::cut(said.trim(), OUT_MAX);
    let said = redact::redact(&said).replace(&path, &format!("entrada.{}", v.ext));
    let head = match status {
        None => format!("«{}» passou do prazo de {} s e parou", v.name, v.secs),
        Some(s) if s.success() => format!("«{}» terminou bem", v.name),
        Some(s) => format!(
            "«{}» falhou (saída {})",
            v.name,
            s.code().map_or("sem código".into(), |c| c.to_string())
        ),
    };
    Ok(if said.is_empty() {
        head
    } else {
        format!("{head}:\n{said}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sem `[[verificar]]`, nada roda; com a lista, só os nomes dela, sem shell: o texto vai num
    /// arquivo, e o que o comando escreve volta redigido; o prazo para o comando; um texto que cita
    /// arquivo de segredo não roda.
    #[test]
    fn only_the_operators_commands_run() {
        let cfg = crate::fronts::tests::config("verificar");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        assert!(list(&cfg).is_empty());
        let err = run(&cfg, "sh", "echo oi").unwrap_err().to_string();
        assert!(
            err.starts_with(BLOCKED) && err.contains("não é um comando"),
            "{err}"
        );

        let bin =
            serde_json::Value::from(crate::fake_cli::bin("verify").to_string_lossy()).to_string();
        std::fs::write(
            cfg.conf_dir.join("config.toml"),
            format!(
                r#"
[[verificar]]
nome = "contar"
sobre = "conta as linhas da consulta"
comando = [{bin}, "contar", "{{arquivo}}"]
extensao = "sql"

[[verificar]]
nome = "eco"
comando = [{bin}, "eco", "{{arquivo}}"]
ambiente = {{ SENHA_FALSA = "abc123" }}

[[verificar]]
nome = "lento"
comando = [{bin}, "lento"]
prazo_s = 1

[[verificar]]
nome = "banco"
comando = ["/nao/existe/bin/psql", "-f", "{{arquivo}}"]

[[verificar]]
nome = "banco no container"
comando = [{bin}, "eco", "{{arquivo}}", "sh -c PSQL"]

[[verificar]]
nome = "sem comando"
"#
            ),
        )
        .unwrap();
        let names: Vec<String> = list(&cfg).into_iter().map(|v| v.name).collect();
        assert_eq!(
            names,
            ["contar", "eco", "lento", "banco", "banco no container"]
        );
        // No `psql`, a `\` abre comandos do programa, um deles o shell: não vai, em parte nenhuma do
        // texto. Sem ela, o comando do operador sobe; em outro programa, ela é só texto.
        for name in ["banco", "banco no container"] {
            for text in [
                "\\! ls",
                "SELECT 1 \\g | ls",
                "SELECT 1;\n  \\o x",
                "SELECT E'a\\n'",
            ] {
                let err = run(&cfg, name, text).unwrap_err().to_string();
                assert!(err.contains("no psql"), "{name}: {text}: {err}");
            }
        }
        let err = run(&cfg, "banco", "SELECT 1").unwrap_err().to_string();
        assert!(err.contains("não rodou"), "{err}");
        assert!(run(&cfg, "contar", "SELECT E'a\\n'").is_ok());
        assert_eq!(
            run(&cfg, "contar", "SELECT 1\nFROM t;\n").unwrap(),
            "«contar» terminou bem:\n2 entrada.sql"
        );
        // O texto nunca vira comando: o `;` e o `$(…)` ficam no arquivo.
        let out = run(&cfg, "eco", "SELECT 1; $(touch /tmp/leme-pwn)").unwrap();
        assert!(
            out.starts_with("«eco» falhou (saída 3):\nSELECT 1; $(touch /tmp/leme-pwn)"),
            "{out}"
        );
        assert!(!out.contains("abc123"), "a saída vai redigida: {out}");
        let t0 = Instant::now();
        assert_eq!(
            run(&cfg, "lento", "").unwrap(),
            "«lento» passou do prazo de 1 s e parou"
        );
        assert!(t0.elapsed() < Duration::from_secs(3));
        assert!(run(&cfg, "contar", "SELECT t.key_id FROM t").is_ok());
        // O que o operador aprova é o que ele lê: nada que o terminal obedeça nem que não apareça.
        for c in [
            '\r',
            '\u{1b}',
            '\u{8}',
            '\u{85}',
            '\u{200b}',
            '\u{202e}',
            '\u{2066}',
            '\u{feff}',
            '\u{e0041}',
        ] {
            let err = run(&cfg, "contar", &format!("SELECT 1{c} -- x")).unwrap_err();
            assert!(
                err.to_string().contains("não aparece na tela"),
                "{c:?}: {err}"
            );
        }
        let (_, text) = accept(&cfg, "contar", "SELECT\t1\r\nFROM ação;\r\n").unwrap();
        assert_eq!(text, "SELECT\t1\nFROM ação;\n");
        for refused in [
            ("contar", "SELECT pg_read_file('/srv/loja/.env')"),
            ("contar", "\\i .env.production"),
            ("cat", "SELECT 1"),
            ("contar --help", "SELECT 1"),
        ] {
            let err = run(&cfg, refused.0, refused.1).unwrap_err().to_string();
            assert!(err.starts_with(BLOCKED), "{refused:?}: {err}");
        }
        // Nada fica na `run/` depois.
        let left: Vec<_> = std::fs::read_dir(cfg.data_dir.join("run"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("verificar-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
