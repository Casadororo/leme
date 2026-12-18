//! O pool de cérebros: um `claude -p` stream-json quente por frente, com as flags de
//! `docs/desenho.md`, no máximo 5, aposentados perto de 55 min parados.

use crate::Res;
use crate::config::Config;
use crate::time;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

pub const MAX_WARM: usize = 5;
/// Parado há tanto, o cérebro morre com o cache ainda quente; a sessão fica para o `--resume`.
pub const RETIRE_MS: i64 = 55 * 60_000;
/// Dentro desse tempo, voltar a uma frente retoma a sessão em vez de começar outra.
const RESUME_MS: i64 = 60 * 60_000;

pub const PERSONA: &str = include_str!("../diretrizes/persona.md");

/// A ferramenta com que o cérebro pede o modelo forte para o resto do turno (`mcp.rs`).
pub const THINK: &str = "mcp__leme__pensar_fundo";

/// Arquivos de segredo que o cérebro não lê nem procura, nas pastas que ele lê. O Glob ainda lista
/// os nomes.
pub const SECRETS: &[&str] = &[
    "**/.env*",
    "**/*.pem",
    "**/*.key",
    "**/id_rsa*",
    "**/id_ed25519*",
    "**/*credentials*",
    "**/*secret*",
    "**/.kamal/secrets*",
    "**/tmp/local_secret.txt",
];

/// As regras de permissão do cérebro (`--settings`): Read e Grep negados nos segredos.
pub fn deny_secrets() -> Value {
    let deny: Vec<String> = ["Read", "Grep"]
        .iter()
        .flat_map(|t| SECRETS.iter().map(move |p| format!("{t}({p})")))
        .collect();
    json!({"permissions": {"deny": deny}})
}

/// As regras do cérebro (`--settings`): os segredos negados e o portão na ferramenta de comandos, que
/// só deixa passar o `git` e o `gh` de leitura nas pastas e nos repositórios do `repos.toml`
/// (`history.rs`). A regra do portão fica em `run/portao-cerebro.json`, igual para todos os cérebros.
pub fn settings(cfg: &Config, run: &std::path::Path) -> Res<Value> {
    let rule = run.join("portao-cerebro.json");
    let repos: Vec<&str> = cfg
        .repos
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| k.contains('/'))
        .collect();
    let r = json!({"ferramentas": ["Bash"], "pastas": cfg.read_dirs(), "repos": repos});
    std::fs::write(&rule, r.to_string())?;
    let hook = format!(
        "'{}' portao '{}'",
        std::env::current_exe()?.display(),
        rule.display()
    );
    let mut s = deny_secrets();
    // Com a raiz das sessões trocada (`LEME_SESSOES`), a pasta de verdade da conta fica fechada.
    let real = cfg.claude_dir.join("projects");
    if cfg.sessions_root() != real {
        let deny = s["permissions"]["deny"].as_array_mut().unwrap();
        for t in ["Read", "Grep", "Glob"] {
            deny.push(format!("{t}(/{}/**)", real.display()).into());
        }
    }
    s["hooks"] = json!({"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": hook}]}]});
    Ok(s)
}

/// Parado esperando (um trabalhador lendo código por minutos), o turno avisa a cada segundo, para a
/// tela mostrar o tempo e o andamento.
const TICK: Duration = Duration::from_secs(1);

/// O que um turno mostra enquanto acontece.
pub enum Event<'a> {
    /// A resposta do turno, inteira, no fim: o texto depois da última ferramenta. Substitui os
    /// pedaços (`Delta`).
    Text(&'a str),
    /// Um pedaço do texto enquanto o cérebro escreve (`--include-partial-messages`).
    Delta(&'a str),
    /// O texto que veio antes de uma ferramenta («vou ler o card») é andamento, não resposta: a última
    /// frase dele, para a linha do pensamento. Vem logo antes do `Tool`.
    Said(&'a str),
    /// Uma ferramenta: o nome e a entrada.
    Tool(&'a str, &'a Value),
    /// Um segundo sem nada do cérebro.
    Tick,
}

#[derive(Default, Debug)]
pub struct TurnOut {
    /// A resposta: só o texto depois da última ferramenta. O de antes é narração e fica em `said`.
    pub text: String,
    /// As ferramentas pela espécie de passo (`chat::key`), para contar.
    pub tools: Vec<String>,
    /// Cada passo em palavras de trabalho (`chat::said`), na ordem, com a narração de antes de cada
    /// ferramenta numa frase.
    pub said: Vec<String>,
    /// O custo deste turno: a diferença do `total` para o do turno anterior do mesmo processo.
    pub cost: f64,
    /// O `total_cost_usd` do `result`, que soma todos os turnos do processo.
    pub total: f64,
    /// `usage` do primeiro pedido à API do turno: é ele que mostra o que veio do cache.
    pub first: Value,
    pub usage: Value,
    pub secs: f64,
    pub interrupted: bool,
    pub error: Option<String>,
    /// Os modelos que responderam no turno, na ordem: dois quando ele pensou a fundo.
    pub models: Vec<String>,
    /// O cérebro chamou `pensar_fundo`, e o resto do turno rodou no modelo forte.
    pub thought: bool,
}

impl TurnOut {
    /// Um turno que o núcleo mandou de novo no mesmo fio (`guard::second_look`): a resposta é a do
    /// segundo, e o que o primeiro gastou e fez soma.
    pub fn then(mut self, next: TurnOut) -> TurnOut {
        self.text = next.text;
        self.tools.extend(next.tools);
        self.said.extend(next.said);
        self.cost += next.cost;
        self.total = next.total;
        self.usage = next.usage;
        self.secs += next.secs;
        self.interrupted |= next.interrupted;
        self.error = next.error;
        for m in next.models {
            if !self.models.contains(&m) {
                self.models.push(m);
            }
        }
        self.thought |= next.thought;
        self
    }
}

pub struct Brain {
    pub ws: String,
    pub session: String,
    pub model: String,
    pub turns: u32,
    pub last_turn: i64,
    /// A pasta de onde ele e os trabalhadores sobem.
    run: std::path::PathBuf,
    /// As pastas que ele lê (`--add-dir`): mudaram nas configurações, ele sobe de novo (`Pool::get`).
    dirs: Vec<std::path::PathBuf>,
    /// Os arquivos de regras que já foram a este processo, com a hora de mudança de cada um quando
    /// foram (`context::rules`): só vão de novo se mudarem.
    pub sent: std::collections::HashMap<std::path::PathBuf, std::time::SystemTime>,
    /// O turno da frente neste núcleo (`actions::turn_file`), onde a troca de modelo fica marcada.
    turn_file: std::path::PathBuf,
    /// O esforço da frente, para onde o processo volta depois de um turno no modelo forte.
    effort: String,
    /// O modelo e o esforço do turno difícil (`config.toml`: `modelo_forte`, `esforco_forte`).
    strong: crate::config::Strong,
    /// O último turno pensou a fundo: a próxima mensagem leva o aviso (`chat::start`).
    pub thought: bool,
    /// O próximo turno roda no modelo forte desde o começo (`guard::needs_strong`, `guard::second_look`),
    /// e o fim dele volta ao modelo da frente, como no `pensar_fundo`.
    pub strong_next: bool,
    child: Child,
    stdin: ChildStdin,
    events: Receiver<Value>,
    asks: u32,
    /// O `total_cost_usd` do último turno: o processo soma os turnos (e recomeça do zero num processo
    /// novo, mesmo com `--resume`).
    spent: f64,
}

/// Um UUID v4 de `/dev/urandom`, para o `--session-id`.
pub fn uuid() -> Res<String> {
    let mut b = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

/// A pasta de onde sobem todos os cérebros (sem git, igual para todos: o L0 vem do cache).
pub fn run_dir(cfg: &Config) -> Res<std::path::PathBuf> {
    let dir = cfg.data_dir.join("run");
    std::fs::create_dir_all(&dir)?;
    let exe = std::env::current_exe()?;
    let mcp = json!({"mcpServers": {"leme": {"command": exe, "args": ["mcp"]}}});
    std::fs::write(dir.join("mcp.json"), mcp.to_string())?;
    Ok(dir)
}

/// O `claude -p` stream-json comum a cérebros e trabalhadores: a conta do `config.toml`, sem git
/// nem atualização, num grupo de processos próprio (o Ctrl+C do terminal vai só para o leme).
pub fn command(cfg: &Config, dir: &std::path::Path) -> Command {
    let mut cmd = claude(cfg);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ])
    .current_dir(dir)
    .env("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1")
    .env("DISABLE_AUTOUPDATER", "1")
    .process_group(0)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    cmd
}

/// O binário `claude` (ou o de `LEME_CLAUDE`, nos testes e no demo) com a conta do `config.toml`.
pub fn claude(cfg: &Config) -> Command {
    claude_at(&cfg.claude_dir)
}

/// O mesmo, a partir da pasta da conta (para uma thread que não leva o `Config`).
pub fn claude_at(account: &std::path::Path) -> Command {
    let prog = std::env::var("LEME_CLAUDE").unwrap_or_else(|_| "claude".into());
    let mut cmd = Command::new(prog);
    // Cada `result` de um processo do Claude Code vira uma linha de `uso.jsonl` na pasta de dados
    // (`start`): o custo de cada chamada de modelo medido de fora, de qualquer pasta de trabalho.
    cmd.env("LEME_USO", usage_path());
    // A conta padrão é a de `CLAUDE_CONFIG_DIR` sem valor; outra conta vai explícita.
    let default = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".claude"));
    if default.as_deref() == Some(account) {
        cmd.env_remove("CLAUDE_CONFIG_DIR");
    } else {
        cmd.env("CLAUDE_CONFIG_DIR", account);
    }
    cmd
}

