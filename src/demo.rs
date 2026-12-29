//! `leme serve --demo <pasta>`: o núcleo de verdade com dados sintéticos e um `claude` de mentira
//! que responde sempre o mesmo, para os testes e os prints do app (`.claude/rules/app.md`). Nada sai
//! da pasta: a configuração, o banco e o `claude` ficam nela, e o vigia do gh não roda.
//!
//! O `claude` do demo fala o stream-json do real, com a resposta palavra por palavra como o cérebro a
//! recebe (`--include-partial-messages`). Uma mensagem que fala de fio ou de Slack lê o fio e
//! propõe uma resposta pelo `leme mcp` de verdade (o turno fica contaminado e o cartão aparece); as
//! outras respondem sobre a tabela_pedidos, em markdown (título, tabela, lista de tarefas, código e
//! link). Aprovar o cartão envia pelo enviador de verdade, que
//! sobe este mesmo `claude` e é liberado pelo portão.

use crate::Res;
use crate::chat::Out;
use crate::config::Config;
use crate::{db, platform, tasks, time};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CARDS: &[(&str, &str)] = &[
    (
        "pedidos",
        "# Pedidos duplicados\n\n## Objetivo\n\nA tabela_pedidos não duplica mais linha.\n\n## Estado\n\nA dedup do webhook entrou; falta a importação em lote.\n",
    ),
    (
        "fretes",
        "# Fretes\n\n## Objetivo\n\nCotação pelos correios na tabela_fretes.\n",
    ),
];

const LINKS: &str = "[[ligacao]]\nfrentes = [\"pedidos\", \"fretes\"]\nporque = \"a cotação de frete lê a tabela_pedidos\"\n";
const CARDS_TOML: &str = "criar = \"mcp__cartoes__criar_card\"\nler = \"mcp__cartoes__ler_card\"\n\
    mover = \"mcp__cartoes__mover_card\"\ncomentar = \"mcp__cartoes__comentar_card\"\n";
const ENTITIES: &str = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27\n";

/// `leme _demo-gh <pasta> <args…>` (ou `--banco <pasta> <args…>` nos testes de carga):
/// o `gh` de mentira do demo, em Rust portátil. O acme/loja#32 fica aberto, verde e aprovado até o
/// merge, que o marca como mergeado; e o PR da branch da loja (`feat/importacao`), com o CI
/// rodando, aparece só depois que o trabalho da importação mudou a loja.
pub fn run_gh(args: &[String]) -> Res<()> {
    if args.first().map(String::as_str) == Some("--banco") {
        let state = Path::new(args.get(1).ok_or("_demo-gh --banco <pasta>")?);
        return run_gh_banco(state, args.get(2..).unwrap_or_default());
    }
    let Some((demo_dir, rest)) = args.split_first() else {
        std::process::exit(1);
    };
    let demo_dir = Path::new(demo_dir);
    let pair = (
        rest.first().map(String::as_str),
        rest.get(1).map(String::as_str),
    );
    match pair {
        // O «publicar a versão» lê e escreve no GitHub pela API: a resposta está em `github/`.
        (Some("api"), _) | (Some("run"), Some("rerun")) => {
            crate::fake_github::run(rest);
            Ok(())
        }
        (Some("pr"), Some("view")) => {
            let num = rest.get(2).map(String::as_str).unwrap_or_default();
            let mut state = if Path::new(&format!("merged-{num}")).exists() {
                "MERGED"
            } else {
                "OPEN"
            };
            // Os PRs que a memória do demo cita, mergeados (o selo da conferência).
            let mut merged: Value = Value::Null;
            match num {
                "12" => {
                    state = "MERGED";
                    merged = json!("2026-11-18T14:00:00Z");
                }
                "215" => {
                    state = "MERGED";
                    merged = json!("2026-12-10T16:30:00Z");
                }
                _ => {}
            }
            println!(
                "{}",
                json!({
                    "number": num.parse::<u64>().unwrap_or_default(),
                    "state": state,
                    "createdAt": match num {
                        "91" | "93" => time::iso(time::now_ms()),
                        _ => "2026-11-17T12:00:00Z".into(),
                    },
                    "mergedAt": merged,
                    "headRefOid": "5e1f0c2a9b",
                    "title": match num {
                        "91" => "Importação confere a chave antes de gravar",
                        "93" => "Settings: o backend",
                        _ => "Dedup na importação em lote",
                    },
                    "isDraft": false,
                    "statusCheckRollup": [{"status": "COMPLETED", "conclusion": "SUCCESS"}],
                    "reviewDecision": "APPROVED",
                    "latestReviews": [{"state": "APPROVED"}],
                    "mergeable": "MERGEABLE",
                    "additions": 46,
                    "deletions": 7,
                    "changedFiles": 3
                })
            );
            Ok(())
        }
        (Some("pr"), Some("merge")) => {
            let num = rest.get(2).map(String::as_str).unwrap_or_default();
            std::fs::write(format!("merged-{num}"), "")?;
            Ok(())
        }
        (Some("pr"), Some("list")) => {
            // O trabalho que confere a chave deixa a marca quando muda o código.
            if !demo_dir.join("pr-91").exists() {
                println!("[]");
            } else {
                println!(
                    "{}",
                    json!([{
                        "number": 91,
                        "title": "Importação confere a chave antes de gravar",
                        "state": "OPEN",
                        "createdAt": time::iso(time::now_ms()),
                        "statusCheckRollup": [{"status": "IN_PROGRESS"}],
                        "latestReviews": [],
                        "reviewRequests": []
                    }])
                );
            }
            Ok(())
        }
        _ => std::process::exit(1),
    }
}

/// Modo de carga do `tests/banco.rs`: cada `pr list` traz dois PRs mergeados novos, e `pr view` o
/// retrato de um.
fn run_gh_banco(state: &Path, args: &[String]) -> Res<()> {
    let now = time::minute(time::now_ms(), 0).replace(' ', "T") + ":00Z";
    let pair = (
        args.first().map(String::as_str),
        args.get(1).map(String::as_str),
    );
    match pair {
        (Some("pr"), Some("list")) => {
            let counter = state.join("n");
            let prev: u64 = std::fs::read_to_string(&counter)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(100);
            let n = prev + 2;
            std::fs::write(&counter, n.to_string())?;
            println!(
                "{}",
                json!([
                    {"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"), "mergedAt": now},
                    {"number": n + 1, "url": format!("https://github.com/acme/loja/pull/{}", n + 1), "mergedAt": now}
                ])
            );
            Ok(())
        }
        (Some("pr"), Some("view")) => {
            let num: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or_default();
            println!(
                "{}",
                json!({
                    "number": num,
                    "url": format!("https://github.com/acme/loja/pull/{num}"),
                    "title": "Corrige a tabela_pedidos",
                    "body": "x",
                    "files": [{"path": "src/a.rs"}],
                    "mergedAt": now,
                    "mergeCommit": {"oid": "abc1234000000000000000000000000000000000"},
                    "state": "MERGED",
                    "headRefOid": "abc1234"
                })
            );
            Ok(())
        }
        _ => std::process::exit(1),
    }
}

/// `leme _demo-claude <pasta> <args…>`: o `claude` de mentira do demo, em Rust portátil, falando o
/// mesmo stream-json, `--bg`, `agents --json --all`, `stop`, `mcp list`, trabalhadores e sessões.
pub fn run_claude(args: &[String]) -> Res<()> {
    let Some((demo_dir, rest)) = args.split_first() else {
        std::process::exit(1);
    };
    let demo_dir = Path::new(demo_dir);
    let jobs = demo_dir.join("bg");
    let loja = demo_dir.join("loja");
    let now = time::now_ms();
    let first = rest.first().map(String::as_str);
    let second = rest.get(1).map(String::as_str);

    if first == Some("agents") {
        let ago = |mins: i64| now - mins * 60_000;
        let mut items: Vec<Value> = Vec::new();
        let mut ids: Vec<String> = std::fs::read_dir(&jobs)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_string_lossy()
                    .strip_suffix(".nome")
                    .map(String::from)
            })
            .collect();
        ids.sort();
        for id in ids {
            demo_play(demo_dir, &jobs, &id, now);
            let nome = std::fs::read_to_string(jobs.join(format!("{id}.nome"))).unwrap_or_default();
            let pasta =
                std::fs::read_to_string(jobs.join(format!("{id}.pasta"))).unwrap_or_default();
            let inicio: i64 = std::fs::read_to_string(jobs.join(format!("{id}.inicio")))
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(now);
            let read_i64 = |ext: &str| {
                std::fs::read_to_string(jobs.join(format!("{id}.{ext}")))
                    .ok()
                    .and_then(|s| s.trim().parse::<i64>().ok())
            };
            let mut obj = json!({
                "id": id,
                "sessionId": format!("{id}-0000-4000-8000-000000000000"),
                "kind": "background",
                "cwd": pasta,
                "name": nome,
                "startedAt": inicio
            });
            if jobs.join(format!("{id}.parado")).exists() {
                obj["state"] = "stopped".into();
            } else if read_i64("pergunta").is_some_and(|at| now >= at) {
                obj["state"] = "blocked".into();
                obj["pid"] = 4200.into();
                obj["status"] = "idle".into();
            } else if read_i64("fim").is_some_and(|at| now >= at) {
                obj["state"] = "done".into();
            } else {
                obj["state"] = "working".into();
                obj["pid"] = 4200.into();
                obj["status"] = "busy".into();
            }
            items.push(obj);
        }
        items.push(json!({"id":"d0c0a001","sessionId":"d0c0a001-0000-4000-8000-000000000001","kind":"background","cwd":"/src/loja","name":"dedup da importação em lote","startedAt":ago(25),"state":"blocked","pid":4101,"status":"idle"}));
        items.push(json!({"id":"d0c0a002","sessionId":"d0c0a002-0000-4000-8000-000000000002","kind":"background","cwd":"/src/loja/.claude/worktrees/lote","name":"testes da importação","startedAt":ago(12),"state":"working","pid":4102,"status":"busy"}));
        items.push(json!({"id":"d0c0a003","sessionId":"d0c0a003-0000-4000-8000-000000000003","kind":"interactive","cwd":"/src/loja-admin","name":"revisão do acme/loja#31","startedAt":ago(40),"pid":4103,"status":"busy"}));
        items.push(json!({"id":"d0c0a005","sessionId":"d0c0a005-0000-4000-8000-000000000005","kind":"background","cwd":"/src/fretes","name":"cotação dos correios","startedAt":ago(180),"state":"done"}));
        items.push(json!({"id":"d0c0a006","sessionId":"d0c0a006-0000-4000-8000-000000000006","kind":"background","cwd":"/src/loja","name":"testes do checkout","startedAt":ago(300),"state":"failed"}));
        demo_out(&Value::Array(items).to_string());
        return Ok(());
    }

    if first == Some("stop") {
        let id = rest.get(1).map(String::as_str).unwrap_or_default();
        std::fs::create_dir_all(&jobs)?;
        std::fs::write(jobs.join(format!("{id}.parado")), "")?;
        demo_out(&format!("stopped {id}"));
        return Ok(());
    }

    if first == Some("mcp") && second == Some("list") {
        demo_out("claude.ai Slack: https://mcp.example/slack - ✔ Connected");
        demo_out("cartoes: https://mcp.example/cartoes - ✔ Connected");
        demo_out("claude.ai Notas: https://mcp.example/notas - ! Needs authentication");
        return Ok(());
    }

    if rest.iter().any(|a| a == "--bg") {
        return demo_bg(demo_dir, &jobs, rest, now);
    }

    if rest
        .windows(2)
        .any(|w| w[0] == "--name" && w[1].starts_with("leme"))
    {
        return demo_session();
    }

    if rest.iter().any(|a| a.ends_with(".settings.json")) {
        return demo_worker(demo_dir, &loja, rest);
    }

    demo_brain(&loja, rest)
}

fn demo_out(line: &str) {
    let mut lock = std::io::stdout().lock();
    let _ = writeln!(lock, "{line}");
    let _ = lock.flush();
}

/// A rede do demo cai numa mensagem, e volta quando ela sai de novo.
fn back_online() -> bool {
    std::fs::remove_file("sem-rede.txt").is_ok() || std::fs::write("sem-rede.txt", "").is_err()
}

fn demo_tell(demo_dir: &Path, jobs: &Path, id: &str, msg: &str) {
    let pasta = std::fs::read_to_string(jobs.join(format!("{id}.pasta"))).unwrap_or_default();
    let slug: String = pasta
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let folder = demo_dir.join("claude/projects").join(slug);
    let _ = std::fs::create_dir_all(&folder);
    let conv = folder.join(format!("{id}-0000-4000-8000-000000000000.jsonl"));
    let at = time::iso(time::now_ms());
    let conversation = format!("{id}-0000-4000-8000-000000000000");
    let uuid = std::fs::metadata(&conv).map_or(0, |m| m.len());
    let mut done = None;
    let line = if let Some(said) = msg.strip_prefix("SAID:") {
        json!({"type":"user","timestamp":at,"uuid":format!("{id}-{uuid}"),"sessionId":conversation,"message":{"role":"user","content":said}})
    } else if let Some(tid) = msg.strip_prefix("TOOL:") {
        json!({"type":"assistant","sessionId":id,"message":{"content":[{"type":"tool_use","id":tid,"name":"Bash","input":{"command":"cargo test"}}]}})
    } else if let Some(tid) = msg.strip_prefix("BACK:") {
        json!({"type":"user","sessionId":id,"message":{"content":[{"type":"tool_result","tool_use_id":tid,"content":"ok"}]}})
    } else {
        // Só a fala que fecha a vez é resposta; a do plano e a do meio («MEIO:») são narração.
        let (stop, msg) = match msg.strip_prefix("MEIO:") {
            Some(m) => ("tool_use", m),
            None if msg.starts_with("Plano:") => ("tool_use", msg),
            None => ("end_turn", msg),
        };
        let mut content = vec![json!({"type":"text","text":msg})];
        if stop == "tool_use" {
            // O passo da narração, com a frase que a linha ao vivo mostra.
            let said = msg.lines().rev().find(|l| !l.is_empty()).unwrap_or(msg);
            let said = said
                .split_once(": ")
                .filter(|(a, _)| a.starts_with("Passo "))
                .map_or(said, |(_, b)| b);
            let tid = format!("{id}-{uuid}");
            content.push(json!({"type":"tool_use","id":tid,"name":"Bash","input":{"command":"ls","description":said}}));
            done = Some(
                json!({"type":"user","sessionId":conversation,"message":{"content":[{"type":"tool_result","tool_use_id":tid,"content":"ok"}]}}),
            );
        }
        json!({"type":"assistant","timestamp":at,"uuid":format!("{id}-{uuid}"),"sessionId":conversation,"message":{"stop_reason":stop,"content":content}})
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(conv)
    {
        let _ = writeln!(f, "{line}");
        if let Some(done) = done {
            let _ = writeln!(f, "{done}");
        }
    }
}

fn demo_script(demo_dir: &Path, jobs: &Path, id: &str, now: i64, entries: &[(i64, String)]) {
    let body: String = entries
        .iter()
        .map(|(off, text)| json!({"at": now + off, "text": text}).to_string() + "\n")
        .collect();
    let _ = std::fs::write(jobs.join(format!("{id}.roteiro")), body);
    demo_play(demo_dir, jobs, id, now);
}

fn demo_play(demo_dir: &Path, jobs: &Path, id: &str, now: i64) {
    let path = jobs.join(format!("{id}.roteiro"));
    let Ok(body) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut rest = String::new();
    let total = body.lines().count();
    for (k, line) in body.lines().enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let at = v["at"].as_i64().unwrap_or(0);
        let text = v["text"].as_str().unwrap_or_default();
        if now >= at {
            // A última fala vem depois da entrega, como no de verdade; salvo quando é uma pergunta.
            if k + 1 == total && !jobs.join(format!("{id}.pergunta")).exists() {
                demo_deliver(jobs, id);
            }
            demo_tell(demo_dir, jobs, id, text);
        } else {
            rest.push_str(line);
            rest.push('\n');
        }
    }
    let _ = std::fs::write(&path, rest);
}

