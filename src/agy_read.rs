//! O `leme mcp` de uma sessão do `agy` (`leme mcp --regra <regra>`). O `agy` ignora um hook que falha,
//! então ele não recebe ferramenta nativa de leitura, de terminal nem de escrita: lê por aqui, e cada
//! chamada é conferida no núcleo contra a regra da sessão, com o hook ou sem ele.

use crate::Res;
use crate::config::Config;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Acima disto o `agy` 1.6.1 grava o resultado num arquivo que o modelo, sem leitura nativa, não lê
/// (medido: 8.000 bytes chegam inteiros, 12.000 não).
const PAGE: usize = 8_000;
/// O maior arquivo que se lê (cabe qualquer imagem anexada) e o maior resultado de comando que se
/// guarda.
const MAX_BYTES: usize = crate::images::MAX_BYTES;
const MATCHES: usize = 500;
const DEADLINE: Duration = Duration::from_secs(60);

fn schemas() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({"name": name, "description": description,
            "inputSchema": {"type": "object", "properties": properties, "required": required},
            "annotations": {"readOnlyHint": true}})
    };
    let path =
        |what: &str| json!({"type": "string", "description": format!("caminho absoluto {what}")});
    vec![
        tool(
            "ler_arquivo",
            "Lê um arquivo (texto ou imagem) das pastas desta sessão, com o número de cada linha.",
            json!({"caminho": path("do arquivo")}),
            json!(["caminho"]),
        ),
        tool(
            "listar_pasta",
            "Lista o que há numa pasta desta sessão; as subpastas terminam em /.",
            json!({"caminho": path("da pasta")}),
            json!(["caminho"]),
        ),
        tool(
            "procurar_texto",
            "Procura uma expressão regular (git grep) numa pasta ou num arquivo desta sessão. Num \
             repositório, só o que o git acompanha.",
            json!({"texto": {"type": "string", "description": "a expressão regular"},
                "caminho": path("da pasta ou do arquivo"),
                "arquivos": {"type": "string", "description": "só estes, por exemplo *.rs"}}),
            json!(["texto", "caminho"]),
        ),
        tool(
            "historico",
            "Roda um comando de leitura do git (git -C <pasta> …) ou do gh, um por chamada, sem shell: \
             nada de |, && ou redirecionamento.",
            json!({"comando": {"type": "string"}}),
            json!(["comando"]),
        ),
        tool(
            "continuar",
            "O resto do último resultado que veio cortado.",
            json!({}),
            json!([]),
        ),
    ]
}

/// Um servidor por sessão: a regra dela e o que sobrou do último resultado grande.
pub struct Server {
    rule: Value,
    // ponytail: um resto só; dois resultados grandes seguidos sem `continuar` perdem o do primeiro
    rest: String,
}

impl Server {
    pub fn new(rule: Value) -> Server {
        Server {
            rule,
            rest: String::new(),
        }
    }

    /// A conversa leva também as ferramentas do leme; a análise e os trabalhadores, só as de leitura.
    fn whole(&self) -> bool {
        self.rule["ferramentas"]
            .as_array()
            .is_some_and(|t| t.iter().any(|t| t == "mcp__leme__*"))
    }