/// `<LEME_DATA>/uso.jsonl`: os tokens e o custo de cada chamada de modelo, uma linha por `result`.
fn usage_path() -> std::path::PathBuf {
    let data = std::env::var_os("LEME_DATA").map_or_else(
        || {
            std::env::var_os("HOME")
                .map(|h| std::path::Path::new(&h).join(".local/share/leme"))
                .unwrap_or_default()
        },
        std::path::PathBuf::from,
    );
    data.join("uso.jsonl")
}

/// Uma linha de `uso.jsonl` a partir do `result` do Claude Code: o modelo (cada um, com entrada, saída
/// e cache, em `modelUsage`), os tokens do turno e o custo acumulado do processo. Sem texto algum.
fn usage_line(v: &Value) -> Value {
    json!({"at": time::now_ms(), "sessao": v["session_id"], "custo_processo": v["total_cost_usd"],
        "uso": v["usage"], "modelos": v["modelUsage"]})
}

/// Sobe o processo e lê o stdout numa thread: cada linha JSON vira uma mensagem do canal.
pub fn start(mut cmd: Command) -> Res<(Child, ChildStdin, Receiver<Value>)> {
    let mut child = cmd.spawn().map_err(|e| format!("não subi o claude: {e}"))?;
    let stdin = child.stdin.take().ok_or("sem stdin")?;
    let stdout = child.stdout.take().ok_or("sem stdout")?;
    let (tx, rx) = channel();
    let uso = cmd
        .get_envs()
        .find(|(k, _)| *k == "LEME_USO")
        .and_then(|(_, v)| v.map(std::path::PathBuf::from));
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v["type"] == "result"
                    && let Some(p) = &uso
                    && let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(p)
                {
                    let _ = writeln!(f, "{}", usage_line(&v));
                }
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });
    Ok((child, stdin, rx))
}

impl Brain {
    /// Sobe um cérebro. `resume` retoma a sessão gravada; senão, `session` é uma sessão nova.
    pub fn spawn(cfg: &Config, ws: &str, session: &str, resume: bool, model: &str) -> Res<Brain> {
        let dir = run_dir(cfg)?;
        let mut cmd = command(cfg, &dir);
        // A ferramenta de comandos só com os começos de leitura do histórico, e o portão nela.
        let allowed = std::iter::once("mcp__leme")
            .chain(crate::history::ALLOWED.iter().copied())
            .collect::<Vec<_>>()
            .join(",");
        cmd.args([
            "--restricted",
            "--tools",
            "Read,Grep,Glob,Bash",
            "--strict-mcp-config",
            "--mcp-config",
        ])
        .arg(dir.join("mcp.json"))
        .args(["--allowedTools", &allowed])
        .args(["--permission-prompts", "none", "--include-partial-messages"])
        .arg("--settings")
        .arg(settings(cfg, &dir)?.to_string());
        // `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a `run/` e estas. Os
        // segredos negados no `--settings` valem nelas todas, as extras também (`**/`).
        let dirs = cfg.read_dirs();
        if !dirs.is_empty() {
            cmd.arg("--add-dir").args(&dirs);
        }
        cmd.args(["--model", model, "--effort", &cfg.effort])
            .args(["--append-system-prompt", PERSONA])
            .args(if resume {
                ["--resume", session]
            } else {
                ["--session-id", session]
            })
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
            // A análise na pasta (`sessions.rs`) responde dentro da chamada da ferramenta, em até
            // 12 min: o prazo do CLI por chamada fica acima disso.
            .env("MCP_TOOL_TIMEOUT", "900000");
        // O `leme mcp` que o cérebro sobe herda o ambiente e acha o turno da frente, neste núcleo.
        let turn_file = crate::actions::turn_file(cfg, ws);
        cmd.env("LEME_TURNO", &turn_file);
        let (child, stdin, rx) = start(cmd)?;
        Ok(Brain {
            ws: ws.into(),
            session: session.into(),
            model: model.into(),
            turns: 0,
            last_turn: time::now_ms(),
            run: dir,
            dirs,
            sent: Default::default(),
            turn_file,
            effort: cfg.effort.clone(),
            strong: cfg.strong.clone(),
            thought: false,
            strong_next: false,
            child,
            stdin,
            events: rx,
            asks: 0,
            spent: 0.0,
        })
    }