/// O trabalho do demo entrega ao leme como o de verdade (`contract.rs`): todo item
/// feito, menos o que depende da «base de homologação», que segue ocupada.
fn demo_deliver(jobs: &Path, id: &str) {
    let Ok(task) = std::fs::read_to_string(jobs.join(format!("{id}.contrato"))) else {
        return;
    };
    let task = Path::new(&task);
    let Ok(c) = crate::contract::load(task) else {
        return;
    };
    let items: Vec<Value> = c
        .itens
        .iter()
        .map(|i| match i.texto.contains("homologação") {
            true => json!({"id": i.id, "estado": "nao_feito", "falta": "a base de homologação está ocupada por outra conferência"}),
            false => json!({"id": i.id, "estado": "feito", "prova": "está na resposta"}),
        })
        .collect();
    let mut delivery = json!({"itens": items});
    if c.itens.iter().any(|i| i.texto == STAGED) {
        delivery["etapas"] = json!([
            "Mostrar o prazo de entrega no resumo do pedido",
            "Avisar o cliente por e-mail quando o prazo mudar"
        ]);
    }
    let _ = crate::contract::deliver(task, c.vez, &delivery);
}

/// O item do trabalho que só faz a primeira parte e declara as outras.
const STAGED: &str = "Gravar o prazo de entrega no pedido";

fn demo_bg(demo_dir: &Path, jobs: &Path, args: &[String], now: i64) -> Res<()> {
    std::fs::create_dir_all(jobs)?;
    // Com a marca tirada da conta (os testes a tiram), a pasta está fechada, como no CLI.
    let trust = std::fs::read_to_string(demo_dir.join("claude/.claude.json")).unwrap_or_default();
    if !trust
        .replace(' ', "")
        .contains("\"hasTrustDialogAccepted\":true")
    {
        eprintln!("Workspace not trusted. Run `claude` in it once and accept the trust prompt.");
        std::process::exit(1);
    }
    let mut name = String::new();
    let mut resume = String::new();
    for w in args.windows(2) {
        if w[0] == "--name" {
            name = w[1].clone();
        } else if w[0] == "--resume" {
            resume = w[1].clone();
        }
    }
    let last = args.last().map(String::as_str).unwrap_or_default();
    let said: String = last.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
    if !resume.is_empty() {
        // Segundos: um trabalho que demora a acordar segura a fila das mensagens dos outros.
        env_sleep("LEME_DEMO_LENTO_ACORDAR");
        let id = resume.split('-').next().unwrap_or(&resume);
        let asked = jobs.join(format!("{id}.pergunta"));
        let waiting = asked.exists();
        let _ = std::fs::remove_file(&asked);
        let _ = std::fs::remove_file(jobs.join(format!("{id}.parado")));
        demo_tell(demo_dir, jobs, id, &format!("SAID:{last}"));
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 3000).to_string())?;
        // As palavras do operador, sem o que o leme pôs em volta delas.
        let said = said.strip_prefix("O operador diz: ").unwrap_or(&said);
        let said = said.split("\n\n(Isto é").next().unwrap_or(said).trim();
        // Uma pergunta sobre o trabalho: ele responde e continua onde estava.
        if said.contains("modelo") {
            let mut reply = "Estou no **Sonnet 5.6**, com esforço alto.".to_string();
            if waiting {
                std::fs::write(&asked, (now + 1500).to_string())?;
                reply += "\n\nVoltando à pergunta: confiro também as pastas ocultas (.git e .claude) ou só as visíveis?\n- Só as visíveis\n- Incluir as ocultas";
            }
            demo_script(demo_dir, jobs, id, now, &[(1200, reply)]);
            demo_out(&format!("woke session {resume} with its saved options"));
            demo_out(&format!("backgrounded · {id}"));
            return Ok(());
        }
        let job_name = std::fs::read_to_string(jobs.join(format!("{id}.nome"))).unwrap_or_default();
        if job_name.contains("settings") {
            std::fs::write(jobs.join(format!("{id}.fim")), (now + 3500).to_string())?;
            demo_script(
                demo_dir,
                jobs,
                id,
                now,
                &[
                    (
                        0,
                        format!(
                            "Anotado: {}. Sigo só com o backend das settings; a tela de configurações fica para outro PR.",
                            said.replace("\n\n", "; ").trim_end_matches('.')
                        ),
                    ),
                    (
                        3000,
                        "Pronto: abri o acme/loja#93 só com o backend das settings, e os testes passam.".into(),
                    ),
                ],
            );
        } else if job_name.contains("fechamento") {
            demo_script(
                demo_dir,
                jobs,
                id,
                now,
                &[
                    (0, "Passo 2: tentando a base de homologação de novo.".into()),
                    (
                        2500,
                        "Revisei o export e achei um defeito: a data sai em mês/dia/ano, em `src/export.rs`. A conferência do fechamento não rodou: a base de homologação está ocupada por outra conferência, nas três tentativas.".into(),
                    ),
                ],
            );
        } else if job_name.contains("confere a chave") {
            demo_script(
                demo_dir,
                jobs,
                id,
                now,
                &[
                    (
                        0,
                        format!(
                            "MEIO:Passo 4: abrindo o PR, ficando com {}.",
                            said.trim_end_matches('.')
                        ),
                    ),
                    (
                        2800,
                        "Pronto: abri o acme/loja#91. A importação confere a chave antes de gravar, e o teste do lote com chave repetida passa.".into(),
                    ),
                ],
            );
        } else {
            demo_script(
                demo_dir,
                jobs,
                id,
                now,
                &[(
                    0,
                    format!(
                        "Anotado: {}. Conferi só as pastas visíveis: README.md, src/ e docs/. Não mudei nada.",
                        said.trim_end_matches('.')
                    ),
                )],
            );
        }
        demo_out(&format!("backgrounded · {id} · {job_name}"));
        return Ok(());
    }
    let count = std::fs::read_dir(jobs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".nome"))
        .count();
    let id = format!("d0c0b00{}", count + 1);
    std::fs::write(jobs.join(format!("{id}.nome")), &name)?;
    let mut pwd = std::env::current_dir()?;
    // Como o CLI: `--worktree <nome>` trabalha numa cópia do repositório, numa branch dela, e reaproveita
    // a que já existe com o nome.
    if let Some(w) = args.windows(2).find(|w| w[0] == "--worktree") {
        let copy = pwd.join(".claude/worktrees").join(&w[1]);
        if !copy.exists() {
            let made = crate::platform::program("git")
                .args(["worktree", "add", "-q", "-b"])
                .arg(format!("worktree-{}", w[1]))
                .arg(&copy)
                .stdin(std::process::Stdio::null())
                .output()?;
            if !made.status.success() {
                return Err("o git não criou a cópia do demo".into());
            }
        }
        pwd = copy;
    }
    std::fs::write(
        jobs.join(format!("{id}.pasta")),
        pwd.to_string_lossy().as_ref(),
    )?;
    std::fs::write(jobs.join(format!("{id}.inicio")), now.to_string())?;
    // Parado num aviso de abertura (os testes o põem): não diz nada.
    if demo_dir.join("claude/jobs").join(&id).exists() {
        demo_out(&format!("Background session {id} started"));
        return Ok(());
    }
    // A tarefa vem na configuração do servidor da entrega, como o Claude Code a recebe.
    if let Some(task) = args
        .windows(2)
        .find(|w| w[0] == "--mcp-config")
        .and_then(|w| std::fs::read_to_string(&w[1]).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| {
            Some(
                v["mcpServers"][crate::contract::SERVER]["args"][2]
                    .as_str()?
                    .to_string(),
            )
        })
    {
        std::fs::write(jobs.join(format!("{id}.contrato")), task)?;
    }
    demo_tell(demo_dir, jobs, &id, &format!("SAID:{last}"));
    if name.contains("arquivo por arquivo") {
        // Uma resposta comprida, para o bloco mostrar o resumo, com a pergunta dele à vista.
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 2000).to_string())?;
        let report = "A raiz da loja tem três itens, e olhei um por um sem mudar nada. ".repeat(12);
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[(
                1500,
                format!("{report}\n\nQuer que eu olhe também as pastas?"),
            )],
        );
    } else if name.contains("contar") {
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 3000).to_string())?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (0, "MEIO:Listando a raiz da loja.".into()),
                (1500, "MEIO:Passo 2: contando os itens.".into()),
                (
                    2900,
                    "Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada."
                        .into(),
                ),
            ],
        );
    } else if name.contains("no resumo do pedido") {
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 3000).to_string())?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (0, "MEIO:Lendo o resumo do pedido.".into()),
                (
                    2900,
                    "O resumo do pedido agora mostra o prazo de entrega, e o teste passa.".into(),
                ),
            ],
        );
    } else if name.contains("prazo de entrega") {
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 3000).to_string())?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (0, "MEIO:Lendo a proposta do prazo de entrega.".into()),
                (
                    2900,
                    "A proposta tem três partes, e fiz a primeira: o prazo de entrega é gravado no pedido, e o teste passa.".into(),
                ),
            ],
        );
    } else if name.contains("fechamento") {
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 3000).to_string())?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (
                    0,
                    "MEIO:Lendo o export dos pedidos.".into(),
                ),
                (
                    2900,
                    "Revisei o export e achei um defeito: a data sai em mês/dia/ano, em `src/export.rs`. A conferência não rodou, porque a base de homologação está ocupada.".into(),
                ),
            ],
        );
    } else if name.contains("settings") {
        std::fs::write(jobs.join(format!("{id}.fim")), (now + 60000).to_string())?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (0, "MEIO:Lendo as settings da loja.".into()),
                (
                    1200,
                    "MEIO:Passo 2: mudando o backend das settings e rodando os testes.".into(),
                ),
                (1500, "TOOL:t1".into()),
                (14000, "BACK:t1".into()),
                (14100, "MEIO:Os testes do backend passaram.".into()),
            ],
        );
    } else if name.contains("conferir") {
        std::fs::write(
            jobs.join(format!("{id}.pergunta")),
            (now + 1500).to_string(),
        )?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (
                    0,
                    "MEIO:Listando as pastas da raiz."
                        .into(),
                ),
                (
                    1400,
                    "Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?\n- Só as visíveis\n- Incluir as ocultas".into(),
                ),
            ],
        );
    } else if name.contains("confere a chave") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(pwd.join("src/importacao.rs"))?;
        f.write_all(b"fn conferir_chave() {}\n// confere a chave antes de gravar\n")?;
        std::fs::create_dir_all(pwd.join("tests"))?;
        std::fs::write(
            pwd.join("tests/importacao.rs"),
            "#[test]\nfn lote_com_chave_repetida() {}\n",
        )?;
        std::fs::write(demo_dir.join("pr-91"), "")?;
        std::fs::write(
            jobs.join(format!("{id}.pergunta")),
            (now + 7000).to_string(),
        )?;
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[
                (
                    0,
                    "MEIO:Procurando onde a importação grava o pedido.".into(),
                ),
                (
                    1800,
                    "MEIO:Passo 2: mudando a importação para conferir a chave antes de gravar.".into(),
                ),
                (
                    3600,
                    "Desvio: o teste do lote não roda sem o banco · uso o banco em memória dos testes"
                        .into(),
                ),
                (
                    5000,
                    "MEIO:Passo 3: escrevendo o teste do lote com chave repetida.".into(),
                ),
                (
                    6900,
                    "O lote de exemplo tem 2 pedidos com a mesma chave e valores diferentes. Fico com o primeiro ou com o último?\n- Ficar com o primeiro\n- Ficar com o último".into(),
                ),
            ],
        );
    } else {
        demo_script(
            demo_dir,
            jobs,
            &id,
            now,
            &[(0, "MEIO:Lendo a raiz da loja.".into())],
        );
    }
    demo_out(&format!("backgrounded · {id} · {name}"));
    Ok(())
}

fn demo_session() -> Res<()> {
    let pwd = std::env::current_dir()?;
    let (mut spent, mut k) = (0u64, 0u64);
    let stdin = std::io::stdin();
    for line in stdin.lock().lines().map_while(Result::ok) {
        k += 1;
        spent += 120;
        let total = spent as f64 / 1000.0;
        if line.contains("control_request") {
            demo_out(
                &json!({"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":total}).to_string(),
            );
            continue;
        }
        if line.contains("vai pausar") {
            demo_out(
                &json!({"type":"assistant","message":{"id":format!("r{k}"),"content":[{"type":"text","text":"Resumo: li a importação em lote e rodei o teste dela na pasta; a conferência da chave faz uma consulta por pedido."}]}}).to_string(),
            );
            demo_out(&json!({"type":"result","is_error":false,"total_cost_usd":total}).to_string());
            continue;
        }
        let said = if line.contains("o webhook repete") {
            "O webhook repete porque o reenvio chega antes da gravação terminar: a dedup confere a chave fora da transação. Rodei o teste do webhook na pasta da loja e ele passa.\n\nO que não foi verificado: o tempo de reenvio do provedor."
        } else {
            "A importação em lote confere a chave pedido a pedido, uma consulta para cada um: no lote de exemplo, 500 consultas. Rodei o teste da importação na pasta da loja e ele passa.\n\nO que não foi verificado: o tempo com o banco de verdade."
        };
        let tools = [
            (
                "Read",
                json!({"file_path": pwd.join("src/importacao.rs").to_string_lossy()}),
            ),
            ("Grep", json!({"pattern": "grava"})),
            (
                "Read",
                json!({"file_path": pwd.join("src/webhook.rs").to_string_lossy()}),
            ),
            ("Bash", json!({"command": "cargo test importacao"})),
        ];
        for (name, input) in tools {
            demo_out(
                &json!({"type":"assistant","message":{"id":format!("a{k}"),"content":[{"type":"tool_use","id":format!("t{k}"),"name":name,"input":input}]}}).to_string(),
            );
            std::thread::sleep(Duration::from_secs(1));
            demo_out(
                &json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":format!("t{k}"),"content":"ok"}]}}).to_string(),
            );
        }
        // O teste segura a resposta, para ela chegar depois da mensagem que ele manda no meio.
        while pwd.with_file_name("segura-a-analise").exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        demo_out(
            &json!({"type":"assistant","message":{"id":format!("b{k}"),"content":[{"type":"text","text":said}]}}).to_string(),
        );
        demo_out(&json!({"type":"result","is_error":false,"total_cost_usd":total}).to_string());
    }
    Ok(())
}