    pub fn handle(&mut self, cfg: &Config, msg: &Value) -> Option<Value> {
        let reply = |result: Value| {
            msg.get("id")
                .map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}))
        };
        match msg["method"].as_str().unwrap_or_default() {
            "tools/list" => {
                let mut list = schemas();
                if self.whole()
                    && let Value::Array(all) = crate::mcp::tools(cfg)
                {
                    list.extend(all);
                }
                // Sem isto o `agy` só diz o nome e manda ler os parâmetros num arquivo.
                for t in &mut list {
                    t["_meta"] = json!({"antigravity/alwaysLoad": true});
                }
                reply(json!({"tools": list}))
            }
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or_default();
                let args = &msg["params"]["arguments"];
                let mine = schemas().iter().any(|t| t["name"] == name);
                let mut result = if name == "continuar" {
                    text_result(Ok(std::mem::take(&mut self.rest)))
                } else if mine {
                    match self.read(cfg, name, args) {
                        Ok(block) => json!({"content": [block]}),
                        Err(e) => text_result(Err(e.to_string())),
                    }
                } else if self.whole() {
                    crate::mcp::handle(cfg, msg)?["result"].take()
                } else {
                    text_result(Err(format!("{name} não existe nesta sessão")))
                };
                self.page(&mut result);
                reply(result)
            }
            _ => crate::mcp::handle(cfg, msg),
        }
    }

    /// Corta o texto grande no fim de uma linha e guarda o resto para o `continuar`.
    fn page(&mut self, result: &mut Value) {
        let Some(blocks) = result["content"].as_array_mut() else {
            return;
        };
        for b in blocks {
            let Some(text) = b["text"].as_str().filter(|t| t.len() > PAGE) else {
                continue;
            };
            let mut end = PAGE - 200;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let end = text[..end].rfind('\n').map_or(end, |i| i + 1);
            self.rest = text[end..].to_string();
            b["text"] = format!(
                "{}\n[cortado: faltam {} bytes; chame continuar para ver o resto]",
                &text[..end],
                self.rest.len()
            )
            .into();
        }
    }

    fn read(&self, cfg: &Config, name: &str, args: &Value) -> Res<Value> {
        let arg = |k: &str| {
            args[k]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("falta {k}"))
        };
        let text = match name {
            "ler_arquivo" => {
                let file = allowed(arg("caminho")?, &self.rule)?;
                if std::fs::metadata(&file)?.len() > MAX_BYTES as u64 {
                    return Err("o arquivo é grande demais: procure nele com procurar_texto".into());
                }
                let bytes = std::fs::read(&file)?;
                if let Some((kind, _)) = crate::images::sniff(&bytes) {
                    return Ok(
                        json!({"type": "image", "data": crate::images::encode(&bytes), "mimeType": kind}),
                    );
                }
                if bytes.contains(&0) {
                    return Err("arquivo binário".into());
                }
                String::from_utf8_lossy(&bytes)
                    .lines()
                    .enumerate()
                    .map(|(i, l)| format!("{}\t{l}\n", i + 1))
                    .collect()
            }
            "listar_pasta" => {
                let dir = allowed(arg("caminho")?, &self.rule)?;
                let mut names = std::fs::read_dir(dir)?
                    .flatten()
                    .map(|e| {
                        let slash = if e.path().is_dir() { "/" } else { "" };
                        format!("{}{slash}", e.file_name().to_string_lossy())
                    })
                    .collect::<Vec<_>>();
                names.sort();
                names.join("\n")
            }
            "procurar_texto" => self.grep(
                arg("texto")?,
                arg("caminho")?,
                args["arquivos"].as_str().filter(|s| !s.is_empty()),
            )?,
            "historico" => self.history(cfg, arg("comando")?)?,
            _ => return Err(format!("{name} não existe").into()),
        };
        let text = if text.is_empty() {
            "(nada)".into()
        } else {
            text
        };
        Ok(json!({"type": "text", "text": text}))
    }

    /// `git grep`, e cada arquivo achado passa pela mesma conferência da leitura.
    fn grep(&self, pattern: &str, path: &str, only: Option<&str>) -> Res<String> {
        let real = allowed(path, &self.rule)?;
        let (dir, one) = match real.is_dir() {
            true => (real.clone(), None),
            false => (
                real.parent().ok_or("caminho sem pasta")?.to_path_buf(),
                real.file_name().map(|n| n.to_string_lossy().into_owned()),
            ),
        };
        let mut cmd = git();
        cmd.arg("-C")
            .arg(&dir)
            .args(["grep", "-n", "-I", "-z", "-E"]);
        if !crate::history::work_tree(&dir.to_string_lossy()) {
            cmd.arg("--no-index");
        }
        cmd.args(["-e", pattern, "--"]);
        match (&one, only) {
            (Some(file), _) => {
                cmd.arg(format!(":(literal){file}"));
            }
            (None, Some(glob)) => {
                cmd.arg(glob);
            }
            (None, None) => {}
        }
        let (ok, out, err) = run(cmd)?;
        if !ok && !err.trim().is_empty() {
            return Err(format!("o git grep falhou: {}", err.trim()).into());
        }
        let mut seen = std::collections::HashMap::<String, bool>::new();
        let mut found = Vec::new();
        for line in out.lines() {
            let mut parts = line.splitn(3, '\0');
            let (Some(file), Some(n), Some(said)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let full = dir.join(file).display().to_string();
            if !*seen
                .entry(full.clone())
                .or_insert_with(|| allowed(&full, &self.rule).is_ok())
            {
                continue;
            }
            if found.len() == MATCHES {
                found.push(format!(
                    "[mais de {MATCHES} linhas: procure numa pasta menor]"
                ));
                break;
            }
            let said: String = said.chars().take(300).collect();
            found.push(format!("{full}:{n}:{said}"));
        }
        Ok(found.join("\n"))
    }

    /// Um `git` ou um `gh` de leitura: a conferência é a da conversa no Claude Code
    /// (`history::check_read`), e quem executa é o leme, palavra por palavra, sem shell.
    fn history(&self, cfg: &Config, command: &str) -> Res<String> {
        let segments = crate::history::segments(command)?;
        let [(_, one)] = segments.as_slice() else {
            return Err("um comando por chamada: sem |, &&, || nem ;".into());
        };
        crate::history::check_read(command, &self.rule)?;
        let words = crate::history::words_in(one, true)?;
        let mut cmd = match words.first().map(String::as_str) {
            Some("git") => {
                // O `-C` é texto: uma ligação dentro do repositório não leva a outra pasta.
                allowed(&words[2], &self.rule)?;
                git()
            }
            Some("gh") => {
                let prog = std::env::var("LEME_GH").unwrap_or_else(|_| "gh".into());
                crate::platform::program(&prog)
            }
            _ => return Err("só git e gh de leitura".into()),
        };
        cmd.args(&words[1..]);
        let (ok, out, err) = run(cmd)?;
        if crate::history::third_party(one) {
            crate::actions::contaminate(cfg)?;
        }
        Ok(match ok {
            true => out,
            false => format!("{out}\n[falhou] {}", err.trim()),
        })
    }
}