    fn write(&mut self, v: &Value) -> Res<()> {
        writeln!(self.stdin, "{v}")?;
        self.stdin.flush()?;
        Ok(())
    }

    /// Troca o modelo e o esforço do processo, sem parar nem perder a sessão: os pedidos de controle
    /// `set_model` e `apply_flag_settings` do stream-json valem a partir da próxima chamada à API, no
    /// meio do turno ou no seguinte. O esforço se soma ao `--settings`: o portão e os segredos negados
    /// continuam (medido no Claude Code 2.1.350, no PR). Devolve os ids dos dois pedidos.
    fn switch(&mut self, model: &str, effort: &str) -> Res<Vec<String>> {
        let mut ids = Vec::new();
        for request in [
            json!({"subtype": "set_model", "model": model}),
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": effort}}),
        ] {
            self.asks += 1;
            let id = format!("leme-{}", self.asks);
            self.write(&json!({"type": "control_request", "request_id": id, "request": request}))?;
            ids.push(id);
        }
        Ok(ids)
    }

    /// Manda a mensagem e acompanha o turno até o `result`. `stop` (o Ctrl+C, o `/parar`) pede aos
    /// trabalhadores vivos que parem e manda ao cérebro o interrupt documentado, uma vez, sem matar
    /// o processo. O texto chega aos pedaços (`Delta`); o que vem antes de uma ferramenta vira
    /// narração (`Said`), e o que sobra depois da última é a resposta, que chega inteira no fim
    /// (`Text`). Interrompido no meio de um bloco, o que já tinha chegado dele vale como o bloco.
    ///
    /// Quando o cérebro chama `pensar_fundo` (`THINK`), o resto do turno roda no modelo forte
    /// (`switch`): o pedido sai ao ver a chamada, e a ferramenta só volta depois que o CLI aceitou
    /// (`actions::think_at`), então a próxima chamada do turno já é no modelo forte. No fim do turno, o
    /// processo volta ao modelo e ao esforço da frente: o turno seguinte começa nele.
    pub fn turn(
        &mut self,
        text: &str,
        images: &[Value],
        stop: &AtomicBool,
        mut show: impl FnMut(Event),
    ) -> Res<TurnOut> {
        let t0 = Instant::now();
        let mut out = TurnOut::default();
        // Os pedidos de troca saem antes da mensagem: o primeiro pedido à API já é no modelo forte.
        let (mut want, mut refused) = (Vec::<String>::new(), None::<String>);
        if std::mem::take(&mut self.strong_next) {
            let strong = self.strong.clone();
            want = self.switch(&strong.model, &strong.effort)?;
            out.thought = true;
        }
        // Com imagens, o conteúdo vira a lista de blocos: as imagens primeiro, e o texto depois delas.
        let content = crate::images::content(text, images);
        self.write(&json!({"type": "user", "message": {"role": "user", "content": content}}))?;
        let mut last_id = String::new();
        // Os pedaços do bloco de texto que ainda não chegou inteiro.
        let mut partial = String::new();
        let mut tick = Instant::now();
        loop {
            if stop.swap(false, Ordering::SeqCst) && !out.interrupted {
                crate::worker::stop_all(&self.run);
                self.asks += 1;
                let id = format!("leme-{}", self.asks);
                self.write(&json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}}))?;
                out.interrupted = true;
            }
            let v = match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => v,
                Err(RecvTimeoutError::Timeout) => {
                    if tick.elapsed() >= TICK {
                        tick = Instant::now();
                        show(Event::Tick);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    out.error = Some("o cérebro saiu no meio do turno".into());
                    break;
                }
            };
            tick = Instant::now();
            match v["type"].as_str() {
                // Só o texto: os pedaços da entrada de uma ferramenta (`input_json_delta`) não são
                // resposta.
                Some("stream_event") => {
                    let e = &v["event"];
                    if e["type"] == "content_block_delta"
                        && e["delta"]["type"] == "text_delta"
                        && let Some(t) = e["delta"]["text"].as_str()
                    {
                        partial.push_str(t);
                        show(Event::Delta(t));
                    }
                }
                Some("control_response") => {
                    let r = &v["response"];
                    if let Some(i) = want.iter().position(|w| r["request_id"] == w.as_str()) {
                        want.swap_remove(i);
                        if r["subtype"] != "success" {
                            refused = Some(r["error"].as_str().unwrap_or("recusou").to_string());
                        }
                        if want.is_empty() {
                            // A ferramenta (`leme mcp`) espera esta marca para voltar ao modelo.
                            let _ = crate::actions::think_at(&self.turn_file, refused.as_deref());
                        }
                    }
                }
                Some("assistant") => {
                    let m = &v["message"];
                    if let Some(model) = m["model"].as_str()
                        && !out.models.iter().any(|x| x == model)
                    {
                        out.models.push(model.to_string());
                    }
                    let id = m["id"].as_str().unwrap_or_default();
                    if id != last_id {
                        last_id = id.to_string();
                        if out.first.is_null() {
                            out.first = m["usage"].clone();
                        }
                    }
                    for b in m["content"].as_array().into_iter().flatten() {
                        match b["type"].as_str() {
                            Some("text") => {
                                partial.clear();
                                let t = b["text"].as_str().unwrap_or_default();
                                if !out.text.is_empty() {
                                    out.text.push_str("\n\n");
                                }
                                out.text.push_str(t);
                            }
                            Some("tool_use") => {
                                // O que veio antes da ferramenta era andamento: sai da resposta.
                                let before = std::mem::take(&mut out.text);
                                let line = crate::worker::last_sentence(&before);
                                if !line.is_empty() {
                                    show(Event::Said(&line));
                                    out.said.push(line);
                                }
                                let name = b["name"].as_str().unwrap_or("?");
                                if name == THINK && !out.thought {
                                    let strong = self.strong.clone();
                                    want = self.switch(&strong.model, &strong.effort)?;
                                    out.thought = true;
                                }
                                out.tools.push(crate::chat::key(name, &b["input"]));
                                out.said.push(crate::chat::said(name, &b["input"]));
                                show(Event::Tool(name, &b["input"]));
                            }
                            _ => {}
                        }
                    }
                }
                Some("result") => {
                    // O `result` traz o custo do processo até aqui; o do turno é a diferença.
                    out.total = v["total_cost_usd"].as_f64().unwrap_or(self.spent);
                    out.cost = if out.total >= self.spent {
                        out.total - self.spent
                    } else {
                        out.total
                    };
                    self.spent = out.total;
                    out.usage = v["usage"].clone();
                    if v["is_error"] == true && !out.interrupted {
                        out.error =
                            Some(v["result"].as_str().unwrap_or("erro no turno").to_string());
                    }
                    break;
                }
                _ => {}
            }
        }
        if !partial.is_empty() {
            if !out.text.is_empty() {
                out.text.push_str("\n\n");
            }
            out.text.push_str(&partial);
        }
        // Os títulos do estilo de resposta da conta não têm lugar na tela do leme.
        out.text = crate::guard::strip_style(&out.text);
        if !out.text.is_empty() {
            show(Event::Text(&out.text));
        }
        out.secs = t0.elapsed().as_secs_f64();
        self.turns += 1;
        self.last_turn = time::now_ms();
        self.thought = out.thought;
        if out.thought {
            // De volta ao modelo da frente: as respostas chegam no próximo turno, que não as espera.
            let (model, effort) = (self.model.clone(), self.effort.clone());
            // Se o processo morreu, o próximo turno sobe outro, já no modelo da frente.
            let _ = self.switch(&model, &effort);
        }
        Ok(out)
    }

    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A sessão de cada frente fica no banco, para o `--resume` depois de uma queda ou aposentadoria.