fn env_sleep(var: &str) {
    if let Ok(s) = std::env::var(var)
        && let Ok(secs) = s.trim().parse::<f64>()
        && secs > 0.0
    {
        std::thread::sleep(Duration::from_secs_f64(secs));
    }
}

fn demo_rule_path(settings: &str) -> Option<PathBuf> {
    // `--settings` leva o JSON inline (o cérebro) ou o caminho de um arquivo (os trabalhadores).
    let body = if settings.starts_with('{') {
        settings.to_string()
    } else {
        std::fs::read_to_string(settings).ok()?
    };
    let v: Value = serde_json::from_str(&body).ok()?;
    let cmd = v["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str()?;
    let (_, after) = cmd.split_once(" portao ")?;
    let after = after.trim_end_matches(" || exit 2").trim();
    let inner = after
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .map(|s| s.replace(r"'\''", "'"))
        .or_else(|| {
            after
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(String::from)
        })
        .unwrap_or_else(|| after.to_string());
    Some(PathBuf::from(inner))
}

/// A conferência do demo: confirma os itens da entrega que vieram feitos.
fn demo_review(line: &str) -> String {
    let prompt = serde_json::from_str::<Value>(line).unwrap_or_default()["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let delivery = prompt
        .rsplit_once("<dado>\n")
        .and_then(|(_, d)| serde_json::from_str::<Value>(d.trim_end_matches("\n</dado>")).ok())
        .unwrap_or_default();
    let mut open = false;
    let items: Vec<Value> = delivery["itens"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| match i["estado"] == "feito" {
            true => json!({"id": i["id"], "estado": "confirmado", "conferi": "abri o que a entrega cita"}),
            false => {
                open = true;
                json!({"id": i["id"], "estado": "falta", "conferi": "a entrega diz que não fez", "falta": i["falta"]})
            }
        })
        .collect();
    json!({"itens": items, "fora_dos_itens": [], "saida": if open { "volta" } else { "completo" }})
        .to_string()
}

fn demo_worker(demo_dir: &Path, loja: &Path, args: &[String]) -> Res<()> {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut line = String::new();
    for l in lines.by_ref() {
        let Ok(l) = l else { break };
        if l.contains("mcp_status") {
            demo_out(
                r#"{"type":"control_response","response":{"subtype":"success","request_id":"leme-conectores","response":{"mcpServers":[{"name":"cartoes","status":"connected"},{"name":"claude.ai Slack","status":"connected"}]}}}"#,
            );
            continue;
        }
        line = l;
        break;
    }
    // Sem rede, o Claude Code avisa cada tentativa e insiste por minutos.
    if Path::new("rede-caiu.txt").exists() {
        for i in 1..=2 {
            demo_out(
                &json!({"type":"system","subtype":"api_retry","attempt":i,"error_status":null})
                    .to_string(),
            );
        }
        std::thread::sleep(Duration::from_secs(60));
        return Ok(());
    }
    // O leitor que confere de quem é o id do canal (`slack::resolve`): só os canais do demo existem.
    if line.contains("Você confere um destino do Slack") {
        let said = if line.contains("C0LOJA42") && line.contains("slack_read_thread") {
            "Channel: #loja-suporte (C0LOJA42)\n\nTHREAD: [Ana Lima]\n> > Alguém viu pedido duplicado de novo hoje?\n\nNo thread messages\n"
        } else if line.contains("C0LOJA42") {
            "Channel: #loja-suporte (C0LOJA42)\n\n"
        } else if line.contains("C0GERAL77") {
            "Channel: #geral (C0GERAL77)\n\n"
        } else {
            "channel_not_found"
        };
        demo_out(
            &json!({"type":"user","message":{"content":[{"type":"tool_result","content":said}]}})
                .to_string(),
        );
        demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.001,"result":"ok"}"#);
        return Ok(());
    }
    // A olhada de uma espera: o protótipo do card já ficou pronto.
    if line.contains("Você vigia uma coisa") {
        let card = r#"{"id":12,"url":"https://itens.example.test/c/12"}"#;
        demo_out(
            &json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__cartoes__ler_card","input":{}}]}})
                .to_string(),
        );
        demo_out(
            &json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":card}]}})
                .to_string(),
        );
        let said = r#"{"viu":true,"aconteceu":true,"link":"https://itens.example.test/c/12"}"#;
        demo_out(
            &json!({"type":"result","is_error":false,"total_cost_usd":0.001,"result":said})
                .to_string(),
        );
        return Ok(());
    }
    // O leitor que confere um card antes de propor mexer nele, e de novo no Enter.
    if line.contains("confere um card no leme") {
        let card = r#"{"id":12,"title":"Rodada extra do modelo novo","column":"Em revisão","url":"https://itens.example.test/c/12"}"#;
        demo_out(
            &json!({"type":"user","message":{"content":[{"type":"tool_result","content":card}]}})
                .to_string(),
        );
        demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.001,"result":"ok"}"#);
        return Ok(());
    }
    let settings = args
        .windows(2)
        .find(|w| w[0] == "--settings")
        .map(|w| w[1].as_str())
        .unwrap_or_default();
    let rule = demo_rule_path(settings);
    let marker_dir = std::env::var_os("LEME_DEMO")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| demo_dir.to_path_buf());
    env_sleep("LEME_DEMO_LENTO_ANTES");
    if !marker_dir.join("recusa").exists()
        && let Some(r) = &rule
    {
        let _ = std::fs::write(r.with_extension("usado"), "1\n");
    }
    env_sleep("LEME_DEMO_LENTO_DEPOIS");
    if line.contains("Você escreve as novidades") {
        let said = "- **O que já acabou passa a recolher.** Um clique esconde a lista e ela volta quando você quiser.\n\
                    - **O cartão não some mais ao trocar de assunto.** Ele continua à espera da sua decisão.";
        demo_out(
            &json!({"type":"result","is_error":false,"result":said,"total_cost_usd":0.01})
                .to_string(),
        );
        return Ok(());
    }
    if line.contains("Você é o revisor do leme") {
        std::thread::sleep(Duration::from_millis(1200));
        let said = demo_review(&line);
        demo_out(
            &json!({"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":said}]}}).to_string(),
        );
        demo_out(
            &json!({"type":"result","is_error":false,"result":said,"total_cost_usd":0.08})
                .to_string(),
        );
        return Ok(());
    }
    if args.iter().any(|a| a == "--add-dir") {
        if line.contains("numa ordem que o operador agendou") {
            let said = if line.contains("91") {
                "Novidade: sim\n\n## Resposta direta\n\nO acme/loja#91 foi mergeado às 14:02, e o CI da main ficou verde depois dele."
            } else {
                "Novidade: não\n\n## Resposta direta\n\nAinda é a 1.4.2 no ar; a 1.5.0 está terminando o CI da main."
            };
            std::thread::sleep(Duration::from_secs(1));
            demo_out(
                &json!({"type":"assistant","message":{"id":"wa","content":[{"type":"text","text":said}]}}).to_string(),
            );
            demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.03}"#);
            return Ok(());
        }
        // A pesquisa em segundo plano: outra thread lê o stdin para o interrupt (`/parar`) e para
        // as mensagens do operador no meio (`isReplay`), sincronizando o stdout com um mutex.
        drop(lines);
        let out_lock = Arc::new(Mutex::new(()));
        let emit = {
            let out_lock = out_lock.clone();
            move |s: &str| {
                let _g = out_lock.lock().unwrap();
                demo_out(s);
            }
        };
        let reader_lock = out_lock.clone();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for ctl in stdin.lock().lines().map_while(Result::ok) {
                if ctl.contains("interrupt") {
                    let _g = reader_lock.lock().unwrap();
                    demo_out(
                        r#"{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.1}"#,
                    );
                    std::process::exit(0);
                } else if ctl.contains(r#""type":"user""#)
                    && let Ok(v) = serde_json::from_str::<Value>(&ctl)
                    && let Some(uuid) = v["uuid"].as_str()
                {
                    let _g = reader_lock.lock().unwrap();
                    demo_out(
                        &json!({"type":"user","isReplay":true,"uuid":uuid,"message":{"role":"user","content":"dito"}}).to_string(),
                    );
                }
            }
        });
        let note = |id: usize, text: &str| {
            emit(
                &json!({"type":"assistant","message":{"id":format!("wn{id}"),"content":[{"type":"text","text":text}]}}).to_string(),
            );
        };
        let hold = demo_dir.join("segura-a-pesquisa");
        let tool = |id: usize, name: &str, input: Value, wait_secs: u64| {
            // O teste segura a pesquisa antes da ferramenta: o que se diz a ela fica na fila até ele soltar.
            while hold.exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            emit(
                &json!({"type":"assistant","message":{"id":format!("w{id}"),"content":[{"type":"tool_use","name":name,"input":input}]}}).to_string(),
            );
            std::thread::sleep(Duration::from_secs(wait_secs));
            emit(
                r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#,
            );
        };
        let loja_imp = loja
            .join("src/importacao.rs")
            .to_string_lossy()
            .into_owned();
        let loja_wh = loja.join("src/webhook.rs").to_string_lossy().into_owned();
        // Com `/`: fora de aspas, o portão (e o Git Bash) não aceitam a `\` do Windows.
        let loja_dir = loja.to_string_lossy().replace('\\', "/");
        if line.contains("LONGA") {
            note(
                1,
                "Plano:\n- Entender a pergunta\n- Ler as fontes\n- Conferir\n- Concluir\n\nComeço pelo histórico de hoje.",
            );
            for i in 1..=300 {
                match i % 60 {
                    20 => note(i, "Passo 2: lendo as fontes do dia."),
                    40 => note(i, "Passo 3: conferindo os horários."),
                    _ => {}
                }
                tool(i, "Read", json!({"file_path": loja_imp}), 2);
            }
            return Ok(());
        }
        if line.contains("está na release") {
            note(
                1,
                "Plano:\n- Achar o merge\n- Ler o que ele levou\n- Conferir a release\n\nVou achar o merge da remoção.",
            );
            tool(
                1,
                "Bash",
                json!({"command": "gh pr view 58 -R acme/loja --json state,title,mergedAt"}),
                1,
            );
            note(2, "Passo 2: lendo o que o merge levou.");
            tool(
                2,
                "Bash",
                json!({"command": format!("git -C {loja_dir} log --oneline -5")}),
                1,
            );
            note(
                3,
                "Desvio: o diff do merge não está no clone · leio os commits do PR",
            );
            tool(
                3,
                "Bash",
                json!({"command": "gh api repos/acme/loja/commits/5e1f0c2a9b"}),
                1,
            );
            note(
                4,
                "Sem saída: o commit veio de acme/pagamentos, que o leme não lê.",
            );
            tool(4, "Grep", json!({"pattern": "release"}), 1);
            emit(
                &json!({"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nNão deu para concluir: o merge do acme/loja#58 trouxe um commit de acme/pagamentos, e o leme não lê esse repositório. Próximo passo: dar ao leme a pasta de acme/pagamentos ou perguntar a quem cuida dele.\n\n## O que encontrei\n\nO acme/loja#58 entrou em 09/12; o commit 5e1f0c2 que ele levou é de acme/pagamentos."}]}}).to_string(),
            );
            emit(r#"{"type":"result","is_error":false,"total_cost_usd":0.12}"#);
            return Ok(());
        }
        note(
            1,
            "Plano:\n- Achar onde a importação grava\n- Comparar com o webhook\n- Conferir o PR da dedup\n\nVou procurar onde a importação em lote grava o pedido.",
        );
        tool(1, "Grep", json!({"pattern": "grava"}), 1);
        tool(2, "Read", json!({"file_path": loja_imp}), 1);
        note(
            3,
            "Passo 2: achei a gravação. Agora vou comparar com o webhook, que confere a chave antes.",
        );
        tool(3, "Read", json!({"file_path": loja_wh}), 1);
        tool(
            4,
            "Bash",
            json!({"command": format!("git -C {loja_dir} log --oneline -5")}),
            1,
        );
        note(5, "Passo 3: conferindo o PR da dedup.");
        tool(
            5,
            "Bash",
            json!({"command": "gh pr view 12 -R acme/loja --json state,title,mergedAt"}),
            1,
        );
        emit(
            &json!({"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nA importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook. Mover a conferência para antes da gravação resolve os dois caminhos.\n\n## O que encontrei\n\nO webhook confere a chave em src/webhook.rs:22 antes de gravar; a importação em lote grava primeiro e confere depois, em src/importacao.rs:40-58, então duas linhas com a mesma chave entram quando o arquivo repete um pedido."}]}}).to_string(),
        );
        emit(r#"{"type":"result","is_error":false,"total_cost_usd":0.38}"#);
        return Ok(());
    }

    if marker_dir.join("recusa").exists() {
        demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.01}"#);
        return Ok(());
    }
    if marker_dir.join("erro").exists() {
        demo_out(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"MCP error -32001: Request timed out"}]}}"#,
        );
        demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.01}"#);
        return Ok(());
    }
    if marker_dir.join("muda").exists() {
        demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.01}"#);
        return Ok(());
    }
    let res = r#"{"id":"42","title":"Dedup na importação em lote https://enganoso.example.test/x","url":"https://itens.example.test/c/42"}"#;
    demo_out(
        &json!({"type":"user","message":{"content":[{"type":"tool_result","is_error":false,"content":res}]}}).to_string(),
    );
    let said = if line.contains("leitor de cards") {
        env_sleep("LEME_DEMO_LENTO_LEITOR");
        "SIM card #42"
    } else if line.contains("resume para o painel") && line.contains("acme/loja#91") {
        "A importação confere a chave antes de gravar; o teste do lote com chave repetida passa, e o acme/loja#91 está aberto."
    } else if line.contains("resume para o painel") && line.contains("homologação") {
        "Revisou o export e achou a data em mês/dia/ano. A conferência do fechamento não rodou: a base de homologação está ocupada."
    } else if line.contains("resume para o painel") && line.contains("Anotado") {
        "Conferiu só as pastas visíveis da raiz (README.md, src/ e docs/), como pedido, sem mudar nada."
    } else if line.contains("resume para o painel") && line.contains("prazo de entrega é gravado")
    {
        "Fez a primeira das três partes: o prazo de entrega é gravado no pedido, e o teste passa."
    } else if line.contains("resume para o painel")
        && line.contains("resumo do pedido agora mostra")
    {
        "O resumo do pedido agora mostra o prazo de entrega, e o teste passa."
    } else if line.contains("resume para o painel") {
        "Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada."
    } else {
        "SIM"
    };
    demo_out(
        &json!({"type":"assistant","message":{"id":"w","content":[{"type":"text","text":said}]}})
            .to_string(),
    );
    demo_out(r#"{"type":"result","is_error":false,"total_cost_usd":0.001}"#);
    Ok(())
}