fn text_result(r: Result<String, String>) -> Value {
    let failed = r.is_err();
    let text = r.unwrap_or_else(|e| crate::db::say(&format!("erro: {e}")));
    json!({"content": [{"type": "text", "text": text}], "isError": failed})
}

/// O caminho que a regra deixa ler: numa das pastas, também depois de seguir as ligações, sem segredo,
/// sem `.git` e sem os arquivos de senha que o `agy` protegia sozinho na leitura dele.
fn allowed(path: &str, rule: &Value) -> Result<PathBuf, String> {
    let outside =
        || format!("{path} não se lê: fora das pastas desta sessão, ou arquivo de segredo");
    if !Path::new(path).is_absolute() || !crate::history::readable(path, rule) {
        return Err(outside());
    }
    let real = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let dirs = rule["pastas"].as_array().into_iter().flatten();
    let inside = dirs
        .filter_map(Value::as_str)
        .any(|d| std::fs::canonicalize(d).is_ok_and(|d| real.starts_with(d)));
    if !inside {
        return Err(outside());
    }
    for p in [Path::new(path), real.as_path()] {
        let kept = p.components().any(|c| {
            let c = c.as_os_str().to_string_lossy().to_ascii_lowercase();
            matches!(
                c.as_str(),
                ".git" | "git~1" | ".netrc" | ".npmrc" | ".pypirc"
            )
        });
        if kept || crate::agy::is_secret_path(&p.to_string_lossy()) {
            return Err(format!("{path} é arquivo de segredo: o leme não lê"));
        }
    }
    Ok(real)
}

/// O `git` sem o que um repositório faria ele executar: um repositório sem árvore gravado dentro
/// dele, e o `fsmonitor` do config.
fn git() -> std::process::Command {
    let mut cmd = crate::platform::program("git");
    cmd.args([
        "-c",
        "safe.bareRepository=explicit",
        "-c",
        "core.fsmonitor=false",
    ]);
    cmd
}

/// Roda com prazo e sem a entrada do leme, que é o protocolo: (saiu bem, stdout, stderr).
fn run(mut cmd: std::process::Command) -> Res<(bool, String, String)> {
    let mut child = cmd
        .envs([
            ("GIT_PAGER", "cat"),
            ("PAGER", "cat"),
            ("GH_PAGER", "cat"),
            ("GH_PROMPT_DISABLED", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let drain = |r: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ =
                std::io::Read::read_to_end(&mut std::io::Read::take(r, MAX_BYTES as u64), &mut out);
            String::from_utf8_lossy(&out).into_owned()
        })
    };
    let out = drain(Box::new(child.stdout.take().ok_or("sem stdout")?));
    let err = drain(Box::new(child.stderr.take().ok_or("sem stderr")?));
    let t0 = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if t0.elapsed() > DEADLINE {
            let _ = child.kill();
            let _ = child.wait();
            return Err("o comando passou de 60 s e parou".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok((
        status.success(),
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um arquivo maior que a página chega inteiro pelo `continuar`, e a sessão que só lê não tem as
    /// ferramentas do leme.
    #[test]
    fn a_long_result_comes_in_pages_and_a_reading_session_only_reads() {
        let cfg = crate::fronts::tests::config("agy-read");
        let dir = std::env::temp_dir().join(format!("leme-agy-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("grande.txt");
        std::fs::write(&file, "linha com ação\n".repeat(1_500)).unwrap();
        let mut server = Server::new(json!({"ferramentas": ["Read"], "pastas": [dir]}));
        let mut call = |method: &str, name: &str, args: Value| {
            let msg = json!({"jsonrpc": "2.0", "id": 1, "method": method,
                "params": {"name": name, "arguments": args}});
            server.handle(&cfg, &msg).unwrap()["result"].take()
        };

        let listed = call("tools/list", "", Value::Null);
        let tools = listed["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(
            names,
            [
                "ler_arquivo",
                "listar_pasta",
                "procurar_texto",
                "historico",
                "continuar"
            ]
        );
        assert!(
            tools
                .iter()
                .all(|t| t["_meta"]["antigravity/alwaysLoad"] == true)
        );
        let refused = call("tools/call", "recall", json!({"texto": "x"}));
        assert_eq!(refused["isError"], true, "{refused}");

        let mut got = String::new();
        let mut reply = call("tools/call", "ler_arquivo", json!({"caminho": file}));
        for _ in 0..10 {
            let text = reply["content"][0]["text"].as_str().unwrap().to_string();
            assert!(text.len() <= PAGE, "{}", text.len());
            match text.split_once("\n[cortado: ") {
                Some((page, _)) => got += page,
                None => {
                    got += &text;
                    break;
                }
            }
            reply = call("tools/call", "continuar", json!({}));
        }
        assert_eq!(got.matches("linha com ação").count(), 1_500);
        assert!(
            got.ends_with("1500\tlinha com ação\n"),
            "{}",
            &got[got.len() - 60..]
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