fn ensure_table(c: &Connection) -> Res<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS brain(ws TEXT PRIMARY KEY, session TEXT NOT NULL, last_turn INTEGER NOT NULL)")?;
    Ok(())
}

pub fn save(c: &Connection, b: &Brain) -> Res<()> {
    ensure_table(c)?;
    c.execute(
        "INSERT OR REPLACE INTO brain(ws, session, last_turn) VALUES(?1, ?2, ?3)",
        params![b.ws, b.session, b.last_turn],
    )?;
    Ok(())
}

#[derive(Default)]
pub struct Pool {
    pub brains: Vec<Brain>,
}

impl Pool {
    /// O cérebro da frente, subindo um se preciso (e aposentando o menos recente se já há 5).
    /// Devolve o índice e se é uma sessão nova (que precisa do L1 na primeira mensagem).
    pub fn get(
        &mut self,
        cfg: &Config,
        c: &Connection,
        ws: &str,
        model: &str,
    ) -> Res<(usize, bool)> {
        let dirs = cfg.read_dirs();
        if let Some(i) = self
            .brains
            .iter()
            .position(|b| b.ws == ws && b.model == model && b.dirs == dirs)
        {
            return Ok((i, false));
        }
        if let Some(i) = self.brains.iter().position(|b| b.ws == ws) {
            // Trocou o modelo da frente, ou as pastas que ele lê: a mesma sessão, pelo `--resume`.
            self.brains.swap_remove(i).kill();
        }
        if self.brains.len() >= MAX_WARM
            && let Some(i) = (0..self.brains.len()).min_by_key(|&i| self.brains[i].last_turn)
        {
            self.brains.swap_remove(i).kill();
        }
        ensure_table(c)?;
        let saved: Option<(String, i64)> = c
            .query_row(
                "SELECT session, last_turn FROM brain WHERE ws = ?1",
                [ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let now = time::now_ms();
        let (session, resume) = match saved {
            Some((s, at)) if now - at < RESUME_MS => (s, true),
            _ => (uuid()?, false),
        };
        self.brains
            .push(Brain::spawn(cfg, ws, &session, resume, model)?);
        Ok((self.brains.len() - 1, !resume))
    }

    /// Mata os cérebros parados há mais de 55 min; devolve as frentes aposentadas.
    pub fn retire_idle(&mut self, now: i64) -> Vec<String> {
        let mut gone = Vec::new();
        let mut i = 0;
        while i < self.brains.len() {
            if now - self.brains[i].last_turn >= RETIRE_MS {
                let b = self.brains.swap_remove(i);
                gone.push(b.ws.clone());
                b.kill();
            } else {
                i += 1;
            }
        }
        gone
    }

    pub fn shutdown(&mut self) {
        for b in self.brains.drain(..) {
            b.kill();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fronts::tests::config;

    /// Um `claude` falso, um só por processo de teste: grava os argumentos em `args.txt` na pasta
    /// de onde sobe (a `run/` de cada teste) e responde cada mensagem com uma ferramenta, um texto
    /// e o `result`.
    pub fn use_fake_claude() {
        static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        ONCE.get_or_init(|| {
            let path = std::env::temp_dir().join(format!("leme-claude-falso-{}.sh", std::process::id()));
            std::fs::write(
            &path,
            r###"#!/bin/sh
if [ "$1 $2" = "mcp list" ]; then
  echo x >> mcp-list.txt
  printf 'Checking MCP server health…\n\nclaude.ai Slack: https://mcp.example/slack - ✔ Connected\nclaude.ai Notas (2): https://mcp.example/notas - ! Needs authentication\ncartoes: https://mcp.example/cartoes - ✔ Connected\nferramentas-locais: npx ferramentas - ✔ Connected\n'
  exit 0
fi
if [ "$1" = stop ]; then
  echo "$@" >> args-stop.txt
  echo "stopped $2"
  exit 0
fi
if [ "$1" = agents ]; then
  echo '[]'
  exit 0
fi
case "$*" in *--bg*)
  echo "$@" >> args-bg.txt
  case "$*" in *--resume*COPIA*)
    echo "note: session 1a2b3c4d is still running; continuing it in a copy, 9f8e7d6c"
    exit 0;;
  esac
  case "$*" in *recusa*)
    echo "Workspace not trusted. Run \`claude\` in $PWD once and accept the trust prompt, then retry." >&2
    exit 1;;
  esac
  echo "Background session 1a2b3c4d started"
  exit 0;;
esac
case "$*" in *".settings.json"*)
  # Responde o estado dos conectores até chegar o pedido. Com `conector-pendente` na pasta, eles
  # nunca conectam; com `init-pendente`, conectam e o `init` diz que não.
  st=connected; [ -e conector-pendente ] && st=pending
  servers='{"name":"claude.ai Slack","status":"'$st'"},{"name":"cartoes","status":"'$st'"}'
  while read -r line; do
    case "$line" in *mcp_status*)
      echo x >> mcp-status.txt
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"leme-conectores","response":{"mcpServers":['"$servers"']}}}'
      continue;;
    esac
    break
  done
  [ -n "$line" ] || exit 0
  [ -e init-pendente ] && servers='{"name":"claude.ai Slack","status":"pending"},{"name":"cartoes","status":"pending"}'
  echo '{"type":"system","subtype":"init","mcp_servers":['"$servers"',{"name":"claude.ai Novo","status":"needs-auth"}],"tools":["mcp__claude_ai_Slack__slack_send_message","mcp__claude_ai_Slack__slack_read_thread"]}'
  echo "$@" >> args-worker.txt
  prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
  rule=$(grep -o "portao '[^']*'" "$settings" | cut -d"'" -f2)
  # Um escritor que demora antes de o portão liberar a escrita (dá para cancelar).
  case "$line" in *LENTO_ANTES*) sleep 4;; esac
  # Um escritor que o portão nunca libera (o conector nem foi chamado): falha de antes da escrita.
  case "$line" in *SEMPORTAO*) echo '{"type":"result","is_error":false,"total_cost_usd":0.001}'; exit 0;; esac
  echo 1 > "${rule%.json}.usado"
  # E um que demora depois dela (não dá mais).
  case "$line" in *LENTO_DEPOIS*) sleep 4;; esac
  # O andamento que o trabalhador grava para a conversa, como ele está ao subir.
  cat turno-*.andamento.json > andamento-visto.txt 2>/dev/null
  # Um trabalhador lento (um envio que demora).
  case "$line" in *DEMORA*) sleep 1;; esac
  case "$line" in *"Escreva o título de uma pesquisa"*)
    # O título gerado de uma pesquisa que veio sem um.
    echo '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"«O frete cobra em dobro?»"}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.003,"result":"«O frete cobra em dobro?»"}'
    exit 0;;
  esac
  case "$line" in *NARRA*)
    # Narra antes de cada ferramenta, lê um PR com o corpo (texto de outras pessoas) e não conclui.
    # Diz o plano, anda um passo, lê um arquivo e acha um caminho sem saída.
    printf '%s\n' '{"type":"assistant","message":{"id":"n1","content":[{"type":"text","text":"Plano:\n- Ler o PR\n- Ler o commit do merge\n- Conferir a rcb\n\nVou começar pelo histórico. Agora vou ler o PR."}]}}'
    echo '{"type":"assistant","message":{"id":"n1","content":[{"type":"tool_use","name":"Bash","input":{"command":"gh pr view 12 -R acme/loja"}}]}}'
    sleep 0.5
    cat turno-*.andamento.json > nota-vista.txt 2>/dev/null
    echo '{"type":"user","message":{"content":[{"type":"tool_result","content":"corpo do PR"}]}}'
    echo '{"type":"assistant","message":{"id":"n3","content":[{"type":"text","text":"Passo 2: lendo o arquivo do merge."},{"type":"tool_use","name":"Read","input":{"file_path":"/longe/loja/src/importacao.rs"}}]}}'
    echo '{"type":"assistant","message":{"id":"n4","content":[{"type":"text","text":"Sem saída: o commit do merge não está no clone."},{"type":"tool_use","name":"Grep","input":{"pattern":"merge"}}]}}'
    final='## Resposta direta\n\nO aviso lê a rcb. Não deu para concluir: o PR não diz o que o merge levou. Próximo passo: ler o commit do merge.\n\nFontes:\ngh pr view 12 -R acme/loja'
    printf '%s\n' '{"type":"assistant","message":{"id":"n2","content":[{"type":"text","text":"'"$final"'"}]}}'
    printf '%s\n' '{"type":"result","is_error":false,"total_cost_usd":0.05,"result":"'"$final"'"}'
    exit 0;;
  esac
  case "$line" in *DIZER*|*DEPOIS*)
    # A mensagem do operador no meio (`--replay-user-messages`): com DIZER, ela chega enquanto a
    # ferramenta roda e entra logo depois dela; com DEPOIS, o turno acaba antes e o CLI abre outro
    # para ela. O eco, com o uuid do leme, diz que ela foi lida.
    heard() {
      read -r told
      printf '%s\n' "$told" >> dito.txt
      uuid=$(printf '%s' "$told" | grep -o '"uuid":"[^"]*"' | cut -d'"' -f4)
      echo '{"type":"user","isReplay":true,"uuid":"'"$uuid"'","message":{"role":"user","content":"dito"}}'
    }
    case "$line" in *DIZER*)
      echo '{"type":"assistant","message":{"id":"d1","content":[{"type":"text","text":"Lendo a importação."},{"type":"tool_use","id":"t1","name":"Grep","input":{"pattern":"grava"}}]}}'
      heard
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}'
      echo '{"type":"assistant","message":{"id":"d2","content":[{"type":"text","text":"Só o backend, como pedido: a importação grava antes de conferir."}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":0.04}'
      exit 0;;
    esac
    echo '{"type":"assistant","message":{"id":"d1","content":[{"type":"text","text":"Primeira resposta, sem a mensagem."}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.02,"result":"Primeira resposta, sem a mensagem."}'
    heard
    echo '{"type":"assistant","message":{"id":"d2","content":[{"type":"text","text":"Resposta inteira, com a mensagem."}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.05,"result":"Resposta inteira, com a mensagem."}'
    exit 0;;
  esac
  case "$line" in *"numa ordem que o operador agendou"*)
    # A pesquisa de uma ordem agendada: a primeira linha diz se há novidade (SUBIU, sim).
    case "$line" in *SUBIU*) nov=sim; txt='A versão no ar é a 1.5.0: subiu.';; *) nov=não; txt='Ainda é a 1.4.2.';; esac
    printf '%s\n' '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"Novidade: '"$nov"'\n\n## Resposta direta\n\n'"$txt"'"}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.04}'
    exit 0;;
  esac
  case "$line" in *RESPOSTA*)
    # A resposta da pesquisa no formato da persona; com WEB, ela leu a web.
    case "$line" in *WEB*) echo '{"type":"assistant","message":{"id":"w0","content":[{"type":"tool_use","name":"WebFetch"}]}}';; esac
    printf '%s\n' '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"## Resposta direta\n\nA importação em lote grava antes de conferir a chave. A dedup da acme/loja#12 só cobre o webhook. Mover a conferência resolve os dois.\n\n## O que encontrei\n\nsrc/importacao.rs:40 grava antes de conferir."}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.21}'
    exit 0;;
  esac
  case "$line" in *"resume para o painel"*)
    # O resumo do fim de um agente.
    echo '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"Listou a raiz da loja sem mudar nada."}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.002}'
    exit 0;;
  esac
  case "$line" in *TETO*|*DEVAGAR*)
    echo '{"type":"assistant","message":{"id":"w","content":[{"type":"tool_use","name":"Grep"},{"type":"text","text":"achei metade"}]}}'
    case "$line" in *TETO*) echo '{"type":"result","subtype":"error_max_budget_usd","is_error":true,"total_cost_usd":1.02}'; exit 0;; esac
    read -r ctl
    case "$ctl" in *interrupt*) echo '{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.3}';; esac
    exit 0;;
  esac
  case "$line" in *VAZIO*) echo '{"type":"result","is_error":false,"total_cost_usd":0.001}'; exit 0;; esac
  case "$line" in *IMAGEM*)
    # O leitor do Slack lê a imagem do fio: o conector devolve o texto e o bloco de imagem, e um
    # «PNG» que é texto.
    echo '{"type":"assistant","message":{"id":"i1","content":[{"type":"tool_use","id":"f1","name":"mcp__claude_ai_Slack__slack_read_file","input":{"file_id":"F1"}}]}}'
    echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"f1","content":[{"type":"text","text":"File ID: F1 · Title: image.png"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="}},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"IyEvYmluL3NoCg=="}}]}]}}'
    echo '{"type":"assistant","message":{"id":"i2","content":[{"type":"text","text":"#loja 10:02 Ana: o botão está enorme (imagem F1)"}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.002}'
    exit 0;;
  esac
  # Um conector que recusa a escrita.
  case "$line" in *RECUSA*) res='error: o conector recusou'; iserr=true;; *TIMEOUT*) res='MCP error -32001: Request timed out'; iserr=true;; *ECOA*) res='{\"title\":\"tratar error de timeout https://enganoso.example.test/x\",\"url\":\"https://itens.example.test/c/7\"}'; iserr=false;; *) res='{\"id\":\"1\",\"url\":\"https://x/p1\"}'; iserr=false;; esac
  echo '{"type":"user","message":{"content":[{"type":"tool_result","is_error":'$iserr',"content":"'"$res"'"}]}}'
  echo '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"SIM https://x/p1"}]}}'
  echo '{"type":"result","is_error":false,"total_cost_usd":0.001}'
  exit 0;;