/// Como o modelo: avisado de que outra resposta acabou de pedir a mesma espécie de coisa, e sendo outro pedido, chama
/// de novo (`actions::record`).
fn demo_mcp(exe: &Path, name: &str, args: Value) -> String {
    let said = demo_call(exe, name, &args);
    if said.contains("chame de novo do mesmo jeito") {
        return demo_call(exe, name, &args);
    }
    said
}

fn demo_call(exe: &Path, name: &str, args: &Value) -> String {
    let mut cmd = Command::new(exe);
    crate::platform::no_window(&mut cmd);
    let Ok(mut child) = cmd
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return String::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
        let _ = writeln!(stdin, "{req}");
    }
    let mut line = String::new();
    if let Some(stdout) = child.stdout.take() {
        let mut rd = std::io::BufReader::new(stdout);
        let _ = rd.read_line(&mut line);
    }
    let _ = child.wait();
    line
}

/// `LEME_DEMO_FUSO`: o `fuso_horas` do demo, com que um teste fixa a hora que o núcleo vê. O cérebro de mentira
/// o herda, para falar da mesma hora.
fn demo_tz() -> i64 {
    std::env::var("LEME_DEMO_FUSO")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn demo_brain(loja: &Path, args: &[String]) -> Res<()> {
    let exe = std::env::current_exe()?;
    demo_out(r#"{"type":"system","subtype":"init"}"#);
    let (mut n, spent) = (0u64, std::cell::Cell::new(0u64));
    let step = |n: u64, name: &str| {
        demo_out(
            &json!({"type":"assistant","message":{"id":format!("m{n}{name}"),"usage":{"cache_creation_input_tokens":12,"cache_read_input_tokens":6400},"content":[{"type":"tool_use","name":format!("mcp__leme__{name}"),"input":{}}]}}).to_string(),
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    let say = |n: u64, text: &str| {
        // `LEME_DEMO_LENTO_PENSAR` (segundos): pensa antes de escrever.
        env_sleep("LEME_DEMO_LENTO_PENSAR");
        for w in text.split(' ') {
            demo_out(
                &json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":format!("{w} ")}}}).to_string(),
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        demo_out(
            &json!({"type":"assistant","message":{"id":format!("m{n}t"),"usage":{},"content":[{"type":"text","text":text}]}}).to_string(),
        );
    };
    let end = |cents_milli: u64| {
        let next = spent.get() + cents_milli;
        spent.set(next);
        let total = next as f64 / 1000.0;
        demo_out(
            &json!({"type":"result","is_error":false,"total_cost_usd":total,"usage":{"output_tokens":90}}).to_string(),
        );
    };
    let ctl = |line: &str| {
        let id = serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|v| v["request_id"].as_str().map(String::from))
            .unwrap_or_default();
        demo_out(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{}}}).to_string(),
        );
    };
    // A leitura direta de um conector: a chamada passa pelo portão do cérebro, que é quem marca o
    // turno como contaminado (o hook do Claude Code, aqui feito à mão).
    let rule = args
        .windows(2)
        .find(|w| w[0] == "--settings")
        .and_then(|w| demo_rule_path(&w[1]));
    let reads = |n: u64, tool: &str| {
        demo_out(
            &json!({"type":"assistant","message":{"id":format!("m{n}r"),"usage":{},"content":[{"type":"tool_use","name":tool,"input":{}}]}}).to_string(),
        );
        if let Some(rule) = &rule {
            let mut cmd = Command::new(&exe);
            crate::platform::no_window(&mut cmd);
            if let Ok(mut child) = cmd
                .arg("portao")
                .arg(rule)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = write!(stdin, "{}", json!({"tool_name":tool,"tool_input":{}}));
                }
                let _ = child.wait();
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let re_agenda_count = regex::Regex::new(r"[0-9]+ orde[mn]s? agendadas?").unwrap();
    let re_deploy_id = regex::Regex::new(r"deploy de hoje[^\\]*?(agenda:[a-z0-9]+)").unwrap();
    let re_analise_id = regex::Regex::new(r"análise (s[0-9a-f]+)").unwrap();
    let re_trabalho_id = regex::Regex::new(r"trabalho:[a-z0-9]+").unwrap();
    let re_waiting = regex::Regex::new(r"decisão do operador: (\d+)").unwrap();
    let re_told = regex::Regex::new(
        r"\[leme · (?:cartões que esperam|o turno anterior|trabalhos em curso|ficou sem destino|espera o operador|pedido )[^\]]*\]",
    )
    .unwrap();
    let mut checked = false;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    while let Some(Ok(raw)) = lines.next() {
        if raw.contains("set_model") || raw.contains("apply_flag_settings") {
            ctl(&raw);
            continue;
        }
        if raw.contains("mcp_status") {
            demo_out(
                &json!({"type":"control_response","response":{"subtype":"success","request_id":"x","response":{"mcpServers":[{"name":"cartoes","status":"connected"},{"name":"claude.ai Slack","status":"connected"}]}}}).to_string(),
            );
            continue;
        }
        if raw.contains("control_request") {
            let total = spent.get() as f64 / 1000.0;
            demo_out(
                &json!({"type":"result","is_error":true,"total_cost_usd":total,"usage":{}})
                    .to_string(),
            );
            continue;
        }
        // Só a mensagem e o que vem depois dela: as trocas de antes, que uma sessão nova leva, não
        // escolhem a resposta.
        let line = raw
            .split_once("[leme · fim das trocas")
            .map_or(raw.as_str(), |(_, after)| after);
        let line = line
            .split_once("[leme · outras respostas")
            .map_or(line, |(before, _)| before);
        // O que o leme conta dos cartões, dos trabalhos e dos outros pedidos cita o assunto deles
        // («envio no Slack»), e não é pedido.
        let line = &*re_told.replace_all(line, "");
        // O Claude Code devolve a mensagem quando o modelo a lê, com o uuid da que chegou no meio.
        let uuid = serde_json::from_str::<serde_json::Value>(&raw).map(|v| v["uuid"].clone());
        demo_out(
            &json!({"type":"user","isReplay":true,"uuid":uuid.unwrap_or_default()}).to_string(),
        );
        n += 1;
        // A correção do que outra resposta ainda escreve volta a ela, e o outro assunto sem vaga espera (`brain::JOIN`).
        let mark = match line.contains("na verdade") {
            true => "escreva só [junto: ",
            false => "Se é outro assunto, ou só pergunta como um deles anda, escreva só [junto: ",
        };
        if let Some((_, rest)) = raw.split_once(mark) {
            let of = rest.split(']').next().unwrap_or_default();
            say(n, &format!("[junto: {of}]"));
            end(2);
        } else if line.contains("acabou a análise do pedido") {
            if line.contains("confere de novo") && !std::mem::replace(&mut checked, true) {
                let sid = re_analise_id
                    .captures(line)
                    .and_then(|c| c.get(1))
                    .map_or("", |m| m.as_str());
                step(n, "seguir_analise");
                demo_mcp(
                    &exe,
                    "seguir_analise",
                    json!({"analise":sid,"mensagem":"Confira de novo o que ficou sem medir.","ordem":"investiga na loja"}),
                );
                say(
                    n,
                    "A primeira passada achou a causa; pedi para conferir de novo o que ficou sem medir.",
                );
            } else if line.contains("o webhook repete") {
                say(
                    n,
                    "O webhook repete porque a dedup confere a chave fora da transação: o reenvio chega antes da gravação terminar. O teste do webhook passa; não deu para medir o tempo de reenvio do provedor.",
                );
            } else {
                say(
                    n,
                    "A importação está lenta porque confere a chave pedido a pedido: no lote de exemplo são 500 consultas. O teste da importação passa; não deu para medir com o banco de verdade.",
                );
            }
            end(30);
        } else if line.contains("publica a versão") {
            step(n, "propor_versao");
            demo_mcp(
                &exe,
                "propor_versao",
                json!({"ordem":"publica a versão nova"}),
            );
            say(
                n,
                "Estou juntando o que entrou desde a última versão. O cartão aparece em instantes.",
            );
            end(8);
        } else if line.contains("poderia recolher") {
            step(n, "comecar_trabalho");
            demo_mcp(
                &exe,
                "comecar_trabalho",
                json!({"repo":"acme/leme","nome":"recolher o que já acabou","briefing":"A lista do que já acabou passa a recolher com um clique.","ordem":"isso aqui poderia recolher","motivo":""}),
            );
            say(n, "Entendi: é a lista do que já acabou.");
            end(8);
        } else if line.contains(r#""type":"image""#) {
            let k = line.matches(r#""type":"image""#).count();
            say(
                n,
                &format!("Recebi {k} imagem(ns) junto com a mensagem e olhei antes de responder."),
            );
            end(15);
        } else if line.contains("total está cortado") {
            step(n, "recall");
            say(
                n,
                "O total sai cortado porque a coluna da tela de pedidos tem largura fixa. Corrijo na acme/loja?",
            );
            end(9);
        } else if line.contains("dez leituras") {
            // Uma frase antes de cada leitura: as dez viram um parágrafo só, e nada some.
            for i in 1..=10 {
                say(n, &format!("Vou ver o ponto {i}."));
                step(n, "recall");
            }
            say(
                n,
                "Li os dez pontos: a duplicação está na importação em lote.",
            );
            end(21);
        } else if line.contains("passo a passo") || line.contains("até eu parar") {
            // Texto, ferramentas, a resposta antes de uma que grava, e o fim: tudo fica na tela.
            say(n, "Vou ver o PR da importação.");
            step(n, "recall");
            step(n, "entity");
            step(n, "recall");
            if line.contains("até eu parar") {
                demo_out(
                    &json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"A duplicação voltou pela"}}}).to_string(),
                );
                continue;
            }
            say(
                n,
                "A duplicação voltou pela importação em lote, e não pelo webhook: o lote grava sem conferir a chave.\n\nA correção está no acme/loja#31, que entrou ontem à noite.",
            );
            step(n, "guardar_na_memoria");
            say(n, "Guardei isso para a próxima vez.");
            end(21);
        } else if line.contains("guarda na memória") {
            step(n, "recall");
            step(n, "guardar_na_memoria");
            let fonte = loja.join("CLAUDE.local.md").to_string_lossy().into_owned();
            demo_mcp(
                &exe,
                "guardar_na_memoria",
                json!({"texto":"A consulta de pedidos da loja lê a tabela_pedidos sem UNION e sem HAVING, com um nome de aba por consulta.","fonte":fonte,"ordem":"guarda na memória o essencial"}),
            );
            say(
                n,
                "Li as regras da loja: a consulta de pedidos não usa UNION nem HAVING, e cada consulta leva o nome da aba.",
            );
            end(14);
        } else if line.contains(r#""content":"pode"#) {
            step(n, "comecar_trabalho");
            demo_mcp(
                &exe,
                "comecar_trabalho",
                json!({"repo":"acme/loja","nome":"importação em lote","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.","ordem":"pode","motivo":"o operador aceitou a oferta"}),
            );
            say(
                n,
                "Comecei a corrigir a importação em lote na acme/loja; ele aparece na barra ao lado.",
            );
            end(20);
        } else if line.contains("a partir de agora usa opus") {
            step(n, "mudar_regra");
            demo_mcp(
                &exe,
                "mudar_regra",
                json!({"regra":"implementar","modelo":"opus","ordem":"a partir de agora usa opus","motivo":"o operador pediu"}),
            );
            say(
                n,
                "O que muda código passa a ir no Opus quando você confirmar o cartão com Enter.",
            );
            end(10);
        } else if line.contains("o que está agendado") {
            step(n, "agenda");
            let resp = demo_mcp(&exe, "agenda", json!({}));
            let found = re_agenda_count.find(&resp).map(|m| m.as_str());
            say(
                n,
                &match found {
                    Some(n) => format!("Tem {n}: na barra ao lado, com a próxima vez de cada uma."),
                    None => "Não tem nada agendado.".into(),
                },
            );
            end(8);
        } else if line.contains("cancela a do deploy") {
            step(n, "agenda");
            let resp = demo_mcp(&exe, "agenda", json!({}));
            let id = re_deploy_id
                .captures(&resp)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str())
                .unwrap_or_default();
            step(n, "cancelar_agendada");
            demo_mcp(
                &exe,
                "cancelar_agendada",
                json!({"id":id,"ordem":"cancela a do deploy"}),
            );
            say(n, "Cancelei a conferência do deploy de hoje.");
            end(8);
        } else if line.contains("me lembra") {
            let h = time::minute(time::now_ms() + 3_600_000, demo_tz())[11..].to_string();
            step(n, "agendar");
            demo_mcp(
                &exe,
                "agendar",
                json!({"tipo":"lembrete","nome":"conferir a versão no ar","texto":"conferir a versão no ar","hora":h,"ordem":"me lembra de conferir a versão no ar"}),
            );
            say(
                n,
                &format!("Combinado: às {h} eu te lembro de conferir a versão no ar."),
            );
            end(9);
        } else if line.contains("toda segunda") {
            step(n, "agendar");
            demo_mcp(
                &exe,
                "agendar",
                json!({"tipo":"pesquisa","nome":"PRs parados","texto":"Os PRs do operador na acme/loja abertos há mais de 3 dias, com o CI e o review de cada um. É novidade haver algum.","dias":["seg"],"hora":"09:00","repos":["acme/loja"],"ordem":"toda segunda às 9h, os meus PRs abertos há mais de 3 dias"}),
            );
            say(
                n,
                "Agendei: toda segunda às 9h eu confiro os seus PRs abertos há mais de 3 dias, e só aviso se houver algum.",
            );
            end(9);
        } else if line.contains("de 15 em 15") {
            step(n, "agendar");
            demo_mcp(
                &exe,
                "agendar",
                json!({"tipo":"pesquisa","nome":"deploy de hoje","texto":"A versão no ar da loja subiu da 1.4.2 para a 1.5.0? É novidade a 1.5.0 no ar.","cada_min":15,"ate_achar":true,"repos":["acme/loja"],"ordem":"de 15 em 15 minutos, confere a versão no ar e me chama quando subir"}),
            );
            say(
                n,
                "Agendei: de 15 em 15 minutos eu confiro a versão no ar e te chamo quando a 1.5.0 subir. Acaba sozinho quando subir, ou no fim do dia.",
            );
            end(9);
        } else if line.contains("foi mergeado") {
            step(n, "agendar");
            demo_mcp(
                &exe,
                "agendar",
                json!({"tipo":"pesquisa","nome":"merge do #91","texto":"O acme/loja#91 foi mergeado? É novidade o merge.","cada_min":30,"ate_achar":true,"repos":["acme/loja"],"ordem":"confere se o acme/loja#91 foi mergeado"}),
            );
            say(
                n,
                "Agendei: de 30 em 30 minutos eu confiro o acme/loja#91 e te chamo quando ele for mergeado.",
            );
            end(9);
        } else if line.contains("/fundo") && line.contains("está na release") {
            step(n, "aprofundar");
            demo_mcp(
                &exe,
                "aprofundar",
                json!({"pergunta":"Contexto: a remoção de 09/12 entrou pelo acme/loja#58. Pergunta: ela está na release?","titulo":"A remoção de 09/12 está na release?","repos":["acme/loja"]}),
            );
            say(
                n,
                "Comecei a pesquisa; ela aparece na barra ao lado enquanto roda.",
            );
            end(12);
        } else if line.contains("/fundo") {
            step(n, "aprofundar");
            demo_mcp(
                &exe,
                "aprofundar",
                json!({"pergunta":"Contexto: o lote de hoje gravou pedidos duplicados na tabela_pedidos. Pergunta: por que a importação em lote duplica pedido e o webhook não?","titulo":"Por que a importação em lote duplica pedido e o webhook não?","repos":["acme/loja"]}),
            );
            say(
                n,
                "Comecei a pesquisa; ela aparece na barra ao lado, e o resultado chega aqui.",
            );
            end(12);
        } else if line.contains("na verdade, manda assim") {
            // A correção: tira o cartão que o núcleo disse que espera e propõe o outro no lugar.
            let old: i64 = re_waiting
                .captures(&raw)
                .and_then(|c| c[1].parse().ok())
                .unwrap_or(0);
            step(n, "propor_envio");
            demo_mcp(
                &exe,
                "propor_envio",
                json!({"canal":"C0LOJA42","fio":"1765800000.000100","canal_nome":"loja-suporte","fio_inicio":"Alguém viu pedido duplicado de novo hoje?","texto":"Foi a importação em lote; o PR acme/loja#31 corrige.","motivo":"o operador pediu o texto mais curto","substitui":old}),
            );
            say(
                n,
                "Troquei o texto: o cartão novo, com a sua correção, espera a decisão.",
            );
            end(20);
        } else if line.contains("já avisei por fora") {
            let old: i64 = re_waiting
                .captures(&raw)
                .and_then(|c| c[1].parse().ok())
                .unwrap_or(0);
            step(n, "retirar_cartao");
            demo_mcp(
                &exe,
                "retirar_cartao",
                json!({"id":old,"motivo":"o aviso já saiu por fora"}),
            );
            say(n, "Tirei o cartão do aviso.");
            end(10);
        } else if line.contains("só a Ana") {
            step(n, "propor_envio");
            demo_mcp(
                &exe,
                "propor_envio",
                json!({"canal":"C0LOJA42","canal_nome":"loja-suporte","rotulo":"conversa","texto":"A importação em lote parou de duplicar pedido.\nO acme/loja#31 entrou ontem à noite.\nConfira os seus lotes de hoje antes de reenviar.\nA segunda via do relatório sai amanhã, detalhes em https://itens.example.test/c/90 e com @ana.","motivo":"a Ana pediu o aviso dos lotes"}),
            );
            say(
                n,
                "Propus o aviso abaixo no canal; nada sai sem a sua decisão.",
            );
            end(30);
        } else if line.contains("canal trocado") {
            // O nome é de um canal e o id, de outro: o cartão mostra o do id.
            step(n, "propor_envio");
            demo_mcp(
                &exe,
                "propor_envio",
                json!({"canal":"C0GERAL77","canal_nome":"loja-suporte","texto":"A importação em lote parou de duplicar pedido.","motivo":"o time da loja pediu o aviso"}),
            );
            say(
                n,
                "Propus o aviso abaixo; confira o canal, porque o Slack diz outro nome.",
            );
            end(30);
        } else if line.contains("todo mundo") {
            step(n, "propor_envio");
            demo_mcp(
                &exe,
                "propor_envio",
                json!({"canal":"C0LOJA42","canal_nome":"loja-suporte","rotulo":"conversa","texto":"A importação em lote parou de duplicar pedido.\nO acme/loja#31 entrou ontem à noite.\nConfira os seus lotes de hoje antes de reenviar.\n<!channel> a segunda via do relatório sai amanhã, detalhes em https://itens.example.test/c/90 e com @ana.","motivo":"o time todo precisa saber antes de reenviar"}),
            );
            say(
                n,
                "Propus o aviso abaixo no canal; nada sai sem a sua decisão.",
            );
            end(30);
        } else if line.contains("fio") || line.contains("Slack") || line.contains("slack") {
            reads(n, "mcp__claude_ai_Slack__slack_read_thread");
            step(n, "entity");
            step(n, "propor_envio");
            demo_mcp(
                &exe,
                "propor_envio",
                json!({"canal":"C0LOJA42","fio":"1765800000.000100","canal_nome":"loja-suporte","fio_inicio":"Alguém viu pedido duplicado de novo hoje?","texto":"A duplicação voltou pela *importação em lote*, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar.","motivo":"o time perguntou no fio se era o mesmo erro"}),
            );
            say(
                n,
                "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem a sua decisão.",
            );
            end(42);
        } else if line.contains("mergeia") {
            step(n, "propor_merge");
            demo_mcp(
                &exe,
                "propor_merge",
                json!({"pr":"acme/loja#32","ordem":"mergeia o acme/loja#32","motivo":"o operador mandou mergear; o CI está verde"}),
            );
            say(
                n,
                "Propus o merge do acme/loja#32 no head de agora; digite acme/loja#32 no cartão para aprovar.",
            );
            end(12);
        } else if line.contains("lembra") {
            step(n, "entity");
            demo_mcp(&exe, "entity", json!({"entidade":"pr:215"}));
            say(
                n,
                "Do acme/fretes#215 eu lembro:\n\n- **10/12** · mergeado ✓ · «Tabela de CEP de dezembro» (acme/fretes#215)\n- **15/12** · o CI ficou vermelho depois do merge da main, no teste de prazo (sem selo: veio do CI)",
            );
            end(14);
        } else if line.contains("investiga na loja") {
            let subj = if line.contains("o webhook repete") {
                "webhook repetido"
            } else {
                "importação lenta"
            };
            demo_out(
                &json!({"type":"assistant","message":{"id":format!("m{n}a"),"usage":{},"content":[{"type":"tool_use","name":"mcp__leme__abrir_analise","input":{"repositorio":"acme/loja"}}]}}).to_string(),
            );
            demo_mcp(
                &exe,
                "abrir_analise",
                json!({"repositorio":"acme/loja","assunto":subj,"briefing":"Entender o caso na loja: leia o código e rode os testes, sem mudar nada.","ordem":"investiga na loja"}),
            );
            say(
                n,
                "Abri uma análise na loja: ela lê o código, roda o teste e procura a causa. Eu respondo aqui com o que ela achar.",
            );
            end(10);
        } else if line.contains("consulta genérica") {
            step(n, "pensar_fundo");
            if let Some(Ok(a)) = lines.next() {
                ctl(&a);
            }
            if let Some(Ok(b)) = lines.next() {
                ctl(&b);
            }
            demo_mcp(
                &exe,
                "pensar_fundo",
                json!({"motivo":"a consulta segue as regras do repositório"}),
            );
            step(n, "recall");
            say(
                n,
                "Aqui está a consulta genérica dos pedidos repetidos por chave no período, com o esquema e os parâmetros do painel:\n\n```sql\n-- consulta genérica: pedidos repetidos por chave\nSELECT p.chave AS chave, COUNT(p.id) AS vezes\nFROM loja.tabela_pedidos p\nWHERE p.criado_em >= :inicio AND p.criado_em < :fim\nGROUP BY p.chave\nHAVING COUNT(p.id) > 1\n```",
            );
            end(240);
        } else if line.contains("o card lá") {
            reads(n, "mcp__cartoes__ler_card");
            step(n, "mexer_no_card");
            let mut args = json!({"card":12,"coluna":"Pronto para merge","rotulo":"quadro","ordem":"o card lá","motivo":"ele mandou seguir o card"});
            if line.contains("dispensa") {
                args["texto"] = "Pode dispensar a rodada extra e seguir.".into();
            }
            demo_mcp(&exe, "mexer_no_card", args);
            say(
                n,
                "O cartão está abaixo; nada muda no card sem o seu Enter.",
            );
            end(18);
        } else if line.contains("card") {
            step(n, "recall");
            reads(n, "mcp__cartoes__ler_card");
            step(n, "propor_card");
            demo_mcp(
                &exe,
                "propor_card",
                json!({"quadro":"acme-loja","rotulo":"quadro","alternativa":"acme-dados","texto":"Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.","motivo":"os dois cards da dedup do webhook foram para acme-loja, e a correção é da mesma tabela; a alternativa era acme-dados, que recebe os de relatório"}),
            );
            say(
                n,
                "Propus o card abaixo no quadro acme-loja; nada é criado sem a sua decisão.",
            );
            end(18);
        } else if line.contains("cai no meio")
            && std::fs::File::create_new("caiu-no-meio.txt").is_ok()
        {
            // A rede cai no meio da resposta: o Claude Code emudece, sem aviso nenhum. O teste a religa.
            std::fs::write("rede-caiu.txt", "")?;
            say(n, "Vou conferir a importação da loja.");
            step(
                n,
                if line.contains("guarda") {
                    "guardar_na_memoria"
                } else {
                    "recall"
                },
            );
            demo_out(
                r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"","content":"ok"}]}}"#,
            );
            demo_out(
                &json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"A duplicação voltou pela"}}}).to_string(),
            );
            continue;
        } else if line.contains("cai a rede") && !back_online() {
            demo_out(
                r#"{"type":"result","is_error":true,"total_cost_usd":0,"result":"API Error: Unable to connect to API (ENOTFOUND)"}"#,
            );
        } else if line.contains("trabalho") {
            if line.contains("três trabalhos") {
                // Uma mensagem que vira três: o recibo dela leva aos três.
                for (name, brief) in [
                    (
                        "contar os arquivos",
                        "Conte os arquivos da raiz da loja, sem mudar nada.",
                    ),
                    (
                        "listar a raiz",
                        "Liste os arquivos da raiz da loja, sem mudar nada.",
                    ),
                    (
                        "conferir a raiz",
                        "Confira as pastas da raiz da loja, sem mudar nada; se precisar de uma decisão, pergunte.",
                    ),
                ] {
                    step(n, "comecar_trabalho");
                    demo_mcp(
                        &exe,
                        "comecar_trabalho",
                        json!({"repo":"acme/loja","nome":name,"briefing":brief,"ordem":"começa três trabalhos","motivo":"o operador pediu"}),
                    );
                }
                say(
                    n,
                    "Comecei os três na acme/loja, um para cada pedido. Eu aviso o que terminar ou precisar de você.",
                );
            } else if line.contains("diz ao trabalho") {
                step(n, "tarefa");
                let resp = demo_mcp(&exe, "tarefa", json!({}));
                let id = re_trabalho_id
                    .find(&resp)
                    .map(|m| m.as_str())
                    .unwrap_or_default();
                step(n, "dizer_ao_trabalho");
                demo_mcp(
                    &exe,
                    "dizer_ao_trabalho",
                    json!({"id":id,"texto":"só o backend"}),
                );
                say(
                    n,
                    "Deixei para o trabalho das settings: vai na próxima pausa dele.",
                );
            } else if line.contains("proposta do prazo") {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"prazo de entrega","briefing":"Realize a proposta do prazo de entrega.","ordem":"começa um trabalho","motivo":"o operador pediu",
                        "itens":[{"texto":STAGED,"conferir":"o teste passa"},
                            {"texto":"Mostrar o prazo de entrega no resumo do pedido","depois":true,"pergunta":"em dias úteis ou corridos?"}]}),
                );
                say(n, "Comecei o trabalho do prazo de entrega na acme/loja.");
            } else if line.contains("fechamento") {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"conferência do fechamento","briefing":"Revise o export dos pedidos, rode a conferência do fechamento na base de homologação e diga os números que ela der.","ordem":"começa um trabalho","motivo":"o operador pediu",
                        "itens":[{"texto":"Revisar o export dos pedidos","conferir":"os achados citam o arquivo"},{"texto":"Rodar a conferência na base de homologação","conferir":"a saída do comando"},{"texto":"Dizer os defeitos do export","conferir":"estão na resposta"}]}),
                );
                say(
                    n,
                    "Comecei a conferência do fechamento na acme/loja. São três itens, e eu confiro cada um antes de te trazer.",
                );
            } else if line.contains("settings") {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"settings: backend e tela","briefing":"Mude as settings da loja: o backend e a tela de configurações, com testes, e abra o PR.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(
                    n,
                    "Comecei as settings na acme/loja; o que ele faz aparece na barra ao lado.",
                );
            } else if line.contains("para o trabalho") {
                step(n, "tarefa");
                let resp = demo_mcp(&exe, "tarefa", json!({}));
                let id = re_trabalho_id
                    .find(&resp)
                    .map(|m| m.as_str())
                    .unwrap_or_default();
                step(n, "parar_tarefa");
                demo_mcp(
                    &exe,
                    "parar_tarefa",
                    json!({"id":id,"ordem":"para o trabalho"}),
                );
                say(
                    n,
                    "Parei o trabalho de listar a raiz; ele fica na barra, parado.",
                );
            } else if line.contains("arquivo por arquivo") {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"arquivo por arquivo","briefing":"Explique cada arquivo da raiz da loja, sem mudar nada.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(n, "Comecei a olhar os arquivos na acme/loja, um por um.");
            } else if line.contains("contar") {
                step(n, "comecar_trabalho");
                let made = demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"contar os arquivos","briefing":"Conte os arquivos da raiz da loja, sem mudar nada.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(
                    n,
                    if made.contains("ainda não está liberada") {
                        "O trabalho de contar os arquivos ainda não começou: a pasta da acme/loja não está liberada. O Enter no cartão libera a pasta e começa."
                    } else if made.contains("não começou") {
                        "O trabalho de contar os arquivos parou num aviso antes de começar; dá para tentar de novo ou cancelar aqui."
                    } else {
                        "Comecei a contar os arquivos na acme/loja; o resultado chega aqui quando terminar."
                    },
                );
            } else if line.contains("conferir") {
                // Dois trabalhos abertos ao mesmo tempo têm nomes diferentes.
                let again = if line.contains("de novo") {
                    "conferir a raiz de novo"
                } else {
                    "conferir a raiz"
                };
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":again,"briefing":"Confira as pastas da raiz da loja, sem mudar nada; se precisar de uma decisão, pergunte.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(
                    n,
                    "Comecei a conferir a raiz da acme/loja; se ele precisar de você, pergunta aqui.",
                );
            } else if line.contains("sugira") {
                say(
                    n,
                    "A importação em lote grava antes de conferir a chave, a mesma causa do webhook. Se for para corrigir já, abro um trabalho na acme/loja que confere a chave e abre o PR.",
                );
            } else if line.contains("importação") || line.contains("importacao") {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"importação confere a chave","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste do lote com chave repetida, e abra o PR.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(
                    n,
                    "Comecei a corrigir a importação na acme/loja; o que ele faz aparece na barra ao lado.",
                );
            } else {
                step(n, "comecar_trabalho");
                demo_mcp(
                    &exe,
                    "comecar_trabalho",
                    json!({"repo":"acme/loja","nome":"listar a raiz","briefing":"Liste os arquivos da raiz da loja, sem mudar nada.","ordem":"começa um trabalho","motivo":"o operador pediu"}),
                );
                say(
                    n,
                    "Comecei a listar a raiz da acme/loja; ele aparece na barra ao lado.",
                );
            }
            end(20);
        } else {
            step(n, "entity");
            demo_mcp(&exe, "entity", json!({"entidade":"tabela:tabela_pedidos"}));
            step(n, "recall");
            demo_mcp(
                &exe,
                "recall",
                json!({"texto":"pedidos duplicados importação em lote"}),
            );
            step(n, "recall");
            say(
                n,
                "Voltou, mas **não pelo mesmo motivo**: a dedup da acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.\n\n### Onde está\n\n| PR | o quê | estado |\n|:-|:-|:-|\n| acme/loja#12 | dedup do webhook | mergeado ✓ |\n| acme/loja#31 | dedup da importação | aberto |\n\n### O que falta\n\n- [x] o webhook confere a chave desde 18/11\n- [ ] a importação grava antes de conferir (`src/importacao.rs:40-58`)\n\n```rust\nif existe(&chave)? { return Ok(()); }\n```\n\n> A correção é conferir a chave na mesma transação do lote.\n\nMais no [desenho da importação](https://example.com/loja/importacao).",
            );
            end(31);
        }
    }
    Ok(())
}

fn toml_str(p: &Path) -> String {
    Value::from(p.to_string_lossy()).to_string()
}

/// Monta a pasta do demo e aponta o leme para ela (`LEME_CONFIG`, `LEME_DATA`, `LEME_CLAUDE`,
/// `LEME_GH`). Roda antes de qualquer thread: as variáveis valem para os cérebros e trabalhadores que
/// sobem depois.
pub fn setup(dir: &Path) -> Res<()> {
    let dir = std::path::absolute(dir)?;
    let (conf, data) = (dir.join("config"), dir.join("data"));
    std::fs::create_dir_all(&conf)?;
    std::fs::create_dir_all(data.join("cards"))?;
    let tz = demo_tz();
    std::fs::write(
        conf.join("config.toml"),
        format!(
            "config_dir = {}\nmodelo_sessao = \"sonnet\"\nfuso_horas = {tz}\n",
            toml_str(&dir.join("claude"))
        ),
    )?;
    std::fs::write(conf.join("entities.toml"), ENTITIES)?;
    // Um conector de cards de mentira e um quadro, para o cartão de card.
    std::fs::write(conf.join("cards.toml"), CARDS_TOML)?;
    std::fs::write(conf.join("links.toml"), LINKS)?;
    // Um repositório de mentira, para o agente subir numa pasta do `repos.toml`: um git de verdade,
    // numa branch de trabalho, para o painel mostrar o que o trabalho muda e o PR da branch.
    // Dois núcleos abrindo a mesma pasta disputam o `git init`: sem a loja, o demo segue.
    if let Err(e) = loja(&dir.join("loja")) {
        eprintln!("leme: {e}");
    }
    // `LEME_DEMO_PRIMEIRO=1`: ninguém escolheu pasta nenhuma ainda, e a pasta pessoal é a do demo.
    let home = dir.join("casa");
    let fresh = std::env::var_os("LEME_DEMO_PRIMEIRO").is_some();
    if fresh {
        crate::first::demo_home(&home)?;
    } else {
        let mut repos = format!("\"acme/loja\" = {}\n", toml_str(&dir.join("loja")));
        // `LEME_DEMO_LEME=1`: o repositório do próprio leme está entre as pastas.
        if std::env::var_os("LEME_DEMO_LEME").is_some() {
            let leme = dir.join("leme");
            loja(&leme)?;
            std::fs::write(leme.join("Cargo.toml"), "[package]\nname = \"leme\"\n")?;
            github(&data.join("run"))?;
            repos += &format!("\"acme/leme\" = {}\n", toml_str(&leme));
        }
        std::fs::write(conf.join("repos.toml"), repos)?;
    }
    // A loja já é uma pasta liberada, como a de quem abriu o `claude` nela: sem isto, o cartão de um
    // trabalho do demo seria o de liberar.
    let trust = dir.join("claude").join(".claude.json");
    if !trust.exists() {
        std::fs::create_dir_all(dir.join("claude"))?;
        let loja = crate::trust::name(&dir.join("loja"));
        let leme = crate::trust::name(&dir.join("leme"));
        std::fs::write(
            &trust,
            // `LEME_DEMO_FECHADA=1`: a pasta espera ser liberada.
            json!({"projects": {loja: {"hasTrustDialogAccepted": std::env::var_os("LEME_DEMO_FECHADA").is_none()},
                leme: {"hasTrustDialogAccepted": true}}})
                .to_string(),
        )?;
    }
    for (name, card) in CARDS {
        std::fs::write(data.join("cards").join(format!("{name}.md")), card)?;
    }
    // O motor de voz «instalado» são arquivos vazios; `LEME_DEMO_VOZ=ausente` (ou `falha`) começa sem.
    if std::env::var_os("LEME_DEMO_VOZ").is_none() {
        crate::audio::fake_engines(&data.join("modelos"))?;
    }
    let exe = std::env::current_exe()?;
    let dir_str = dir.to_string_lossy().into_owned();
    let claude = platform::write_wrapper(&dir, "claude", &exe, &["_demo-claude", &dir_str])?;
    let gh = platform::write_wrapper(&dir, "gh", &exe, &["_demo-gh", &dir_str])?;
    // SAFETY: roda no começo do `leme serve`, antes de subir qualquer thread.
    unsafe {
        std::env::set_var("LEME_CONFIG", &conf);
        if fresh {
            std::env::set_var("LEME_CASA", &home);
        }
        std::env::set_var("LEME_DATA", &data);
        std::env::set_var("LEME_CLAUDE", &claude);
        std::env::set_var("LEME_GH", &gh);
        if std::env::var_os("LEME_DEMO").is_none() {
            std::env::set_var("LEME_DEMO", &dir);
        }
    }
    Ok(())
}