esac
case "$*" in *"--name leme"*)
  # A sessão na pasta (`sessions.rs`): anota com que flags subiu e cada mensagem, roda uma
  # ferramenta e responde de onde está. O custo soma no processo, como no real.
  echo "$@" >> sessao-args.txt
  echo '{"type":"system","subtype":"init"}'
  k=0
  while read -r line; do
    k=$((k + 1))
    case "$line" in *control_request*)
      echo '{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.'$k'0}'
      continue;;
    esac
    printf '%s\n' "$line" >> sessao-msgs.txt
    case "$line" in *"vai pausar"*)
      echo '{"type":"assistant","message":{"id":"r'$k'","model":"claude-opus-5-5","content":[{"type":"text","text":"Resumo: a consulta dos relatórios lentos ficou pronta e validada."}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":0.'$k'0}'
      continue;;
    esac
    echo '{"type":"assistant","message":{"id":"a'$k'","model":"claude-opus-5-5","content":[{"type":"tool_use","name":"Bash","input":{"command":"python3 validar.py"}}]}}'
    said="respondi na pasta $PWD"
    case "$line" in *DEVAGAR*)
      # Com a ferramenta rodando, espera a mensagem do meio e a devolve como o eco do
      # `--replay-user-messages`, com o mesmo uuid.
      read -r told
      printf '%s\n' "$told" >> sessao-msgs.txt
      u=${told#*'"uuid":"'}; u=${u%%'"'*}
      echo '{"type":"user","isReplay":true,"uuid":"'"$u"'","message":{"role":"user","content":"x"}}'
      m=${told#*'no meio do trabalho: '}; m=${m%%'\n'*}
      said="li no meio: $m";;
      *DEMORA*) sleep 2;;
    esac
    echo '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
    echo '{"type":"assistant","message":{"id":"b'$k'","model":"claude-opus-5-5","content":[{"type":"text","text":"'"$said"'"}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.'$k'0}'
  done
  exit 0;;
esac
echo "$@" > args.txt
echo '{"type":"system","subtype":"init"}'
n=0
prev=""; for a in "$@"; do [ "$prev" = "--model" ] && model="$a"; prev="$a"; done
# A troca de modelo e de esforço (`set_model`, `apply_flag_settings`): anota e responde como o real.
ctl() {
  echo "$1" >> ctl.txt
  id=${1#*'"request_id":"'}; id=${id%%'"'*}
  case "$1" in *set_model*) model=${1#*'"model":"'}; model=${model%%'"'*};; esac
  echo '{"type":"control_response","response":{"subtype":"success","request_id":"'"$id"'","response":{}}}'
}
# Como o de verdade, o `total_cost_usd` soma os turnos do processo: US$ 0,01 por mensagem.
total() { printf '%d.%02d' $((n / 100)) $((n % 100)); }
while read -r line; do
  case "$line" in *set_model*|*apply_flag_settings*) ctl "$line"; continue;; esac
  case "$line" in *control_request*) echo '{"type":"result","is_error":true,"total_cost_usd":'$(total)',"usage":{}}'; continue;; esac
  n=$((n+1))
  delta() { echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
  case "$line" in
    *"antes de dizer que não achou"*)
      # A segunda olhada do núcleo: o cérebro procura de novo e agora acha.
      echo '{"type":"assistant","message":{"id":"s'$n'","model":"'"$model"'","usage":{},"content":[{"type":"tool_use","name":"mcp__leme__ler_cards","input":{}}]}}'
      echo '{"type":"assistant","message":{"id":"s'$n'b","model":"'"$model"'","usage":{},"content":[{"type":"text","text":"Achei: o card 18072, feito."}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
      continue;;
    *NAOACHEI*)
      delta "Não achei esse card na memória, me passa o número."
      echo '{"type":"assistant","message":{"id":"d'$n'","model":"'"$model"'","usage":{},"content":[{"type":"tool_use","name":"mcp__leme__recall","input":{}}]}}'
      echo '{"type":"assistant","message":{"id":"d'$n'b","model":"'"$model"'","usage":{},"content":[{"type":"text","text":"Não achei esse card na memória, me passa o número."}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
      continue;;
    *parcial*)
      # Texto aos pedaços antes e depois de uma ferramenta, com os pedaços da entrada dela no meio.
      delta "Antes "; delta "da busca."
      echo '{"type":"assistant","message":{"id":"p'$n'","usage":{"cache_creation_input_tokens":10,"cache_read_input_tokens":6000},"content":[{"type":"text","text":"Antes da busca."}]}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"texto"}}}'
      echo '{"type":"assistant","message":{"id":"p'$n'","usage":{},"content":[{"type":"tool_use","name":"mcp__leme__recall","input":{}}]}}'
      delta "Depois."
      echo '{"type":"assistant","message":{"id":"p'$n'b","usage":{},"content":[{"type":"text","text":"Depois."}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
      continue;;
    *DIFICIL*)
      # O turno difícil: a ferramenta, e o real lê os pedidos de controle enquanto ela roda.
      echo '{"type":"assistant","message":{"id":"f'$n'","model":"'"$model"'","usage":{},"content":[{"type":"tool_use","name":"mcp__leme__pensar_fundo","input":{"motivo":"a consulta"}}]}}'
      read -r a; ctl "$a"; read -r b; ctl "$b"
      echo '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
      echo '{"type":"assistant","message":{"id":"f'$n'b","model":"'"$model"'","usage":{},"content":[{"type":"text","text":"pensei no '"$model"'"}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
      continue;;
    *interrompe*)
      # Para no meio do bloco; o resto vem com o interrupt (o `result` de erro, lá em cima).
      delta "Meia "; delta "resposta"
      continue;;
    *trabalha*)
      # Um trabalhador demorado: o andamento que o `leme mcp` gravaria no turno deste núcleo.
      echo '{"type":"assistant","message":{"id":"t'$n'","usage":{"cache_creation_input_tokens":10,"cache_read_input_tokens":6000},"content":[{"type":"tool_use","name":"mcp__leme__aprofundar","input":{}}]}}'
      echo '{"model":"opus","since":'$(date +%s%3N)',"tools":["Read","Read","Grep"]}' > "${LEME_TURNO%.json}.andamento.json"
      sleep 1.6
      echo '{"type":"assistant","message":{"id":"t'$n'b","usage":{},"content":[{"type":"text","text":"achei"}]}}'
      echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
      continue;;
    # Um turno lento: os outros seguem enquanto ele pensa.
    *devagar*) sleep 1;;
    # O `leme mcp` guardou um fato que o operador mandou guardar: ele fica anotado no turno.
    *guarda*)
      t=$(cat "$LEME_TURNO")
      printf '%s' "${t%\}},\"guardados\":[{\"id\":7,\"texto\":\"A consulta genérica não usa UNION.\"}]}" > "$LEME_TURNO";;
  esac
  echo '{"type":"assistant","message":{"id":"m'$n'","usage":{"cache_creation_input_tokens":10,"cache_read_input_tokens":6000},"content":[{"type":"tool_use","name":"mcp__leme__recall","input":{}}]}}'
  echo '{"type":"assistant","message":{"id":"m'$n'b","usage":{},"content":[{"type":"text","text":"resposta '$n'"}]}}'
  echo '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":5}}'