/// O GitHub do leme no demo: a última versão é a 0.7.0, e entraram dois PRs na main desde então, com os testes verdes.
/// O que acontece depois do Enter (os pacotes, a release) o teste do app escreve aqui.
fn github(run: &Path) -> Res<()> {
    let put = |url: &str, body: Value| -> Res<()> {
        let path = crate::fake_github::file(run, &format!("repos/acme/leme/{url}"));
        std::fs::create_dir_all(path.parent().unwrap_or(run))?;
        Ok(std::fs::write(path, body.to_string())?)
    };
    let commit = |sha: &str, parent: &str, n: u64, title: &str| {
        json!({"sha": sha, "parents": [{"sha": parent}],
            "commit": {"message": format!("Merge pull request #{n} from acme/x\n\n{title}")}})
    };
    let [head, mid, base] = ["a1", "b2", "c3"].map(|x| x.repeat(20));
    put("releases/latest", json!({"tag_name": "v0.7.0"}))?;
    put("commits?sha=v0.7.0&per_page=1", json!([{"sha": base}]))?;
    put(
        "git/matching-refs/tags/v?per_page=100",
        json!([{"ref": "refs/tags/v0.7.0"}]),
    )?;
    put(
        "commits?per_page=100&page=1",
        json!([
            commit(&head, &mid, 93, "feat: recolher o que já acabou"),
            commit(
                &mid,
                &base,
                91,
                "fix: o cartão não some ao trocar de frente"
            ),
        ]),
    )?;
    let checks: Vec<Value> = ["lint", "test", "app"]
        .iter()
        .map(|n| json!({"name": n, "status": "completed", "conclusion": "success", "id": 1}))
        .collect();
    put(
        &format!("commits/{head}/check-runs?per_page=100"),
        json!({"check_runs": checks}),
    )?;
    // Depois do Enter, o workflow ainda não começou.
    for tag in ["v0.7.1", "v0.8.0"] {
        put(
            &format!("actions/workflows/release.yml/runs?branch={tag}&event=push&per_page=1"),
            json!({"workflow_runs": []}),
        )?;
    }
    Ok(())
}

/// A loja do demo: três arquivos num commit, na branch `feat/importacao`. Uma vez por pasta.
fn loja(dir: &Path) -> Res<()> {
    if dir.join(".git").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::create_dir_all(dir.join("docs"))?;
    std::fs::write(dir.join("README.md"), "# loja\n")?;
    std::fs::write(
        dir.join("src/importacao.rs"),
        "fn importar(lote: &[Pedido]) {\n    for p in lote {\n        gravar(p);\n        conferir(p);\n    }\n}\n",
    )?;
    std::fs::write(
        dir.join("src/webhook.rs"),
        "fn receber(p: Pedido) {\n    if existe(&p.chave) { return; }\n    gravar(&p);\n}\n",
    )?;
    for args in [
        &["init", "-q", "-b", "feat/importacao"][..],
        &["add", "."],
        &["commit", "-qm", "loja"],
    ] {
        let ok = crate::platform::program("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=demo",
                "-c",
                "user.email=demo@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()?
            .status
            .success();
        if !ok {
            return Err(format!("o git da loja do demo falhou em {args:?}").into());
        }
    }
    Ok(())
}

/// Os fatos do demo: o id, o tipo, o texto, há quantos dias, a origem, a fonte e as chaves.
type Seed = (
    i64,
    &'static str,
    &'static str,
    i64,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const FACTS: &[Seed] = &[
    (
        1,
        "correção",
        "PR acme/loja#12 «Dedup do webhook» mergeada em 18/11 (5e1f0c2)",
        28,
        "gh",
        "https://github.com/acme/loja/pull/12",
        &["pr:acme/loja#12", "tabela:tabela_pedidos"],
    ),
    (
        2,
        "decisão",
        "A confirmação do pedido sai pela fila de e-mails no lote antigo, de 500 por vez.",
        62,
        "operador",
        "history.jsonl:4120",
        &["tabela:tabela_pedidos"],
    ),
    (
        3,
        "causa",
        "A importação em lote grava o pedido antes de conferir a chave.",
        6,
        "sessão",
        "projects/loja/a1.jsonl:40-58",
        &["tabela:tabela_pedidos"],
    ),
    (
        4,
        "correção",
        "PR acme/fretes#215 «Tabela de CEP de dezembro» mergeada em 10/12 (9a1c3e7)",
        6,
        "gh",
        "https://github.com/acme/fretes/pull/215",
        &["pr:acme/fretes#215", "tabela:tabela_fretes"],
    ),
    (
        5,
        "estado",
        "O CI do acme/fretes#215 ficou vermelho depois do merge da main, no teste de prazo.",
        1,
        "gh",
        "https://github.com/acme/fretes/actions/runs/7281",
        &["pr:acme/fretes#215"],
    ),
    (
        6,
        "estado",
        "A cotação de frete lê a tabela_fretes de novembro.",
        40,
        "sessão",
        "projects/fretes/b2.jsonl:12",
        &["tabela:tabela_fretes"],
    ),
];

/// Os trechos do demo: o id, há quantos dias, a origem, a pasta e o texto.
const ROUNDS: &[(&str, i64, &str, &str, &str)] = &[
    (
        "demo-1",
        6,
        "sessão",
        "/src/loja",
        "O lote de hoje gravou pedidos duplicados na tabela_pedidos: a importação em lote grava antes de conferir a chave.",
    ),
    (
        "demo-2",
        28,
        "operador",
        "/src/loja",
        "a dedup da https://github.com/acme/loja/pull/12 entrou? o webhook ainda duplica pedido?",
    ),
    (
        "demo-3",
        62,
        "sessão",
        "/src/loja",
        "A confirmação do pedido vai pela fila de e-mails, no lote antigo de 500 por vez; o lote novo fica para depois.",
    ),
    (
        "demo-4",
        6,
        "sessão",
        "/src/fretes",
        "A tabela de CEP de dezembro entrou pela https://github.com/acme/fretes/pull/215; o teste de prazo quebrou depois do merge da main.",
    ),
];

/// A memória do demo: fatos (um que já não vale, no histórico), trechos e as chaves deles, para a
/// tela de memória e o «lembrou N». Os ids são fixos: o demo reaberto não repete nada.
fn memory(cfg: &Config) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let now = time::now_ms();
    let ago = |d: i64| now - d * time::DAY_MS;
    let tx = db::write(&c)?;
    // Cards que já saíram, para o cartão de um novo oferecer os quadros deles. O id antes do 1 não muda o
    // número da primeira proposta do demo.
    for (id, board) in [(-1, "acme-fretes"), (0, "acme-site")] {
        tx.execute(
            "INSERT OR IGNORE INTO proposal(id, ws, kind, args, args_hash, status)
             VALUES(?1, 'geral', 'card', json_object('quadro', ?2), '', 'feita')",
            rusqlite::params![id, board],
        )?;
    }
    for (id, kind, text, days, origin, src, keys) in FACTS {
        let f = db::Fact {
            id: *id,
            kind: (*kind).into(),
            text: (*text).into(),
            valid_from: ago(*days),
            recorded_at: ago(*days),
            origin: (*origin).into(),
            source_ref: Some((*src).into()),
            source_hash: None,
        };
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        db::insert_fact(&tx, &f, &keys, &cfg.extractor)?;
    }
    for (id, days, origin, project, text) in ROUNDS {
        let r = db::Round {
            id: (*id).into(),
            at: ago(*days),
            ws: String::new(),
            origin,
            session: "demo".into(),
            project: (*project).into(),
            src: format!("projects/demo/{id}.jsonl:1"),
            text: (*text).into(),
        };
        db::insert(&tx, &r, &cfg.extractor.extract(text), &cfg.extractor)?;
    }
    let marked = tx
        .prepare("SELECT 1 FROM invalid WHERE kind = 'fato' AND id = '6'")?
        .exists([])?;
    if !marked {
        db::invalidate(&tx, "fato", "6", ago(3), false)?;
    }
    tx.commit()?;
    Ok(())
}

/// O resumo de um merge que chega logo depois de abrir, para a linha de evento aparecer; uma vez por pasta, como
/// um merge de verdade, para o demo reaberto não ver o mesmo merge de novo. Com `LEME_DEMO_PRS`, no
/// lugar do merge, o que mudou nos PRs abertos (`prs_later`); com `LEME_DEMO_RESUMO`, o resumo do dia
/// de quem abre o leme fechado desde ontem; com `LEME_DEMO_PRS=entrou`, a aprovação e o merge de dois
/// PRs que nasceram de um trabalho do leme.
pub fn events_later(cfg: &Config) {
    // `LEME_DEMO_LENTO_ABRIR` (segundos): o núcleo demora a responder, como num disco lento.
    env_sleep("LEME_DEMO_LENTO_ABRIR");
    if std::env::var_os("LEME_DEMO_PRIMEIRO").is_some() {
        return;
    }
    if let Err(e) = memory(cfg) {
        eprintln!("leme serve: a memória do demo falhou: {e}");
    }
    if std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio")
        && let Some(demo) = std::env::var_os("LEME_CLAUDE")
            .map(std::path::PathBuf::from)
            .and_then(|c| c.parent().map(Path::to_path_buf))
        && let Err(e) = full_day(cfg, &demo, true)
    {
        eprintln!("leme serve: o dia cheio do demo falhou: {e}");
    }
    let db = cfg.db_path();
    let day = std::env::var_os("LEME_DEMO_RESUMO").is_some();
    // No dia cheio, o painel também tem o que espera o operador: 2 PRs dele e 30 reviews pedidos.
    let full = std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio");
    let prs = (day || full || std::env::var_os("LEME_DEMO_PRS").is_some()).then(|| cfg.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        if let Some(cfg) = prs {
            if let Err(e) = prs_later(&cfg, day, full) {
                eprintln!("leme serve: os PRs do demo falharam: {e}");
            }
            return;
        }
        let add = || -> Res<()> {
            let c = db::open(&db)?;
            let tx = db::write(&c)?;
            let id = db::next_id(&tx, "event")?;
            tx.execute(
                "INSERT INTO event(id, at, kind, ref, payload) SELECT ?1, ?2, 'resumo', 'acme/loja#31', ?3
                 WHERE NOT EXISTS (SELECT 1 FROM event WHERE ref = 'acme/loja#31')",
                rusqlite::params![
                    id,
                    time::now_ms(),
                    json!({"linha": "desde ontem às 19:07: 1 PR mergeado (acme/loja#31)", "itens": [], "cobre": []})
                        .to_string()
                ],
            )?;
            tx.commit()?;
            Ok(())
        };
        if let Err(e) = add() {
            eprintln!("leme serve: o evento do demo falhou: {e}");
        }
    });
}

/// O vigia de verdade, em duas passadas, com um `gh` de mentira: a primeira grava o estado dos PRs
/// abertos, a segunda vê dois CIs vermelhos e um review pedido, e a conversa ganha a linha deles.
/// Com `day`, a segunda é a da abertura do dia: a anterior foi ontem às 19:07, dois PRs entraram
/// desde então, e a conversa ganha o resumo. O painel dos PRs tem um de cada estado (`Pull`). Uma vez
/// por pasta.
fn prs_later(cfg: &Config, day: bool, full: bool) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let seen: i64 = c.query_row(
        "SELECT count(*) FROM event WHERE kind = 'github'",
        [],
        |r| r.get(0),
    )?;
    if seen > 0 {
        return Ok(());
    }
    let now = time::now_ms();
    // Os que entraram, hoje, a qualquer hora em que o demo rode.
    let today = time::day_start(now, cfg.tz_hours);
    let at = time::iso((now - 2 * 3_600_000).max(today));
    // O trabalho do leme de que nasceram dois PRs: um aprovado, e um aprovado e mergeado.
    let born = std::env::var("LEME_DEMO_PRS").as_deref() == Ok("entrou");
    if born {
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        (t.id, t.kind) = ("trabalho:etiqueta".into(), "trabalho".into());
        (t.title, t.ws) = ("Etiqueta de frete".into(), Some("pedidos".into()));
        (t.state, t.place) = ("pronto".into(), "acme/loja".into());
        t.started_at = now - 3 * 3_600_000;
        t.ended_at = Some(now - 3_600_000);
        t.summary = Some("A etiqueta aparece no resumo do pedido.".into());
        t.prs = [(61, "Etiqueta no resumo"), (62, "Etiqueta no e-mail")]
            .map(|(n, title)| tasks::Pr {
                name: format!("acme/loja#{n}"),
                title: title.into(),
                state: "em revisão".into(),
            })
            .into();
        s.repos = vec!["acme/loja".into()];
        tasks::save(&tasks::path(cfg, &s.task.id), &s)?;
    }
    let mut merged: Vec<(i64, &str)> = if day || full || born {
        vec![
            (28, "Tira a rota antiga de cupons"),
            (29, "Log do lote por pedido"),
        ]
    } else {
        Vec::new()
    };
    if born {
        merged.push((62, "Etiqueta no e-mail"));
    }
    let ana = |minutes: i64| {
        json!({"nodes": [{"author": {"login": "ana"}, "state": "APPROVED",
                          "submittedAt": time::iso((now - minutes * 60_000).max(today))}]})
    };
    let created = time::iso(now - 150 * 60_000);
    let nodes: Vec<serde_json::Value> = merged
        .iter()
        .map(|(n, title)| {
            json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
                   "title": title, "createdAt": created, "mergedAt": at,
                   "repository": {"nameWithOwner": "acme/loja"},
                   "latestReviews": if *n == 62 { ana(130) } else { json!({"nodes": []}) }})
        })
        .collect();
    let view = |n: &str| {
        let (n, title) = merged.iter().find(|m| m.0.to_string() == n)?;
        Some(
            json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
                   "title": title, "body": "", "files": [], "mergedAt": at,
                   "mergeCommit": {"oid": format!("{n}0c0ffee")}})
            .to_string(),
        )
    };
    let pr = |n: i64, title: &str, ci: &str| {
        json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"), "title": title,
               "mergeable": "MERGEABLE", "repository": {"nameWithOwner": "acme/loja"},
               "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": ci}}}]},
               "latestReviews": {"nodes": []}})
    };
    let world = |mine: serde_json::Value,
                 asked: serde_json::Value,
                 merged: &[serde_json::Value]| {
        json!({"data": {"viewer": {"login": "eu"}, "mine": {"nodes": mine}, "asked": {"nodes": asked},
               "merged": {"pageInfo": {"hasNextPage": false}, "nodes": merged}}})
        .to_string()
    };
    let (lote, cep) = ("Dedup da importação em lote", "Prazo de entrega por CEP");
    // Um em revisão, um rascunho e, do trabalho, o que a Ana vai aprovar: nada disso espera o operador.
    let with = |mut mine: Vec<serde_json::Value>, approved: bool| {
        let mut review = pr(34, "Aviso de estoque baixo", "SUCCESS");
        review["reviewRequests"] = json!({"totalCount": 1});
        let mut draft = pr(35, "Cache do catálogo", "PENDING");
        draft["isDraft"] = true.into();
        mine.extend([review, draft]);
        if born {
            let mut p = pr(61, "Etiqueta no resumo", "SUCCESS");
            p["createdAt"] = created.as_str().into();
            p["reviewRequests"] = json!({"totalCount": 1});
            if approved {
                p["latestReviews"] = ana(5);
            }
            mine.push(p);
        }
        for p in &mut mine {
            p["updatedAt"] = time::iso(now - 20 * 60_000).into();
        }
        json!(mine)
    };
    let calm = world(
        with(vec![pr(31, lote, "SUCCESS"), pr(33, cep, "PENDING")], false),
        json!([]),
        &[],
    );
    crate::watch::pass(cfg, |_| Some(calm.clone()))?;
    if day {
        // O leme ficou fechado desde ontem às 19:07.
        let yesterday = time::day_start(now, cfg.tz_hours) - time::DAY_MS + (19 * 60 + 7) * 60_000;
        db::set_cursor(&c, crate::watch::PRS, yesterday as u64, 0)?;
    }
    // Com `LEME_DEMO_PRS=muitos` (e no dia cheio), 30 reviews pedidos em vez de 1, o mais novo primeiro.
    let many = std::env::var("LEME_DEMO_PRS").as_deref() == Ok("muitos")
        || std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio");
    let asked = if many {
        let reviews: Vec<serde_json::Value> = (0..30)
            .map(|i| {
                let mut p = pr(
                    100 + i,
                    &format!("Ajuste {} das entregas", i + 1),
                    "SUCCESS",
                );
                p["updatedAt"] = format!("2026-12-{:02}T10:00:00Z", 30 - i).into();
                p
            })
            .collect();
        json!(reviews)
    } else {
        json!([pr(40, "Frete grátis por região", "SUCCESS")])
    };
    let news = world(
        with(vec![pr(31, lote, "FAILURE"), pr(33, cep, "FAILURE")], true),
        asked,
        &nodes,
    );
    crate::watch::pass(cfg, |a| match a[0] {
        "api" => Some(news.clone()),
        _ => view(a[2]),
    })?;
    // Com `LEME_DEMO_PRS=zera`, o teste resolve tudo quando quiser, criando `data/vigia-zera`: a
    // terceira passada não acha PR nenhum esperando.
    if std::env::var("LEME_DEMO_PRS").as_deref() == Ok("zera") {
        let flag = cfg.data_dir.join("vigia-zera");
        while !flag.exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let empty = world(json!([]), json!([]), &[]);
        crate::watch::pass(cfg, |_| Some(empty.clone()))?;
    }
    Ok(())
}

/// Um trabalho do dia cheio: o id no CLI, a frente, o repositório, o título, o que ele faz agora, os
/// PRs dele (número, título, estado) e os arquivos que mudou.
type Job = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str, &'static str)],
    &'static [(&'static str, u32, u32)],
);

const RUNNING: &[Job] = &[
    (
        "c0ffee01",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#212",
        "Leio o log do teste que falhou.",
        &[(
            "acme/fretes#212",
            "Prazo por região no checkout",
            "CI vermelho",
        )],
        &[("spec/prazo_spec.rb", 4, 2)],
    ),
    (
        "c0ffee02",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#214",
        "Corrijo o arredondamento do prazo.",
        &[(
            "acme/fretes#214",
            "Arredondar o prazo para dias úteis",
            "CI vermelho",
        )],
        &[("app/prazo.rb", 9, 3)],
    ),
    (
        "c0ffee03",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#215",
        "Rodo o teste de prazo de novo.",
        &[(
            "acme/fretes#215",
            "Tabela de CEP de dezembro",
            "CI vermelho",
        )],
        &[],
    ),
    (
        "c0ffee04",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#217",
        "Rodo a suíte inteira.",
        &[("acme/fretes#217", "Frete grátis por região", "CI vermelho")],
        &[("spec/fixtures/frete.yml", 12, 12)],
    ),
    (
        "c0ffee05",
        "pedidos",
        "acme/loja",
        "Importação em lote sem pedido duplicado",
        "Escrevo o teste do lote com chave repetida.",
        &[("acme/loja#91", "Importação confere a chave", "aberto")],
        &[("src/importacao.rs", 18, 6), ("tests/importacao.rs", 42, 0)],
    ),
    (
        "c0ffee06",
        "pedidos",
        "acme/loja",
        "Revisão do acme/loja#88",
        "Leio o diff: 9 arquivos.",
        &[("acme/loja#88", "Carrinho guarda o CEP", "em revisão")],
        &[],
    ),
    (
        "c0ffee07",
        "pedidos",
        "acme/admin",
        "Filtro de pedidos por status no admin",
        "Ajusto a consulta do filtro.",
        &[("acme/admin#35", "Filtro por status", "aberto")],
        &[("app/filtros.rb", 21, 4), ("app/views/pedidos.erb", 6, 1)],
    ),
    (
        "c0ffee08",
        "pedidos",
        "acme/loja",
        "Cupom com validade no fuso certo",
        "Rodo os testes do cupom.",
        &[(
            "acme/loja#89",
            "Pedido dividido mantém a nota",
            "em revisão",
        )],
        &[("src/cupom.rs", 7, 2)],
    ),
    (
        "c0ffee09",
        "geral",
        "acme/loja",
        "Subir o Ruby para 3.4",
        "Corrijo 3 avisos de depreciação.",
        &[("acme/loja#92", "Ruby 3.4", "aberto")],
        &[
            ("Gemfile.lock", 64, 58),
            (".ruby-version", 1, 1),
            ("Gemfile", 2, 2),
            ("app/busca.rb", 6, 6),
            ("app/frete.rb", 3, 3),
            ("config/puma.rb", 2, 1),
            ("Dockerfile", 1, 1),
        ],
    ),
    (
        "c0ffee0a",
        "geral",
        "acme/admin",
        "Logs da importação sem dado pessoal",
        "Procuro onde o log grava o e-mail.",
        &[("acme/admin#34", "Busca por CPF mascarado", "em revisão")],
        &[],
    ),
    (
        "c0ffee0b",
        "fretes",
        "acme/fretes",
        "Cache da cotação por CEP",
        "Meço a cotação antes do cache.",
        &[
            ("acme/fretes#216", "Log da cotação com o CEP", "em revisão"),
            ("acme/fretes#213", "Timeout da transportadora", "em revisão"),
        ],
        &[("app/cotacao.rb", 30, 5)],
    ),
    (
        "c0ffee0c",
        "geral",
        "acme/loja",
        "Revisão do acme/loja#90",
        "Escrevo a revisão.",
        &[
            ("acme/loja#90", "Mensagem de erro do cupom", "em revisão"),
            ("acme/loja#87", "Imagem do produto em WebP", "em revisão"),
        ],
        &[],
    ),
];

/// O trabalho que para numa pergunta, com as opções.
const ASKING: (&str, &str) = (
    "c0ffee03",
    "O teste de prazo falha porque a tabela de CEP de dezembro mudou. Atualizo a fixture do teste ou corrijo o cálculo do prazo?\n- Atualizar a fixture\n- Corrigir o cálculo",
);

/// As tarefas que terminaram hoje: o id, o tipo, a frente, o título, o resumo, há quantos minutos e
/// os PRs mergeados.
type Ended = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
    &'static [&'static str],
);