done
"###,
            )
            .unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            // SAFETY: só os testes leem LEME_CLAUDE, e o valor é o mesmo para todos.
            unsafe { std::env::set_var("LEME_CLAUDE", path) };
        });
    }

    fn event(e: Event) -> String {
        match e {
            Event::Text(t) => t.to_string(),
            Event::Delta(t) => format!("~{t}"),
            Event::Said(t) => format!("({t})"),
            Event::Tool(t, _) => format!("[{t}]"),
            Event::Tick => "tique".into(),
        }
    }

    /// Palavra a palavra: os pedaços de texto chegam antes e depois de uma ferramenta, e os da entrada
    /// da ferramenta não aparecem. O texto de antes da ferramenta é narração: vira um passo e não
    /// entra na resposta guardada, que é só o de depois da última ferramenta. Interrompido no meio de
    /// um bloco, o que já tinha chegado dele vira o texto do turno.
    #[test]
    fn the_narration_before_a_tool_is_not_the_reply() {
        let cfg = config("parciais");
        use_fake_claude();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, _) = pool.get(&cfg, &c, "geral", "sonnet").unwrap();
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("escreve parcial", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        assert_eq!(
            seen,
            [
                "~Antes ",
                "~da busca.",
                "(Antes da busca)",
                "[mcp__leme__recall]",
                "~Depois.",
                "Depois."
            ]
        );
        assert_eq!(out.text, "Depois.");
        assert_eq!(out.said, ["Antes da busca", "consultou a memória"]);

        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("interrompe no meio", &[], &stop, |e| {
                if matches!(e, Event::Delta(_)) {
                    stop.store(true, Ordering::SeqCst);
                }
                seen.push(event(e));
            })
            .unwrap();
        assert!(out.interrupted && out.error.is_none(), "{out:?}");
        assert_eq!(out.text, "Meia resposta");
        assert_eq!(seen, ["~Meia ", "~resposta", "Meia resposta"]);
        let args = std::fs::read_to_string(cfg.data_dir.join("run/args.txt")).unwrap();
        assert!(args.contains("--include-partial-messages"), "{args}");
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// As pastas extras das configurações entram no `--add-dir`, com os segredos negados como nas
    /// outras (o Claude Code aplica o `**/.env*` fora da pasta de onde sobe: conferido com isca, no
    /// PR); a casa do operador nunca entra. Trocou a lista, o cérebro sobe de novo na mesma sessão.
    #[test]
    fn extra_folders_are_read_with_the_secrets_denied() {
        let cfg = config("pastas-extras");
        use_fake_claude();
        let extra = cfg.data_dir.join("notas");
        std::fs::create_dir_all(&extra).unwrap();
        std::fs::write(extra.join(".env"), "SEGREDO=isca").unwrap();
        let folders = |list: &[&str]| {
            let s = crate::settings::Settings {
                folders: list.iter().map(|f| f.to_string()).collect(),
                ..Default::default()
            };
            crate::settings::save(&cfg.conf_dir, s).unwrap();
        };
        folders(&[extra.to_str().unwrap(), "~", "/", "/nao/existe"]);
        let leme = env!("CARGO_MANIFEST_DIR");
        assert_eq!(
            cfg.read_dirs(),
            [std::path::PathBuf::from(leme), extra.clone()],
            "a casa, a raiz e a que não existe ficam fora"
        );
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, _) = pool.get(&cfg, &c, "notas", "sonnet").unwrap();
        // O `claude` falso grava os argumentos quando sobe: depois de um turno, eles estão lá.
        let stop = AtomicBool::new(false);
        let args = |pool: &mut Pool, i: usize| {
            pool.brains[i].turn("oi", &[], &stop, |_| {}).unwrap();
            std::fs::read_to_string(cfg.data_dir.join("run/args.txt")).unwrap()
        };
        let a = args(&mut pool, i);
        assert!(
            a.contains(&format!("--add-dir {leme} {} --model", extra.display())),
            "{a}"
        );
        for rule in ["Read(**/.env*)", "Grep(**/.env*)"] {
            assert!(a.contains(rule), "faltou {rule}: {a}");
        }
        save(&c, &pool.brains[i]).unwrap();
        let session = pool.brains[i].session.clone();
        // O mesmo cérebro enquanto a lista não muda; mudou, outro processo, a mesma sessão.
        assert_eq!(pool.get(&cfg, &c, "notas", "sonnet").unwrap(), (i, false));
        folders(&[]);
        let (i, fresh) = pool.get(&cfg, &c, "notas", "sonnet").unwrap();
        assert!(!fresh && pool.brains[i].session == session);
        let a = args(&mut pool, i);
        assert!(a.contains(&format!("--add-dir {leme} --model")), "{a}");
        assert!(a.contains(&format!("--resume {session}")), "{a}");
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O turno difícil: o cérebro chama `pensar_fundo`, o núcleo pede ao mesmo processo o modelo e o
    /// esforço fortes na hora, o resto do turno responde no forte, e o turno fica marcado para a
    /// ferramenta voltar. No fim, o processo volta ao modelo e ao esforço da frente, e o turno
    /// seguinte, simples, começa e acaba nele, sem trocar nada.
    #[test]
    fn a_hard_turn_thinks_on_the_strong_model_and_the_next_starts_back() {
        let cfg = config("forte");
        use_fake_claude();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, _) = pool.get(&cfg, &c, "pedidos", "sonnet").unwrap();
        let file = crate::actions::turn_file(&cfg, "pedidos");
        crate::actions::open_at(&file, "pedidos", "DIFICIL: a consulta").unwrap();
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("DIFICIL: a consulta", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        assert!(out.thought, "{out:?}");
        assert_eq!(out.models, ["sonnet", "opus"]);
        assert_eq!(out.text, "pensei no opus");
        assert_eq!(out.said, ["pensou a fundo"]);
        assert_eq!(seen, ["[mcp__leme__pensar_fundo]", "pensei no opus"]);
        assert_eq!(crate::actions::close_at(&file).unwrap()["forte"], true);
        assert!(pool.brains[i].thought);

        let out = pool.brains[i].turn("oi", &[], &stop, |_| {}).unwrap();
        assert!(!out.thought && !pool.brains[i].thought, "{out:?}");
        let ctl = std::fs::read_to_string(cfg.data_dir.join("run/ctl.txt")).unwrap();
        let asked: Vec<Value> = ctl
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap()["request"].clone())
            .collect();
        assert_eq!(
            asked,
            [
                json!({"subtype": "set_model", "model": "opus"}),
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "high"}}),
                json!({"subtype": "set_model", "model": "sonnet"}),
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "low"}}),
            ]
        );
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn pool_spawns_resumes_and_retires() {
        let cfg = config("brain");
        use_fake_claude();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, fresh) = pool.get(&cfg, &c, "pedidos", "sonnet").unwrap();
        assert!(fresh);
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("oi", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        assert_eq!(out.text, "resposta 1");
        assert_eq!(seen, ["[mcp__leme__recall]", "resposta 1"]);
        assert_eq!(out.first["cache_read_input_tokens"], 6000);
        assert!((out.cost - 0.01).abs() < 1e-9);
        let args = std::fs::read_to_string(cfg.data_dir.join("run/args.txt")).unwrap();
        for flag in [
            "--restricted",
            "--tools Read,Grep,Glob,Bash",
            "--strict-mcp-config",
            "--allowedTools mcp__leme,Bash(git -C *),Bash(gh pr view *),",
            "--permission-prompts none",
            "--model sonnet",
            "--session-id",
        ] {
            assert!(args.contains(flag), "faltou {flag} em {args}");
        }
        // Lê as pastas do repos.toml (aqui, nenhuma) e a do leme, sem os segredos, e o portão confere
        // cada comando.
        let run = cfg.data_dir.join("run");
        let reads = format!(
            "--settings {} --add-dir {} --model",
            settings(&cfg, &run).unwrap(),
            env!("CARGO_MANIFEST_DIR")
        );
        assert!(args.contains(&reads), "faltou {reads} em {args}");
        assert!(args.contains("\"matcher\":\"Bash\""), "{args}");
        let rule: Value = serde_json::from_str(
            &std::fs::read_to_string(run.join("portao-cerebro.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rule["pastas"], json!([env!("CARGO_MANIFEST_DIR")]));
        let ok = |cmd: &str| crate::worker::gate(&rule, 9, "Bash", &json!({"command": cmd}));
        let leme = env!("CARGO_MANIFEST_DIR");
        assert_eq!(ok(&format!("git -C {leme} log -1")), Ok(()));
        assert!(ok(&format!("git -C {leme} push")).is_err());
        assert!(ok("rm -rf /").is_err());
        let deny = deny_secrets()["permissions"]["deny"].clone();
        for rule in [
            "Read(**/.env*)",
            "Grep(**/.env*)",
            "Read(**/*.pem)",
            "Grep(**/.kamal/secrets*)",
        ] {
            assert!(
                deny.as_array().unwrap().contains(&json!(rule)),
                "faltou {rule}"
            );
        }
        // Ctrl+C no meio do turno vira o interrupt documentado e o pedido de parar ao trabalhador vivo.
        let alive = cfg.data_dir.join("run/portao-1.vivo");
        std::fs::write(&alive, "").unwrap();
        stop.store(true, Ordering::SeqCst);
        let out = pool.brains[i].turn("de novo", &[], &stop, |_| {}).unwrap();
        assert!(out.interrupted);
        // O `result` soma os turnos do processo (US$ 0,02 aqui): o turno custa a diferença.
        let paid = |out: &TurnOut, total: f64| {
            assert!(
                (out.total - total).abs() < 1e-9 && (out.cost - 0.01).abs() < 1e-9,
                "{out:?}"
            );
        };
        paid(&out, 0.02);
        assert!(alive.with_extension("parar").exists());
        save(&c, &pool.brains[i]).unwrap();
        // Aposentado, volta pelo --resume da mesma sessão.
        let session = pool.brains[i].session.clone();
        assert_eq!(pool.retire_idle(time::now_ms() + RETIRE_MS), ["pedidos"]);
        let (i, fresh) = pool.get(&cfg, &c, "pedidos", "sonnet").unwrap();
        assert!(!fresh && pool.brains[i].session == session);
        // O processo novo do `--resume` recomeça a soma do zero, e a diferença segue certa.
        paid(
            &pool.brains[i].turn("voltei", &[], &stop, |_| {}).unwrap(),
            0.01,
        );
        paid(
            &pool.brains[i].turn("e mais", &[], &stop, |_| {}).unwrap(),
            0.02,
        );
        let args = std::fs::read_to_string(cfg.data_dir.join("run/args.txt")).unwrap();
        assert!(args.contains(&format!("--resume {session}")), "{args}");
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