const ENDED: &[Ended] = &[
    (
        "trabalho:d1",
        "trabalho",
        "pedidos",
        "Paginação da lista de pedidos",
        "acme/loja#84 mergeado; os testes passaram.",
        200,
        &[
            "acme/loja#60 Paginação da lista de pedidos",
            "acme/loja#63 Dependências da loja",
            "acme/loja#66 Teste do checkout estável",
        ],
    ),
    (
        "trabalho:d2",
        "trabalho",
        "fretes",
        "Reajuste das tabelas de frete de dezembro",
        "acme/fretes#209 mergeado e no ar desde 14:10.",
        180,
        &[
            "acme/fretes#190 Remover a cotação antiga",
            "acme/fretes#193 Prazo por região",
            "acme/fretes#196 Índice da tabela de CEP",
        ],
    ),
    (
        "trabalho:d3",
        "trabalho",
        "geral",
        "Remover a cotação antiga",
        "acme/loja#41 mergeado; nada mais chama a rota.",
        160,
        &[
            "acme/admin#22 Exportar pedidos em CSV",
            "acme/admin#25 Reajuste de dezembro",
            "acme/admin#28 Texto do e-mail de envio",
        ],
    ),
    (
        "trabalho:d4",
        "trabalho",
        "pedidos",
        "Exportar pedidos em CSV",
        "acme/admin#33 mergeado.",
        140,
        &[
            "acme/fretes#199 Rota antiga do relatório",
            "acme/loja#69 Validade do cupom no admin",
            "acme/admin#31 Cache do catálogo",
        ],
    ),
    (
        "trabalho:d5",
        "trabalho",
        "geral",
        "Atualizar as dependências da loja",
        "acme/loja#86 mergeado; 14 pacotes.",
        120,
        &[
            "acme/fretes#202 Botão de reenviar nota",
            "acme/loja#72 Ordem dos fretes na tela",
        ],
    ),
    (
        "trabalho:d6",
        "trabalho",
        "fretes",
        "Prazo de entrega por região",
        "acme/fretes#205 mergeado.",
        100,
        &[
            "acme/admin#36 Aviso de estoque baixo",
            "acme/fretes#205 Fuso do relatório diário",
        ],
    ),
    (
        "pesquisa:q3",
        "pesquisa",
        "fretes",
        "Por que a cotação passa de 3 s?",
        "A consulta de CEP não usa índice; o cache resolve (trabalho rodando).",
        90,
        &[],
    ),
    (
        "pesquisa:q4",
        "pesquisa",
        "geral",
        "A fila de e-mails atrasou hoje?",
        "Não: o maior atraso foi de 40 s, às 09:12.",
        80,
        &[],
    ),
    (
        "pesquisa:q5",
        "pesquisa",
        "pedidos",
        "Quem ainda usa a rota antiga de pedidos?",
        "Só o relatório semanal; o acme/admin#31 troca.",
        70,
        &[],
    ),
    (
        "card:k1",
        "card",
        "fretes",
        "Card: cotação lenta acima de 3 s",
        "card criado e conferido: Fretes › Backlog",
        60,
        &[],
    ),
    (
        "card:k2",
        "card",
        "pedidos",
        "Card: nota fiscal some no pedido dividido",
        "card criado e conferido: Pedidos › Backlog",
        50,
        &[],
    ),
    (
        "mensagem:s1",
        "mensagem",
        "pedidos",
        "Mensagem no #pedidos-ops",
        "enviado e conferido em #pedidos-ops",
        40,
        &[],
    ),
];

/// O dia cheio (`LEME_DEMO_DIA=cheio`): 12 trabalhos rodando (um pede você), 2 pesquisas rodando, 12
/// tarefas terminadas hoje, uma que falhou e uma parada, 30 PRs, e a conversa de antes: 4 fins e o
/// pedido que subiu 4 trabalhos. Tudo pelos caminhos de verdade: os arquivos das tarefas, o `claude
/// agents` do demo com os transcripts, os eventos do banco e a `tela.jsonl`. Uma vez por pasta;
/// `spawn` sobe as duas pesquisas como processos (`leme pesquisa`), que param com o núcleo.
pub fn full_day(cfg: &Config, demo: &Path, spawn: bool) -> Res<()> {
    let marker = cfg.data_dir.join("dia-cheio");
    if marker.exists() {
        return Ok(());
    }
    let (bg, now) = (demo.join("bg"), time::now_ms());
    std::fs::create_dir_all(&bg)?;
    std::fs::create_dir_all(tasks::dir(cfg))?;
    let today = time::day_start(now, cfg.tz_hours);
    let ago = |mins: i64| (now - mins * 60_000).max(today + 60_000);
    let c = db::open(&cfg.db_path())?;
    let pr = |name: &str, title: &str, state: &str| tasks::Pr {
        name: name.into(),
        title: title.into(),
        state: state.into(),
    };

    for (id, kind, ws, title, summary, mins, prs) in ENDED {
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        (t.id, t.kind, t.title, t.ws) = (
            id.to_string(),
            kind.to_string(),
            title.to_string(),
            Some(ws.to_string()),
        );
        t.state = "pronto".into();
        t.place = "acme/loja".into();
        t.started_at = ago(mins + 12);
        t.ended_at = Some(ago(*mins));
        t.summary = Some(summary.to_string());
        t.text = Some(format!("## Resposta direta\n\n{summary}"));
        t.cost = Some(0.05);
        t.prs = prs
            .iter()
            .filter_map(|p| p.split_once(' '))
            .map(|(n, title)| pr(n, title, "mergeado"))
            .collect();
        if *kind == "pesquisa" {
            for (label, kind) in [
                ("src/cotacao.rb", "arquivo"),
                ("acme/fretes#209", "pr"),
                ("histórico", "historico"),
            ] {
                t.sources.push(tasks::Source {
                    label: label.into(),
                    kind: kind.into(),
                    note: None,
                });
            }
        }
        // O trabalho que acabou ainda conversa: a sessão dele existe, terminada.
        if let Some(n) = id.strip_prefix("trabalho:d") {
            let cli = format!("c0ffeed{n}");
            let pasta = demo.join("repos/acme/loja").display().to_string();
            for (ext, text) in [
                ("nome", title.to_string()),
                ("pasta", pasta.clone()),
                ("inicio", ago(mins + 12).to_string()),
                ("fim", ago(*mins).to_string()),
            ] {
                std::fs::write(bg.join(format!("{cli}.{ext}")), text)?;
            }
            let session = format!("{cli}-0000-4000-8000-000000000000");
            let slug = pasta.replace(|ch: char| !ch.is_ascii_alphanumeric(), "-");
            let folder = demo.join("claude/projects").join(slug);
            std::fs::create_dir_all(&folder)?;
            let said = json!({"type": "assistant", "timestamp": time::iso(ago(*mins)), "uuid": format!("{cli}-fim"),
                "sessionId": session, "message": {"stop_reason": "end_turn",
                "content": [{"type": "text", "text": s.task.text}]}});
            std::fs::write(folder.join(format!("{session}.jsonl")), format!("{said}\n"))?;
            s.conversa = Some(session);
            (s.cli, s.pasta, s.pergunta) = (Some(cli), Some(pasta), Some(title.to_string()));
        }
        tasks::save(&tasks::path(cfg, id), &s)?;
        tasks::record_end(cfg, &c, &s)?;
    }
    for (id, state, title, summary) in [
        (
            "trabalho:f1",
            "falhou",
            "Testes de carga do checkout",
            "O ambiente de carga não respondeu; parou sem mexer em nada.",
        ),
        (
            "trabalho:x1",
            "parado",
            "Refatorar a busca",
            "parou a seu pedido",
        ),
    ] {
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        (t.id, t.kind, t.title, t.state) =
            (id.into(), "trabalho".into(), title.into(), state.into());
        (t.ws, t.place) = (Some("geral".into()), "acme/loja".into());
        (t.started_at, t.ended_at) = (ago(300), Some(ago(290)));
        t.summary = Some(summary.into());
        tasks::save(&tasks::path(cfg, id), &s)?;
        tasks::record_end(cfg, &c, &s)?;
    }

    // `LEME_DEMO_PEDEM=N`: N trabalhos pedem você (o de sempre e mais N-1), para ver várias perguntas juntas.
    let mut more = std::env::var("LEME_DEMO_PEDEM")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .saturating_sub(1);
    for (i, (cli, ws, repo, title, doing, prs, files)) in RUNNING.iter().enumerate() {
        let asks = *cli == ASKING.0
            || (more > 0 && {
                more -= 1;
                true
            });
        let pasta = demo.join("repos").join(repo).display().to_string();
        let started = ago(25 + 4 * i as i64);
        std::fs::write(bg.join(format!("{cli}.nome")), title)?;
        std::fs::write(bg.join(format!("{cli}.pasta")), &pasta)?;
        std::fs::write(bg.join(format!("{cli}.inicio")), started.to_string())?;
        // O que ele disse: o que faz agora (ou a pergunta), no transcript do CLI.
        let session = format!("{cli}-0000-4000-8000-000000000000");
        let slug: String = pasta
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect();
        let folder = demo.join("claude/projects").join(slug);
        std::fs::create_dir_all(&folder)?;
        let mut said = vec![doing.to_string()];
        if asks {
            said.push(ASKING.1.into());
            std::fs::write(bg.join(format!("{cli}.pergunta")), now.to_string())?;
        }
        let lines: String = said
            .iter()
            .map(|text| {
                json!({"type": "assistant", "timestamp": "2026-12-16T12:00:00Z", "sessionId": session,
                    "message": {"content": [{"type": "text", "text": text}]}})
                .to_string()
                    + "\n"
            })
            .collect();
        std::fs::write(folder.join(format!("{session}.jsonl")), lines)?;
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        t.id = format!("trabalho:w{:02}", i + 1);
        (t.kind, t.title, t.ws) = ("trabalho".into(), title.to_string(), Some(ws.to_string()));
        (t.state, t.place, t.started_at) = ("rodando".into(), repo.to_string(), started);
        t.progress = Some(doing.to_string());
        t.prs = prs.iter().map(|(n, title, st)| pr(n, title, st)).collect();
        t.files = files
            .iter()
            .map(|(f, add, del)| tasks::Changed {
                file: f.to_string(),
                add: *add,
                del: *del,
                generated: false,
            })
            .collect();
        (s.cli, s.conversa, s.pasta) = (Some(cli.to_string()), Some(session), Some(pasta));
        s.repos = vec![repo.to_string()];
        s.pergunta = Some(title.to_string());
        tasks::save(&tasks::path(cfg, &s.task.id), &s)?;
        tasks::record_start(cfg, &c, &s, "comecei")?;
    }

    // As duas pesquisas rodando: processos de verdade, com o `claude` do demo lendo por minutos.
    for (ws, title) in [
        ("geral", "O pico de erro 500 das 11h veio do deploy?"),
        ("pedidos", "Quantos pedidos ficaram sem nota ontem?"),
    ] {
        if spawn {
            let turn = json!({"ws": ws, "nucleo": std::process::id()});
            crate::research::start(
                cfg,
                &format!("LONGA: {title}"),
                Some(title),
                &["acme/loja"],
                false,
                false,
                &turn,
            )?;
        } else {
            let mut s = tasks::Saved::default();
            let t = &mut s.task;
            t.id = tasks::new_id("pesquisa", now + i64::from(ws == "geral"));
            (t.kind, t.title, t.ws) = ("pesquisa".into(), title.into(), Some(ws.into()));
            (t.state, t.place, t.started_at) = ("rodando".into(), "acme/loja".into(), now);
            tasks::save(&tasks::path(cfg, &s.task.id), &s)?;
        }
    }

    // A conversa de antes: 4 fins, o pedido que subiu 4 trabalhos e os começos deles, como a tela os
    // gravou.
    let events = crate::chat::events_after(cfg, &c, 0)?;
    let event = |reference: &str| {
        events
            .iter()
            .find(|o| matches!(o, Out::Event { reference: r, .. } if r == reference))
            .cloned()
    };
    let mut screen: Vec<Out> = ["trabalho:d1", "trabalho:d3", "pesquisa:q4", "trabalho:d5"]
        .iter()
        .filter_map(|r| event(r))
        .collect();
    screen.push(Out::Mine {
        text: "corrige o CI vermelho dos PRs de frete abertos hoje".into(),
        id: None,
        images: vec![],
        ws: String::new(),
    });
    screen.push(Out::Route {
        ws: "geral".into(),
        why: "continua".into(),
        line: String::new(),
        back: None,
    });
    let tools: Vec<String> = [
        "acme/fretes#212",
        "acme/fretes#214",
        "acme/fretes#215",
        "acme/fretes#217",
    ]
    .iter()
    .map(|p| format!("conferiu {p}"))
    .chain(std::iter::repeat_n("subiu um trabalho".to_string(), 4))
    .collect();
    screen.push(Out::Text {
        ws: "geral".into(),
        text: "Subi 4 trabalhos, um por PR com CI vermelho. Daqui eu só aviso o que terminar ou precisar de você; o resto fica na barra ao lado.".into(),
        brief: false,
    });
    screen.push(Out::Done {
        ws: "geral".into(),
        tools,
        line: "conferiu 4 PRs · subiu 4 trabalhos · 2,1 s · US$ 0,031".into(),
        work: "conferiu 4 PRs · subiu 4 trabalhos".into(),
        secs: 2.1,
        cost: 0.031,
        deep: vec![],
        memory: vec![],
        interrupted: false,
        contaminated: false,
        error: None,
    });
    screen.extend((1..=4).filter_map(|i| event(&format!("trabalho:w{i:02}"))));
    let lines: String = screen
        .iter()
        .map(|o| serde_json::to_string(o).map(|l| l + "\n"))
        .collect::<Result<_, _>>()?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(cfg.data_dir.join(crate::chat::SCREEN))?;
    f.write_all(lines.as_bytes())?;
    std::fs::write(marker, "")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Chat;
    use crate::fronts::tests::config;

    /// O dia cheio chega ao painel como o uso de verdade o deixaria: 14 rodando, 12 prontas, uma que
    /// falhou e uma parada, 30 PRs; e a conversa de antes volta da `tela.jsonl`. Montar de novo não
    /// repete nada.
    #[test]
    fn the_full_day_reaches_the_panel_and_the_conversation() {
        let cfg = config("dia-cheio");
        cfg.ensure_data_dir().unwrap();
        let demo = cfg.data_dir.join("demo");
        full_day(&cfg, &demo, false).unwrap();
        full_day(&cfg, &demo, false).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.tasks().unwrap();
        let shown: Vec<tasks::Task> = rx
            .try_iter()
            .filter_map(|o| match o {
                Out::Task { task } => Some(task),
                _ => None,
            })
            .collect();
        let count = |state: &str| shown.iter().filter(|t| t.state == state).count();
        assert_eq!(
            (
                count("rodando"),
                count("pronto"),
                count("falhou"),
                count("parado")
            ),
            (14, 12, 1, 1)
        );
        assert_eq!(shown.iter().map(|t| t.prs.len()).sum::<usize>(), 30);
        // Trinta PRs diferentes: a tela junta os PRs pelo nome.
        let names: std::collections::HashSet<&str> = shown
            .iter()
            .flat_map(|t| &t.prs)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names.len(), 30);
        let red = shown
            .iter()
            .flat_map(|t| &t.prs)
            .filter(|p| p.state == "CI vermelho")
            .count();
        assert_eq!(red, 4);
        let screen = crate::chat::saved(&cfg.data_dir.join(crate::chat::SCREEN), 50);
        let kinds: Vec<&str> = screen
            .iter()
            .map(|o| match o {
                Out::Event { kind, .. } => kind.as_str(),
                Out::Mine { .. } => "mine",
                Out::Route { .. } => "route",
                Out::Done { .. } => "done",
                Out::Text { .. } => "text",
                _ => "outro",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "tarefa", "tarefa", "tarefa", "tarefa", "mine", "route", "text", "done",
                "trabalho", "trabalho", "trabalho", "trabalho"
            ]
        );
        // Os trabalhos dizem o que fazem pelo `claude agents`, com o transcript de cada um.
        let asking = std::fs::read_to_string(demo.join("bg/c0ffee03.pergunta")).unwrap();
        assert!(asking.parse::<i64>().is_ok());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
