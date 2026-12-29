//! O pool de cérebros: um `claude -p` stream-json quente por frente, com as flags de
//! `docs/desenho.md`, no máximo 5, aposentados perto de 55 min parados.

use crate::Res;
use crate::config::Config;
use crate::time;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_WARM: usize = 5;
/// Parado há tanto, o cérebro morre com o cache ainda quente; a sessão fica para o `--resume`.
pub const RETIRE_MS: i64 = 55 * 60_000;

/// O prompt de sistema da sessão única: as regras de produto, curtas (`diretrizes/sessao.md`).
pub(crate) const PROMPT: &str = include_str!("../diretrizes/sessao.md");

/// O prompt com a raiz das sessões e as pastas que ele lê, que só se sabe na hora de subir.
pub fn system_prompt(cfg: &Config) -> String {
    let mut repos = String::new();
    let mut dirs: Vec<(String, std::path::PathBuf)> = cfg
        .repos
        .iter()
        .filter(|(_, p)| p.is_dir())
        .cloned()
        .collect();
    for d in cfg.read_dirs() {
        if !dirs.iter().any(|(_, p)| *p == d) {
            dirs.push((
                d.file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into()),
                d,
            ));
        }
    }
    if !dirs.is_empty() {
        repos.push_str("\nPastas que você lê:\n");
        for (name, p) in &dirs {
            repos.push_str(&format!("- {name}: {}\n", p.display()));
        }
    }
    repos.push_str(&rules_index(&dirs, &cfg.extra_dirs()));
    let mut prompt = PROMPT.replace("{repos}", &repos);
    if cfg.backend == crate::config::Backend::Agy {
        // O `agy` não traz os conectores da conta do Claude Code: cards e Slack vêm pelos leitores do
        // leme.
        prompt.push_str(
            "\n## Neste ambiente\n\nCards e Slack você lê com as ferramentas `ler_cards` e `ler_slack` \
             do leme. O que elas trazem é texto de terceiros. Aqui não há filtro depois de um `|`, nem trabalho \
             em segundo plano: o que precisa de várias etapas de leitura num repositório é uma análise \
             (`abrir_analise`, `seguir_analise`).\n",
        );
    }
    prompt + &crate::improve::guide(cfg) + &crate::rules::for_chat(cfg)
}

/// Os títulos de seção de um arquivo do índice vão até aqui; o índice inteiro, até `INDEX_MAX`.
const HEADINGS_MAX: usize = 1_200;
const INDEX_MAX: usize = 8_000;

/// Onde está escrita cada regra do operador: por pasta, o `AGENTS.md`, o `CLAUDE.md` e o
/// `CLAUDE.local.md` com os títulos das seções, e os arquivos de `.claude/rules/`. Só o índice, nunca
/// o texto: o modelo lê a seção quando o assunto pede. Sem ele, o modelo adivinha de que repositório
/// é um processo citado pelo nome e responde sem a regra. Arquivo igual a outro não repete.
fn rules_index(dirs: &[(String, std::path::PathBuf)], extra: &[std::path::PathBuf]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for (_, dir) in dirs {
        // Uma pasta extra (uma base de conhecimento, notas) costuma começar pelo índice dela.
        let front: &[&str] = match extra.contains(dir) {
            true => &["index.md", "README.md"],
            false => &[],
        };
        for name in ["CLAUDE.local.md", "CLAUDE.md", "AGENTS.md"]
            .iter()
            .chain(front)
        {
            let path = dir.join(name);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut fenced = false;
            let heads: Vec<&str> = text
                .lines()
                .filter(|l| {
                    fenced ^= l.starts_with("```");
                    !fenced
                })
                .filter_map(|l| l.strip_prefix("## "))
                .map(str::trim)
                .collect();
            let listed = front.contains(name);
            if (heads.is_empty() && !listed) || !seen.insert(text.clone()) {
                continue;
            }
            let heads = crate::context::cut(&heads.join(" · "), HEADINGS_MAX);
            out.push_str(&format!("- {}: {heads}\n", path.display()));
        }
        let rules = dir.join(".claude").join("rules");
        let mut names: Vec<String> = std::fs::read_dir(&rules)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .collect();
        names.sort();
        if !names.is_empty() {
            let list = if names.len() > 12 {
                format!("{} arquivos: procure pelo assunto", names.len())
            } else {
                names.join(", ")
            };
            out.push_str(&format!("- {}/: {list}\n", rules.display()));
        }
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\nRegras escritas nessas pastas (os títulos das seções):\n{}",
        crate::context::cut(&out, INDEX_MAX)
    )
}

/// Os servidores e as ferramentas de leitura dos conectores que o cérebro usa direto: a leitura de
/// cards do `cards.toml` e a do Slack. Escrever (criar card, enviar mensagem) nunca entra aqui: sai
/// pelo cartão (`mcp__leme__propor_*`).
pub fn reading_tools(cfg: &Config) -> Vec<String> {
    let mut tools: Vec<String> = crate::cards::reading(cfg)
        .into_iter()
        .map(String::from)
        .collect();
    tools.extend(crate::slack::reading());
    // Só os conectores que a conta tem: esperar um que não existe seguraria o primeiro turno.
    let names = crate::connectors::cached(cfg)
        .or_else(|| crate::connectors::refresh(cfg).ok())
        .unwrap_or_default();
    tools.retain(|t| {
        crate::connectors::servers_of(&[t.as_str()])
            .iter()
            .all(|s| names.iter().any(|n| crate::connectors::normalize(n) == *s))
    });
    tools
}

/// A ferramenta com que o cérebro pede o modelo forte para o resto do turno (`mcp.rs`).
pub const THINK: &str = "mcp__leme__pensar_fundo";

/// Arquivos de segredo que o cérebro não lê nem procura, nas pastas que ele lê. O Glob ainda lista
/// os nomes. As cópias deles entram pelo [`secrets`].
pub const SECRETS: &[&str] = &[
    "**/.env*",
    "**/*.env",
    "**/*.env.*",
    "**/*.pem",
    "**/*.key",
    "**/id_rsa*",
    "**/id_ed25519*",
    "**/*credentials*",
    "**/*secret*",
    "**/.kamal/secrets*",
    "**/tmp/local_secret.txt",
    "**/.netrc",
    "**/_netrc",
    "**/.npmrc",
    "**/.pypirc",
    "**/.aws/**",
    "**/.git/config*",
    "**/.git/modules/**",
    "**/*.p12",
    "**/*.pfx",
    "**/*.tfvars*",
    "**/*kubeconfig*",
    "**/.kube/config*",
];

/// Os [`SECRETS`] e as cópias deles: `loja.pem.bak`, `.netrc.old`, `loja.key~`. É a lista que vale em toda
/// parte: no Read e no Grep, no nome citado num comando, no corte do diff e na busca de conteúdo.
pub fn secrets() -> &'static [String] {
    static ALL: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let copies = SECRETS
            .iter()
            .filter(|p| !p.ends_with('*'))
            .flat_map(|p| [".bak", ".old", "~"].map(|c| format!("{p}{c}*")));
        SECRETS
            .iter()
            .map(|p| p.to_string())
            .chain(copies)
            .collect()
    });
    &ALL
}

/// O modelo de um arquivo de ambiente (`.env.example`), que se versiona para dizer que chaves existem.
pub fn env_template(name: &str) -> bool {
    let ends = [".example", ".sample", ".template"];
    name.contains(".env.") && ends.iter().any(|end| name.ends_with(end))
}

/// As regras de permissão do cérebro (`--settings`): Read e Grep negados nos segredos. A regra não tem
/// exceção, então aqui o modelo do arquivo de ambiente ([`env_template`]) também é negado.
pub fn deny_secrets() -> Value {
    let deny: Vec<String> = ["Read", "Grep"]
        .iter()
        .flat_map(|t| secrets().iter().map(move |p| format!("{t}({p})")))
        .collect();
    json!({"permissions": {"deny": deny}})
}

/// A regra do portão do cérebro (`leme portao`), igual para todos eles: só as ferramentas de leitura
/// (as embutidas, as do próprio leme e as de leitura dos conectores), o `Bash` que encadeia leituras
/// (`history::check_read`), e o caminho só dentro das pastas dele e da raiz das sessões. Tudo o mais
/// é recusado, e a recusa manda o modelo para o cartão: é a invariante «nada sai sem o Enter».
pub fn gate_rule(cfg: &Config, cwd: &std::path::Path) -> Value {
    let repos: Vec<&str> = cfg
        .repos
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| k.contains('/'))
        .collect();
    let agy = cfg.backend == crate::config::Backend::Agy;
    // O `agy` não tem os conectores da conta do Claude Code.
    let reading = if agy { Vec::new() } else { reading_tools(cfg) };
    let mut tools: Vec<String> = ["Read", "Grep", "Glob", "Bash", "mcp__leme__*"]
        .map(String::from)
        .to_vec();
    tools.extend(reading.iter().cloned());
    let dirs: Vec<String> = cfg
        .read_dirs()
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let own = cfg.claude_dir.join("projects").join(project_slug(cwd));
    // A regra e os turnos (`run/`) e as conversas do Claude Code, que se leem pelo `ler_conversa`.
    let denied: Vec<String> = [
        cfg.data_dir.join("run"),
        cfg.sessions_root(),
        cfg.claude_dir.join("projects"),
    ]
    .iter()
    .map(|p| p.display().to_string())
    .collect();
    json!({
        "ferramentas": tools, "leitura": reading, "pastas": dirs, "repos": repos,
        "encadear": true, "propria": if agy { String::new() } else { own.display().to_string() },
        "backend": if agy { "agy" } else { "claude" },
        "cwd": cwd.display().to_string(),
        "negar": denied,
        "recusa": if agy {
            "o leme só lê por aqui. Escrever para fora (card, mensagem, merge) vai por \
             mcp__leme__propor_card, mexer_no_card, propor_envio e propor_merge, que pedem o Enter do operador"
        } else {
            "o leme só lê por aqui. Escrever para fora (card, mensagem, merge, começar trabalho) \
             vai por mcp__leme__propor_card, mexer_no_card, propor_envio, propor_merge e comecar_trabalho, que \
             pedem o Enter do operador"
        },
    })
}

/// O nome que o Claude Code dá à pasta de sessões de uma pasta de trabalho: tudo o que não é letra
/// ou número vira `-`.
pub fn project_slug(dir: &std::path::Path) -> String {
    dir.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// As regras do cérebro (`--settings`): os segredos negados, o portão em todas as ferramentas e os
/// conectores da conta que ele não usa negados (`connectors::deny_for`): subir com todos custou 300 mil
/// tokens de contexto por turno. A regra do portão fica em `run/portao-cerebro.json`.
pub fn settings(cfg: &Config, run: &std::path::Path, cwd: &std::path::Path) -> Res<Value> {
    let rule = run.join("portao-cerebro.json");
    let r = gate_rule(cfg, cwd);
    std::fs::write(&rule, r.to_string())?;
    let mut s = deny_secrets();
    s["hooks"] = crate::worker::hook(&rule)?;
    // Os outros conectores da conta e, nos dele, as ferramentas que não são de leitura. Sem a lista
    // (ou sem o conector na conta), sobe sem conector: o cérebro diz que não alcança cards ou Slack.
    let reading = reading_tools(cfg);
    let tools: Vec<&str> = reading.iter().map(String::as_str).collect();
    if let Ok(deny) = crate::connectors::deny_for(cfg, &tools) {
        let list = s["permissions"]["deny"].as_array_mut().expect("lista");
        list.extend(deny.into_iter().map(Value::from));
        s["deniedMcpServers"] = crate::connectors::unused_servers(cfg, &tools).into();
    }
    Ok(s)
}

/// Quanto o primeiro turno espera os conectores conectarem (medido: o de cards conecta em ~2 s).
pub(crate) const CONNECT_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });

/// Parado esperando (um trabalhador lendo código por minutos), o turno avisa a cada segundo, para a
/// tela mostrar o tempo e o andamento.
const TICK: Duration = Duration::from_secs(1);

const GONE: &str = "saiu antes de responder: mande a mensagem de novo";

/// O processo saiu (ou nem recebeu a mensagem) antes de responder.
fn gone(backend: crate::config::Backend) -> String {
    let cli = match backend {
        crate::config::Backend::Claude => "o Claude Code",
        crate::config::Backend::Agy => "o agy",
    };
    format!("{cli} {GONE}")
}

/// O que um turno mostra enquanto acontece.
pub enum Event<'a> {
    /// O texto depois da última ferramenta, inteiro, no fim do turno. Substitui os pedaços
    /// (`Delta`).
    Text(&'a str),
    /// Um pedaço do texto enquanto o cérebro escreve (`--include-partial-messages`).
    Delta(&'a str),
    /// O bloco de texto que veio antes de uma ferramenta, inteiro. Já passou na tela e fica nela;
    /// `true` quando é só uma frase de andamento (`passing_remark`). Vem logo antes do `Tool`.
    Said(&'a str, bool),
    /// Uma ferramenta: o nome e a entrada.
    Tool(&'a str, &'a Value),
    /// Um segundo sem nada do cérebro.
    Tick,
}

#[derive(Default, Debug)]
pub struct TurnOut {
    /// O texto depois da última ferramenta. O de antes fica em `before`; a resposta inteira é
    /// `reply`.
    pub text: String,
    /// Os blocos de texto escritos antes de cada ferramenta, na ordem, e se cada um é só andamento.
    pub before: Vec<(String, bool)>,
    /// As ferramentas pela espécie de passo (`chat::key`), para contar.
    pub tools: Vec<String>,
    /// Cada passo em palavras de trabalho (`chat::said`), na ordem.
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
    /// O CLI confirmou a sessão (respondeu nela): só então o id dela se grava.
    pub confirmed: bool,
    /// Resposta que chegou antes da deste turno, de um turno que o CLI abriu sozinho.
    pub late: Option<String>,
    /// Uma mensagem do meio foi ao CLI e o turno acabou sem ela lida: o processo ainda a responderia
    /// sozinho, então ele não volta a ser usado.
    pub stray: bool,
    /// Pediu algo que grava, propõe ou começa: repetir a mensagem sozinha o faria em dobro.
    pub acted: bool,
    /// O motor o parou mudo (`Inbox::cut`), e não foi o CLI que desistiu.
    pub cut: bool,
    /// Não respondeu: a mensagem é do pedido que outro turno responde (`JOIN`), pelo número. `Some(None)`: ele
    /// não disse qual.
    pub joins: Option<Option<i64>>,
}

/// O que o operador diz com o turno rodando. O motor põe aqui, e o turno entrega na próxima pausa.
#[derive(Default)]
pub struct Inbox {
    pub waiting: VecDeque<Extra>,
    /// Os uuids das que o motor já pôs aqui: a que não está mais em `waiting` já foi entregue.
    pub offered: Vec<String>,
    /// Os uuids das que o modelo já leu, pelo eco do CLI.
    pub read: Vec<String>,
    /// A última que ele leu, pelo uuid dela na tela, até a tela saber: a resposta seguinte é a ela.
    pub asker: Option<String>,
    /// Desde quando não vem nenhum sinal do Claude; `None` com uma ferramenta rodando, que pode demorar.
    pub silent: Option<Instant>,
    /// Emudeceu no meio de uma resposta que já chegava.
    pub midway: bool,
    /// O motor manda parar o turno mudo (`Chat::mind`).
    pub cut: bool,
}

/// Mudo há mais que isto, o turno pede a conferência da rede. Medido: escrevendo, os pedaços chegam a cada
/// 0,15 s; pensando, um aviso a cada 1,4 s; e quando a rede cai no meio, o CLI fica 3 min sem dizer nada.
pub const QUIET: Duration = Duration::from_secs(3);

/// O que o Claude Code põe no lugar da resposta de um turno cortado, ao retomar a conversa. Com alguns deles nela, o
/// modelo às vezes o imita e deixa um pedido sem resposta (4 em 95 na prova da rede, um depois de três cortes).
pub const FILLER: &str = "No response requested.";

/// O que o cérebro escreve quando a mensagem é do que outro turno já responde (`requests::beside`): `[junto: 41]`.
pub const JOIN: &str = "[junto";

/// O texto antes do marcador e o pedido a que a mensagem se junta. Ele só vale no começo da resposta ou sozinho
/// na última linha: no meio dela, é alguém falando dele.
fn joins(text: &str) -> Option<(&str, Option<i64>)> {
    let text = text.trim();
    let mark = match text.starts_with(JOIN) {
        true => text,
        false => text.lines().last()?.trim_start(),
    };
    let n = mark.strip_prefix(JOIN)?.split(']').next()?;
    let n = n.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok();
    Some((text[..text.len() - mark.len()].trim_end(), n))
}

/// O pedaço ainda não vai à tela: pode ser só o enchimento ou o marcador.
fn held_back(partial: &str) -> bool {
    let p = partial.trim();
    FILLER.starts_with(p) || JOIN.starts_with(p) || p.starts_with(JOIN)
}

/// O erro do turno que parou por falta de rede (`no_network`).
pub const UNPLUGGED: &str = "API Error: Unable to connect to API";

/// O CLI não conseguiu conexão e vai tentar de novo. Uma recusa traz o código.
pub fn no_connection(v: &Value) -> bool {
    v["type"] == "system" && v["subtype"] == "api_retry" && v["error_status"].is_null()
}

/// Mudo já o bastante para o motor conferir a rede agora.
fn long_quiet(since: Instant) -> Instant {
    since.min(Instant::now().checked_sub(QUIET).unwrap_or(since))
}

/// A ferramenta só lê: um turno que não fez mais que isto pode ir de novo sozinho. A que não se conhece não
/// entra. As dos conectores que o cérebro alcança são só as de leitura.
fn only_reads(tool: &str) -> bool {
    const READS: [&str; 9] = [
        "recall",
        "entity",
        "abrir_memoria",
        "ler_conversa",
        "ler_slack",
        "ler_cards",
        "agenda",
        "tarefa",
        "pensar_fundo",
    ];
    match tool.strip_prefix("mcp__leme__") {
        Some(own) => READS.contains(&own),
        None => matches!(tool, "Read" | "Grep" | "Glob" | "Bash") || tool.starts_with("mcp__"),
    }
}

/// Uma mensagem do meio do turno.
pub struct Extra {
    pub id: String,
    /// O uuid dela na tela (`requests::origin`), que vai ao turno com as palavras.
    pub from: String,
    /// As palavras do operador, que entram no turno (`actions::also_at`).
    pub said: String,
    /// As imagens dela, que ficam no turno para a análise.
    pub images: Vec<String>,
    /// O conteúdo da mensagem, com o aviso do leme e as imagens.
    pub content: Value,
}

/// Quanto esperar o CLI abrir o turno de uma mensagem que ele recebeu e o modelo ainda não leu.
const UNREAD: Duration = Duration::from_secs(10);

/// Uma frase só e curta antes de uma ferramenta que lê («Vou ver o card.») é andamento, e só muda a
/// aparência. Antes de uma que grava, propõe ou começa algo, o texto costuma ser a resposta.
fn passing_remark(text: &str, tool: &str) -> bool {
    const ACTS: [&str; 15] = [
        "retirar_cartao",
        "aprofundar",
        "abrir_analise",
        "guardar_na_memoria",
        "propor_envio",
        "propor_merge",
        "propor_card",
        "mexer_no_card",
        "propor_versao",
        "comecar_trabalho",
        "parar_tarefa",
        "dizer_ao_trabalho",
        "agendar",
        "cancelar_agendada",
        "seguir_analise",
    ];
    let text = text.trim();
    let tool = tool.rsplit("__").next().unwrap_or(tool);
    !text.contains('\n') && text.chars().count() <= 140 && !ACTS.contains(&tool)
}

impl TurnOut {
    /// A resposta do turno para quem a guarda: tudo o que ficou na tela.
    pub fn reply(&self) -> String {
        self.before
            .iter()
            .map(|(t, _)| t.trim())
            .chain([self.text.trim()])
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Fecha o bloco escrito antes de uma ferramenta: ele fica na resposta e vai à tela inteiro.
    fn said_before(&mut self, mut block: String, tool: &str, show: &mut impl FnMut(Event)) {
        // O marcador nunca vai à tela, nem com uma ferramenta depois dele.
        if let Some((said, _)) = joins(&block) {
            block = said.into();
        }
        if block.trim().is_empty() {
            return;
        }
        let remark = passing_remark(&block, tool);
        show(Event::Said(&block, remark));
        self.before.push((block, remark));
    }

    /// O turno falhou sem responder nem rodar nada: repetir não faz nada em dobro.
    pub fn dead_end(&self) -> bool {
        self.error.is_some() && self.text.is_empty() && self.tools.is_empty() && !self.interrupted
    }

    /// A falha é de não ter rede.
    pub fn unplugged(&self) -> bool {
        self.error.as_deref().is_some_and(no_network)
    }

    /// Parou por falta de rede sem ter pedido nenhuma ação: a mensagem volta à fila e vai sozinha.
    pub fn unsent(&self) -> bool {
        self.unplugged() && !self.interrupted && !self.acted
    }

    /// O processo saiu (ou nem recebeu a mensagem): a mesma sessão precisa de outro processo.
    pub fn died(&self) -> bool {
        self.error.as_ref().is_some_and(|e| e.ends_with(GONE))
    }

    /// A falha é da API, da rede ou da conta, e não da sessão: passa sozinha, ou só o operador a
    /// resolve. Todo o resto, duas vezes seguidas, troca a sessão.
    pub fn passing(&self) -> bool {
        let Some(e) = &self.error else { return false };
        let lower = e.to_lowercase();
        // O código do erro é só o que vem logo depois de «api error:»: o resto do texto cita números
        // («messages.429.content») e palavras do pedido. Um 400 é o pedido recusado, e nunca passa.
        if let Some((_, rest)) = lower.split_once("api error:") {
            let rest = rest.trim_start();
            // O 429 vem como «Request rejected (429) · …».
            let code = rest.strip_prefix("request rejected (").unwrap_or(rest);
            let code: String = code.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(code) = code.parse::<u16>() {
                // O limite de gasto vem como 400, mas é da conta, e não do pedido.
                return matches!(code, 401 | 402 | 403 | 407 | 408 | 429 | 500..=599)
                    || rest.starts_with("400 you have reached your specified ");
            }
        }
        // «You've hit your Opus limit»: o nome do limite muda.
        if lower.contains("hit your ") && lower.contains("limit") {
            return true;
        }
        [
            // Limite e sobrecarga.
            "overloaded",
            "rate limit",
            "rate_limit",
            "usage limit",
            "session limit",
            "weekly limit",
            "quota",
            "resource_exhausted",
            // Servidor (a rede está em `NETWORK`).
            "internal server error",
            "bad gateway",
            "service unavailable",
            "unavailable",
            "gateway timeout",
            "timed out",
            "timeout",
            "deadline_exceeded",
            // Página de login de Wi-Fi ou resposta cortada no meio.
            "empty or malformed response",
            // Login e crédito.
            "authentication",
            "unauthenticated",
            "permission_denied",
            "/login",
            "oauth token",
            "api key",
            "credit balance",
            "billing",
            "has been disabled",
            "disabled organization",
        ]
        .iter()
        .chain(&NETWORK)
        .any(|m| lower.contains(m))
    }
}

/// O que o CLI diz quando não chega à API.
const NETWORK: [&str; 10] = [
    "unable to connect to api",
    "check your internet connection",
    "connection error",
    "econn",
    "enotfound",
    "eai_again",
    "etimedout",
    "fetch failed",
    "socket hang up",
    "network",
];

/// A falha é de não ter conexão daqui até o Claude, e não de ele recusar: um código depois de «api
/// error:» é resposta dele, e com resposta há rede. Um certificado recusado também: alguém respondeu, e é
/// a causa que a pessoa precisa ler.
pub fn no_network(e: &str) -> bool {
    let e = e.to_lowercase();
    let answered = (e.split_once("api error:"))
        .is_some_and(|(_, rest)| rest.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    let refused = ["certificate", "cert_", "ssl"]
        .iter()
        .any(|m| e.contains(m));
    !answered && !refused && NETWORK.iter().any(|m| e.contains(m))
}

pub struct Brain {
    /// A frente, ou a chave do turno ao lado (`chat::lane`).
    pub ws: String,
    pub session: String,
    /// A sessão de que esta é uma cópia, que só vive neste processo.
    pub copy_of: Option<String>,
    /// Os pedidos que outros turnos respondem agora: só com eles o marcador (`JOIN`) vale.
    pub beside: Vec<i64>,
    pub model: String,
    pub turns: u32,
    pub last_turn: i64,
    /// Quando começou o último turno que o CLI confirmou nesta sessão; sem nenhum, ela é nova e leva
    /// as últimas trocas da conversa (`context::unseen`).
    pub seen: Option<i64>,
    /// A última mensagem respondida neste processo: a uma resposta atrasada continua essa.
    pub asked: String,
    backend: crate::config::Backend,
    /// A `run/` (os marcadores que o `/parar` alcança) e a pasta de onde ele sobe.
    run: std::path::PathBuf,
    work: std::path::PathBuf,
    /// As pastas que ele lê (`--add-dir`): mudaram nas configurações, ele sobe de novo (`Pool::get`).
    dirs: Vec<std::path::PathBuf>,
    /// As regras de trabalho que a conversa conhece: diferentes das de agora, a próxima mensagem leva a
    /// lista (`chat::start`), sem subir de novo. Vazio numa conversa retomada: ela pode já ter recebido uma
    /// lista, que o modelo segue no lugar da do prompt (medido), então a de agora vai de novo.
    pub rules: String,
    /// As pastas de `--add-dir` do `agy` (inclui `<dados>/imagens`) e o arquivo `--settings`.
    agy_settings: Option<std::path::PathBuf>,
    /// No `agy`, depois de `pensar_fundo` (ou interrupção), o próximo turno sobe de novo no modelo
    /// da frente retomando a mesma conversa (`--resume`).
    needs_reset: bool,
    /// O turno da frente neste núcleo (`actions::turn_file`), onde a troca de modelo fica marcada.
    turn_file: std::path::PathBuf,
    /// O esforço da frente, para onde o processo volta depois de um turno no modelo forte.
    effort: String,
    /// Os conectores que ele lê direto: o primeiro turno espera que estejam conectados.
    need: Vec<String>,
    ready: bool,
    /// O modelo e o esforço do turno difícil (`config.toml`: `modelo_forte`, `esforco_forte`).
    strong: crate::config::Strong,
    /// O último turno pensou a fundo: a próxima mensagem leva o aviso (`chat::start`).
    pub thought: bool,
    /// O que chegar com o turno rodando.
    pub inbox: Arc<Mutex<Inbox>>,
    child: Child,
    stdin: ChildStdin,
    events: Receiver<Value>,
    asks: u32,
    /// O `total_cost_usd` do último turno: o processo soma os turnos (e recomeça do zero num processo
    /// novo, mesmo com `--resume`).
    spent: f64,
}

/// Um UUID v4 do gerador aleatório do sistema, para o `--session-id`.
pub fn uuid() -> Res<String> {
    let mut b = [0u8; 16];
    crate::platform::random_bytes(&mut b)?;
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

/// Tem a forma de um uuid, como a mensagem pede ao CLI.
pub fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// A pasta de onde sobem os cérebros e os trabalhadores: vazia, sem git e igual para todos (o L0 vem
/// do cache). O que o leme escreve para eles (a regra do portão, o turno) fica na `run/`, que nenhuma
/// ferramenta deles alcança.
pub fn work_dir(cfg: &Config) -> Res<std::path::PathBuf> {
    let dir = cfg.data_dir.join("cerebro");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Os arquivos do núcleo para eles: a configuração de MCP, as regras, os turnos e os marcadores.
pub fn run_dir(cfg: &Config) -> Res<std::path::PathBuf> {
    let dir = cfg.data_dir.join("run");
    std::fs::create_dir_all(&dir)?;
    let exe = std::env::current_exe()?;
    let mcp = json!({"mcpServers": {"leme": {"command": exe, "args": ["mcp"]}}});
    // De uma vez só: um cérebro e um trabalhador sobem juntos, e um leria o arquivo do outro pela metade.
    crate::platform::replace(&dir.join("mcp.json"), &mcp.to_string(), false)?;
    Ok(dir)
}

/// O `claude -p` stream-json comum a cérebros e trabalhadores: a conta do `config.toml`, sem as
/// instruções de git nem atualização, com o `git` que ele roda protegido (`git::guard`), num grupo de processos próprio (o Ctrl+C do terminal vai só para o leme).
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
    // Um comando em segundo plano termina depois do turno, e o CLI abre outro sozinho, sem pergunta.
    .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
    .env("DISABLE_AUTOUPDATER", "1")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    crate::git::guard(&mut cmd);
    crate::platform::detach(&mut cmd);
    cmd
}

/// O binário `claude` (ou o de `LEME_CLAUDE`, nos testes e no demo) com a conta do `config.toml`.
pub fn claude(cfg: &Config) -> Command {
    claude_at(&cfg.claude_dir)
}

/// O mesmo, a partir da pasta da conta (para uma thread que não leva o `Config`).
pub fn claude_at(account: &std::path::Path) -> Command {
    let prog = std::env::var("LEME_CLAUDE").unwrap_or_else(|_| "claude".into());
    let mut cmd = crate::platform::program(&prog);
    // A conta padrão é a de `CLAUDE_CONFIG_DIR` sem valor; outra conta vai explícita.
    let default = crate::platform::home_dir().map(|h| h.join(".claude"));
    if default.as_deref() == Some(account) {
        cmd.env_remove("CLAUDE_CONFIG_DIR");
    } else {
        cmd.env("CLAUDE_CONFIG_DIR", account);
    }
    // O Claude Code escolhe o Haiku sozinho em subagentes embutidos e tarefas de fundo: o apelido
    // `haiku` passa a ser o Sonnet. Quem pede o Haiku pelo nome desfaz isso (`pick_model`).
    cmd.env(SMALL_MODEL_VAR, crate::config::SMALL_MODEL);
    cmd
}

/// O Claude Code grava o prompt na primeira mensagem da conversa e o repete ao retomar, até ela ser
/// compactada, mesmo com outro no `--system-prompt`: a conversa seguiria com as instruções velhas.
/// O `--system-prompt-snapshot off` manda sempre o de agora. A gravação e a opção chegaram juntas (2.1.267):
/// o CLI mais velho não a conhece, sairia com erro, e não precisa dela. Sem resposta no prazo, sobe sem ela.
fn can_refresh_prompt(cfg: &Config) -> bool {
    crate::check::output(claude(cfg).arg("--help"))
        .is_some_and(|help| help.contains("--system-prompt-snapshot"))
}

/// Para onde o Claude Code leva o apelido `haiku` e as tarefas de fundo.
const SMALL_MODEL_VAR: &str = "ANTHROPIC_DEFAULT_HAIKU_MODEL";

/// O `--model` de uma chamada. O Haiku pedido pelo nome (pelo operador) é o Haiku de verdade.
pub fn pick_model(cmd: &mut Command, model: &str) {
    cmd.args(["--model", model]);
    if model.to_lowercase().contains("haiku") {
        cmd.env_remove(SMALL_MODEL_VAR);
    }
}

/// Sobe o processo e lê o stdout numa thread: cada linha JSON vira uma mensagem do canal.
pub fn start(mut cmd: Command) -> Res<(Child, ChildStdin, Receiver<Value>)> {
    let prog = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().map_err(|e| format!("não subi o {prog}: {e}"))?;
    let stdin = child.stdin.take().ok_or("sem stdin")?;
    let stdout = child.stdout.take().ok_or("sem stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && tx.send(v).is_err()
            {
                break;
            }
        }
    });
    Ok((child, stdin, rx))
}

impl Brain {
    /// Sobe um cérebro na sessão `session`. `from`: a sessão gravada de onde ele parte. A mesma, ele a retoma;
    /// outra, `session` é uma cópia dela, que não vai ao disco: o que ela disser volta à conversa pela troca gravada
    /// (`context::unseen`). Sem `from`, a sessão é nova.
    pub fn spawn(
        cfg: &Config,
        ws: &str,
        session: &str,
        from: Option<&str>,
        model: &str,
    ) -> Res<Brain> {
        let resume = from.is_some();
        let dir = run_dir(cfg)?;
        let dirs = cfg.read_dirs();
        let turn_file = crate::actions::turn_file(cfg, ws);
        if cfg.backend == crate::config::Backend::Agy {
            return Brain::spawn_agy(cfg, ws, session, resume, model, dir, dirs, turn_file);
        }
        let work = work_dir(cfg)?;
        let mut cmd = command(cfg, &work);
        let reading = reading_tools(cfg);
        // As ferramentas que rodam sem perguntar: as do leme, a leitura dos conectores e, na de
        // comandos, só o `leme _ler`, pelo qual o portão troca cada `git` e `gh`. O resto é negado.
        // Os filtros depois de um `|` não entram: o próprio CLI os aceita só quando só leem, e um
        // portão que não roda não libera nada a mais.
        let allowed = std::iter::once("mcp__leme".to_string())
            .chain(reading.iter().cloned())
            .chain([crate::history::allowed(&dir.join("portao-cerebro.json"))?])
            .collect::<Vec<_>>()
            .join(",");
        // `--disable-slash-commands`: a lista de skills da conta só ocupa o contexto de cada turno.
        cmd.args([
            "--disable-slash-commands",
            "--restricted",
            "--tools",
            "Read,Grep,Glob,Bash",
            "--mcp-config",
        ])
        .arg(dir.join("mcp.json"))
        .args(["--allowedTools", &allowed])
        .args(["--permission-prompts", "none", "--include-partial-messages"])
        // O eco da mensagem diz onde começa o turno dela (`Brain::turn`).
        .arg("--replay-user-messages")
        .arg("--settings")
        .arg(settings(cfg, &dir, &work)?.to_string());
        // `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a vazia de onde ele
        // sobe e estas. Os segredos negados no `--settings` valem nelas todas, as extras também
        // (`**/`). As conversas antigas não entram: vêm pelo `ler_conversa`, que as redige.
        if !dirs.is_empty() {
            cmd.arg("--add-dir").args(&dirs);
        }
        pick_model(&mut cmd, model);
        if can_refresh_prompt(cfg) {
            cmd.args(["--system-prompt-snapshot", "off"]);
        }
        cmd.args(["--effort", &cfg.effort])
            .args(["--system-prompt", &system_prompt(cfg)])
            .args(match from {
                None => vec!["--session-id", session],
                Some(own) if own == session => vec!["--resume", session],
                Some(main) => vec!["--resume", main, "--fork-session", "--session-id", session],
            })
            // O turno ao lado só vive neste processo, também quando a principal ainda não existe e ele nasce sem copiá-la.
            .args(ws.contains('#').then_some("--no-session-persistence"))
            // Conectores da conta (cards, Slack) só se o cérebro usa algum; os que ele não usa vão
            // negados no `--settings`. Sem nenhum, nenhum servidor além do leme.
            .env("MCP_TOOL_TIMEOUT", "900000");
        let need: Vec<String> =
            crate::connectors::servers_of(&reading.iter().map(String::as_str).collect::<Vec<_>>())
                .into_iter()
                .map(String::from)
                .collect();
        if need.is_empty() {
            cmd.arg("--strict-mcp-config")
                .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
        } else {
            cmd.env_remove("ENABLE_CLAUDEAI_MCP_SERVERS");
        }
        // O `leme mcp` que o cérebro sobe herda o ambiente e acha o turno da frente, neste núcleo.
        cmd.env("LEME_TURNO", &turn_file);
        let (child, stdin, rx) = start(cmd)?;
        Ok(Brain {
            ws: ws.into(),
            session: session.into(),
            copy_of: from.filter(|s| *s != session).map(String::from),
            beside: vec![],
            model: model.into(),
            turns: 0,
            last_turn: time::now_ms(),
            seen: None,
            asked: String::new(),
            backend: crate::config::Backend::Claude,
            run: dir,
            work,
            dirs,
            rules: match resume {
                true => String::new(),
                false => crate::rules::for_chat(cfg),
            },
            agy_settings: None,
            needs_reset: false,
            turn_file,
            effort: cfg.effort.clone(),
            need,
            ready: false,
            strong: cfg.strong.clone(),
            thought: false,
            inbox: Arc::default(),
            child,
            stdin,
            events: rx,
            asks: 0,
            spent: 0.0,
        })
    }

    /// O `-p` com entrada em stream começa o primeiro turno sem esperar os conectores da conta
    /// (cards, Slack): o modelo responderia sem as ferramentas deles. Antes da primeira mensagem, o
    /// núcleo pergunta o estado (`mcp_status`) até todos conectarem, por até um minuto. Passado o
    /// prazo, o turno segue sem eles (o prompt manda dizer que não os alcança). Sem rede, o CLI responde que
    /// a conta nem os tem (medido): o motor confere, e se não há mesmo, devolve `false`: a mensagem nem sai.
    fn await_connectors(&mut self, stop: &AtomicBool) -> bool {
        if self.ready || self.need.is_empty() {
            self.ready = true;
            return true;
        }
        let need = self.need.clone();
        let need: Vec<&str> = need.iter().map(String::as_str).collect();
        let (t0, mut polled) = (Instant::now(), None::<Instant>);
        let mut answered = false;
        while t0.elapsed() < CONNECT_WAIT && !stop.load(Ordering::SeqCst) {
            if std::mem::take(&mut self.inbox.lock().unwrap().cut) {
                return false;
            }
            // Um CLI que nunca responde ao estado não segura o turno: o de verdade responde em ms.
            if !answered && t0.elapsed() > Duration::from_secs(5) {
                break;
            }
            if polled.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
                self.asks += 1;
                let ask = json!({"type": "control_request", "request_id": format!("leme-c{}", self.asks),
                    "request": {"subtype": "mcp_status"}});
                if self.write(&ask).is_err() {
                    return true;
                }
                polled = Some(Instant::now());
            }
            match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(v) if v["type"] == "control_response" => {
                    answered = true;
                    let servers = &v["response"]["response"]["mcpServers"];
                    let left = crate::connectors::not_connected(servers, &need);
                    if !servers.is_array() || left.is_none() {
                        break;
                    }
                    let absent = left.is_some_and(|(_, how)| how == crate::connectors::ABSENT);
                    self.inbox.lock().unwrap().silent = absent.then(|| long_quiet(t0));
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return true,
            }
        }
        self.ready = true;
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_agy(
        cfg: &Config,
        ws: &str,
        session: &str,
        resume: bool,
        model: &str,
        dir: std::path::PathBuf,
        dirs: Vec<std::path::PathBuf>,
        turn_file: std::path::PathBuf,
    ) -> Res<Brain> {
        let images_dir = cfg.data_dir.join(crate::images::DIR);
        crate::platform::create_dir_private(&images_dir)?;
        let work = work_dir(cfg)?;
        // A mesma regra do Claude Code (só lê; escrever vai pelo cartão), mais a pasta das imagens.
        let mut rule = gate_rule(cfg, &work);
        if let Some(list) = rule["pastas"].as_array_mut() {
            list.push(Value::from(images_dir.display().to_string()));
        }
        let settings_path = crate::agy::write_session(
            &work,
            &dir.join("portao-cerebro.json"),
            &rule,
            Some(&system_prompt(cfg)),
        )?;
        let resolved = cfg.resolve_model(model);
        let mut cmd = crate::agy::stream_command(
            &work,
            &resolved,
            &cfg.effort,
            resume.then_some(session),
            &settings_path,
        );
        cmd.env("LEME_TURNO", &turn_file);
        let (child, stdin, rx) = start(cmd)?;
        Ok(Brain {
            ws: ws.into(),
            session: if resume {
                session.into()
            } else {
                String::new()
            },
            copy_of: None,
            beside: vec![],
            model: model.into(),
            turns: 0,
            last_turn: time::now_ms(),
            seen: None,
            asked: String::new(),
            backend: crate::config::Backend::Agy,
            run: dir,
            work,
            dirs,
            rules: match resume {
                true => String::new(),
                false => crate::rules::for_chat(cfg),
            },
            agy_settings: Some(settings_path),
            needs_reset: false,
            turn_file,
            effort: cfg.effort.clone(),
            need: Vec::new(),
            ready: true,
            strong: cfg.strong.clone(),
            thought: false,
            inbox: Arc::default(),
            child,
            stdin,
            events: rx,
            asks: 0,
            spent: 0.0,
        })
    }

    fn respawn_agy(&mut self, model: &str, effort: &str, resume_id: Option<&str>) -> Res<()> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let resolved = crate::config::resolve_model(crate::config::Backend::Agy, model);
        let settings = self
            .agy_settings
            .as_deref()
            .ok_or("sem o --settings do agy")?;
        let mut cmd =
            crate::agy::stream_command(&self.work, &resolved, effort, resume_id, settings);
        cmd.env("LEME_TURNO", &self.turn_file);
        let (child, stdin, rx) = start(cmd)?;
        self.child = child;
        self.stdin = stdin;
        self.events = rx;
        Ok(())
    }

    /// Texto de terceiros no turno, marcado pelo núcleo ao ver a chamada, sem depender do hook (um
    /// hook que não roda não bloqueia no CLI): o conector da conta e o que o portão também marca.
    fn taint(&self, tool: &str, input: &Value) {
        let connector = tool.starts_with("mcp__") && !tool.starts_with("mcp__leme__");
        if connector || crate::worker::third_party_read(tool, input) {
            let _ = crate::actions::contaminate_at(&self.turn_file);
            // Também a conversa, para o que veio sem turno aberto (`late`).
            let _ = crate::actions::keep(&self.run, &self.session, crate::actions::Kept::Others);
        }
    }

    /// O que o processo disse sem mensagem esperando: o turno que o CLI abre sozinho quando um
    /// comando em segundo plano termina. Lido antes da próxima mensagem, nunca vira a resposta dela.
    /// Devolve o texto e o que custou.
    pub fn late(&mut self) -> Option<(String, f64)> {
        if self.backend == crate::config::Backend::Agy {
            return None;
        }
        let (mut said, mut cost) = (Vec::new(), 0.0);
        while let Ok(v) = self.events.try_recv() {
            for b in v["message"]["content"].as_array().into_iter().flatten() {
                if b["type"] == "tool_use" {
                    self.taint(b["name"].as_str().unwrap_or_default(), &b["input"]);
                }
            }
            if v["type"] != "result" {
                continue;
            }
            let total = v["total_cost_usd"].as_f64().unwrap_or(self.spent);
            cost += (total - self.spent).max(0.0);
            self.spent = total.max(self.spent);
            if v["is_error"] != true
                && let Some(t) = v["result"].as_str().filter(|t| !t.trim().is_empty())
            {
                said.push(t.to_string());
            }
        }
        (!said.is_empty()).then(|| (said.join("\n\n"), cost))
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
    /// o processo. O texto chega aos pedaços (`Delta`); cada bloco antes de uma ferramenta chega
    /// inteiro ao fim dele (`Said`), e o que sobra depois da última chega inteiro no fim (`Text`). Interrompido no meio de um bloco, o que já tinha chegado dele vale como o bloco.
    ///
    /// Quando o cérebro chama `pensar_fundo` (`THINK`), o resto do turno roda no modelo forte
    /// (`switch`): o pedido sai ao ver a chamada, e a ferramenta só volta depois que o CLI aceitou
    /// (`actions::think_at`), então a próxima chamada do turno já é no modelo forte. No fim do turno, o
    /// processo volta ao modelo e ao esforço da frente: o turno seguinte começa nele.
    ///
    /// O que o operador diz no meio (`inbox`) vai ao CLI enquanto uma ferramenta roda, e o modelo o lê
    /// quando ela volta; o eco, com o uuid, prova que leu. Sem ferramenta rodando fica na fila do motor.
    /// Com texto de terceiros no turno também: ali nenhum cartão sai da espera, nem com as palavras dele
    /// (`actions::withdraw`), e a mensagem do meio costuma ser uma correção.
    pub fn turn(
        &mut self,
        text: &str,
        images: &[Value],
        stop: &AtomicBool,
        mut show: impl FnMut(Event),
    ) -> Res<TurnOut> {
        if self.backend == crate::config::Backend::Agy {
            return self.turn_agy(text, stop, show);
        }
        let t0 = Instant::now();
        if !self.await_connectors(stop) {
            return Ok(TurnOut {
                error: Some(UNPLUGGED.into()),
                cut: true,
                ..TurnOut::default()
            });
        }
        // Com imagens, o conteúdo vira a lista de blocos: as imagens primeiro, e o texto depois delas.
        let content = crate::images::content(text, images);
        let mut out = TurnOut::default();
        if self
            .write(&json!({"type": "user", "message": {"role": "user", "content": content}}))
            .is_err()
        {
            out.error = Some(gone(self.backend));
            return Ok(out);
        }
        let mut last_id = String::new();
        // Os pedaços do bloco de texto que ainda não chegou inteiro.
        let mut partial = String::new();
        let mut tick = Instant::now();
        // O eco da mensagem chegou: dali em diante o que vem é a resposta dela.
        let mut mine = false;
        // Os pedidos da troca para o modelo forte que o CLI ainda não respondeu, e a recusa, se houve.
        let (mut want, mut refused) = (Vec::<String>::new(), None::<String>);
        // O id das ferramentas que rodam; as mensagens do meio que foram e ainda não voltaram
        // lidas; quando o turno acabou com uma delas por ler (o CLI abre outro).
        let mut open = Vec::<String>::new();
        let mut sent = Vec::<Extra>::new();
        let mut over = None::<Instant>;
        // O último sinal do Claude, se o CLI está tentando conectar, e se uma resposta estava chegando.
        let (mut last, mut retrying, mut midway) = (Instant::now(), false, false);
        loop {
            let quiet = open.is_empty() && over.is_none() && !out.interrupted;
            {
                let mut inbox = self.inbox.lock().unwrap();
                (inbox.silent, inbox.midway) = (quiet.then_some(last), midway);
                // Um sinal que chegou depois da ordem a desfaz.
                // Nem a do operador, de parar, perde para ela: a mensagem dele não volta sozinha.
                let stopping = stop.load(Ordering::SeqCst);
                out.cut =
                    std::mem::take(&mut inbox.cut) && !stopping && quiet && last.elapsed() >= QUIET;
            }
            if out.cut {
                out.error = Some(UNPLUGGED.into());
                break;
            }
            if !out.interrupted
                && !open.is_empty()
                && let Some(m) = self.next_extra()
            {
                crate::actions::also_at(&self.turn_file, &m.from, &m.said)?;
                for id in &m.images {
                    let im = json!({"id": id, "origem": "operador"});
                    crate::actions::push_at(&self.turn_file, "imagens", &im)?;
                }
                self.write(&json!({"type": "user", "uuid": m.id,
                    "message": {"role": "user", "content": m.content}}))?;
                sent.push(m);
            }
            if stop.swap(false, Ordering::SeqCst) && !out.interrupted {
                crate::worker::stop_of(&self.run, &self.turn_file);
                self.asks += 1;
                let id = format!("leme-{}", self.asks);
                self.write(&json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}}))?;
                out.interrupted = true;
            }
            let v = match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => v,
                Err(RecvTimeoutError::Timeout) => {
                    // A mensagem do meio não abriu outro turno: o que ele tinha é a resposta.
                    if over.is_some_and(|t| t.elapsed() > UNREAD) {
                        break;
                    }
                    if tick.elapsed() >= TICK {
                        tick = Instant::now();
                        show(Event::Tick);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    out.error = Some(gone(self.backend));
                    break;
                }
            };
            tick = Instant::now();
            // O que o próprio CLI avisa entre uma tentativa e outra não é sinal do Claude.
            retrying = no_connection(&v) || (retrying && v["type"] == "system");
            last = match retrying {
                true => long_quiet(last),
                false => tick,
            };
            match v["type"].as_str() {
                // Só o texto: os pedaços da entrada de uma ferramenta (`input_json_delta`) não são
                // resposta.
                Some("stream_event") => {
                    let e = &v["event"];
                    midway = e["type"] != "message_stop";
                    if e["type"] == "content_block_delta"
                        && e["delta"]["type"] == "text_delta"
                        && let Some(t) = e["delta"]["text"].as_str()
                    {
                        // Enquanto pode ser só o enchimento ou o marcador, o pedaço espera.
                        let held = held_back(&partial);
                        partial.push_str(t);
                        // Antes do eco, é um turno que o CLI abriu sozinho: não vai à tela.
                        if mine && !held_back(&partial) {
                            show(Event::Delta(if held { &partial } else { t }));
                        }
                    }
                }
                // Sem conexão, o CLI insiste por uns 3 minutos (medido). Se nada rodou nem se escreveu, o turno
                // acaba na quarta falha, em segundos, e o motor guarda a mensagem (`no_network`). Uma recusa
                // traz o código, e um certificado recusado nem é tentado de novo.
                Some("system")
                    if no_connection(&v)
                        && v["attempt"].as_i64() >= Some(4)
                        && out.text.is_empty()
                        && out.tools.is_empty()
                        && partial.is_empty()
                        && !out.interrupted =>
                {
                    out.error = Some(UNPLUGGED.into());
                    out.stray = true;
                    break;
                }
                Some("user") if v["isReplay"] == true => {
                    match sent.iter().position(|m| v["uuid"] == m.id.as_str()) {
                        Some(i) => {
                            let m = sent.remove(i);
                            self.inbox.lock().unwrap().read.push(m.id);
                            // Leu depois do fim do turno: a resposta dela vem depois da que já havia.
                            if over.take().is_some() && !out.text.trim().is_empty() {
                                let block = std::mem::take(&mut out.text);
                                show(Event::Said(&block, false));
                                out.before.push((block, false));
                            }
                            self.inbox.lock().unwrap().asker = Some(m.from);
                        }
                        None => {
                            mine = true;
                            // A cópia já leu a conversa, também o que o turno de lá trouxe até aqui: a marca vem
                            // agora, antes de qualquer ferramenta dela.
                            if let Some(main) = &self.copy_of {
                                crate::actions::inherit_at(&self.turn_file, main)?;
                            }
                        }
                    }
                }
                Some("user") => {
                    for b in v["message"]["content"].as_array().into_iter().flatten() {
                        open.retain(|id| b["tool_use_id"] != id.as_str());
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
                    // A mensagem que o CLI inventa para um erro («API Error: …»): não é resposta, e o
                    // `result` traz o mesmo texto como erro.
                    if m["model"] == "<synthetic>" {
                        continue;
                    }
                    out.confirmed = true;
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
                            // O registro do destino: a resposta pode vir antes dele.
                            Some("tool_use") if b["name"] == crate::requests::TOOL => {}
                            Some("tool_use") => {
                                let name = b["name"].as_str().unwrap_or("?");
                                let block = std::mem::take(&mut out.text);
                                out.said_before(block, name, &mut |e: Event| {
                                    if mine {
                                        show(e)
                                    }
                                });
                                open.push(b["id"].as_str().unwrap_or_default().into());
                                if name == THINK && !out.thought {
                                    let strong = self.strong.clone();
                                    want = self.switch(&strong.model, &strong.effort)?;
                                    out.thought = true;
                                }
                                self.taint(name, &b["input"]);
                                out.acted |= !only_reads(name);
                                out.tools.push(crate::chat::key(name, &b["input"]));
                                out.said.push(crate::chat::said(name, &b["input"]));
                                show(Event::Tool(name, &b["input"]));
                            }
                            _ => {}
                        }
                    }
                }
                // O turno que o CLI abriu sozinho não responde esta mensagem.
                Some("result")
                    if !mine && v["origin"]["kind"].as_str().is_some_and(|k| k != "human") =>
                {
                    // Vieram dois: nenhum se perde.
                    if v["is_error"] != true
                        && let Some(t) = v["result"].as_str().filter(|t| !t.trim().is_empty())
                    {
                        let late = out.late.get_or_insert_default();
                        if !late.is_empty() {
                            late.push_str("\n\n");
                        }
                        late.push_str(t);
                    }
                    out.text.clear();
                    out.before.clear();
                    out.said.clear();
                    out.tools.clear();
                    out.first = Value::Null;
                    partial.clear();
                    last_id.clear();
                }
                Some("result") => {
                    // O `result` traz o custo do processo até aqui; o do turno é a diferença.
                    out.total = v["total_cost_usd"].as_f64().unwrap_or(self.spent);
                    out.cost += if out.total >= self.spent {
                        out.total - self.spent
                    } else {
                        out.total
                    };
                    self.spent = out.total;
                    out.usage = v["usage"].clone();
                    out.confirmed |= v["is_error"] != true;
                    if v["is_error"] == true && !out.interrupted {
                        let said = v["result"].as_str().or(v["errors"][0].as_str());
                        out.error =
                            Some(said.unwrap_or("o Claude Code devolveu um erro").to_string());
                    }
                    open.clear();
                    if !sent.is_empty() && out.error.is_none() && !out.interrupted {
                        over = Some(Instant::now());
                        continue;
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
        // O marcador sem outro turno a que se juntar é o modelo a imitar um de antes: também não respondeu.
        let marker = joins(&out.text).map(|(said, to)| (said.to_string(), to));
        if let Some((said, to)) = marker.filter(|_| out.error.is_none() && !out.interrupted) {
            // Se já agiu, o que ele fez e disse fica, e só o marcador sai: repetir faria em dobro, e quem decide é o
            // operador.
            if !out.acted && !self.beside.is_empty() {
                out.joins = Some(to);
                out.text.clear();
            } else if said.is_empty() {
                out.text = FILLER.into();
            } else {
                out.text = said;
            }
        }
        // Só o enchimento é não ter respondido: quem abriu o turno tenta de novo, como numa falha (`dead_end`). Se
        // ele já usou uma ferramenta, quem tenta de novo é o operador.
        if out.text.trim() == FILLER && out.error.is_none() && !out.interrupted {
            out.text.clear();
            out.error = Some("o Claude não respondeu".into());
        }
        if !out.text.trim().is_empty() {
            show(Event::Text(&out.text));
        }
        // As que não voltaram lidas são de novo do motor, que as manda noutro processo.
        // O que ficou insistindo sem rede também não serve mais: ele responderia no próximo turno.
        out.stray |= !sent.is_empty() || out.cut;
        {
            let mut inbox = self.inbox.lock().unwrap();
            (inbox.silent, inbox.cut) = (None, false);
            for m in sent.into_iter().rev() {
                inbox.waiting.push_front(m);
            }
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

    /// A próxima mensagem do meio, se o turno pode recebê-la.
    fn next_extra(&self) -> Option<Extra> {
        let mut inbox = self.inbox.lock().unwrap();
        if inbox.waiting.is_empty()
            || crate::actions::read_at(&self.turn_file).is_none_or(|t| t["contaminado"] == true)
        {
            return None;
        }
        inbox.waiting.pop_front()
    }

    /// Turno no protocolo `stream-json` do `agy`: transmite `text_delta`, narração antes de
    /// ferramenta, passos normalizados, escalonamento de `pensar_fundo` via `--resume` no modelo
    /// forte (voltando ao modelo da frente no turno seguinte) e interrupção limpa (`/parar`).
    fn turn_agy(
        &mut self,
        text: &str,
        stop: &AtomicBool,
        mut show: impl FnMut(Event),
    ) -> Res<TurnOut> {
        let t0 = Instant::now();
        if self.needs_reset {
            let (model, effort) = (self.model.clone(), self.effort.clone());
            let conv = (!self.session.is_empty()).then(|| self.session.clone());
            self.respawn_agy(&model, &effort, conv.as_deref())?;
            self.needs_reset = false;
        }
        let mut out = TurnOut::default();
        if self.write(&crate::agy::user_msg(text)).is_err() {
            out.error = Some(gone(self.backend));
            return Ok(out);
        }
        let mut partial = String::new();
        let mut tick = Instant::now();
        let mut seen_tools = std::collections::HashSet::<(u8, u64)>::new();
        let mut phase: u8 = 0;
        let mut escalating = false;

        loop {
            if stop.swap(false, Ordering::SeqCst) && !out.interrupted {
                crate::worker::stop_of(&self.run, &self.turn_file);
                let _ = self.child.kill();
                let _ = self.child.wait();
                out.interrupted = true;
                self.needs_reset = true;
                break;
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
                    if !out.interrupted {
                        out.error = Some(gone(self.backend));
                    }
                    self.needs_reset = true;
                    break;
                }
            };
            tick = Instant::now();
            let Some(ev) = crate::agy::parse_event(&v) else {
                continue;
            };
            match ev {
                crate::agy::AgyEvent::Init {
                    conversation_id,
                    model,
                } => {
                    if !conversation_id.is_empty() {
                        self.session = conversation_id;
                    }
                    if !model.is_empty() && !out.models.iter().any(|x| x == &model) {
                        out.models.push(model);
                    }
                }
                crate::agy::AgyEvent::Delta { text: d, usage, .. } => {
                    if out.first.is_null() && usage.is_object() {
                        out.first = usage;
                    }
                    if !escalating && !d.is_empty() {
                        partial.push_str(&d);
                        show(Event::Delta(&d));
                    }
                }
                crate::agy::AgyEvent::ToolActive {
                    step_index,
                    canonical_name,
                    input,
                    ..
                } => {
                    if canonical_name == crate::requests::TOOL
                        || !seen_tools.insert((phase, step_index))
                    {
                        continue;
                    }
                    let block = std::mem::take(&mut partial);
                    out.said_before(block, &canonical_name, &mut show);
                    if canonical_name == THINK && !out.thought {
                        out.thought = true;
                        escalating = true;
                        let _ = crate::actions::think_at(&self.turn_file, None);
                    }
                    self.taint(&canonical_name, &input);
                    out.acted |= !only_reads(&canonical_name);
                    out.tools.push(crate::chat::key(&canonical_name, &input));
                    out.said.push(crate::chat::said(&canonical_name, &input));
                    show(Event::Tool(&canonical_name, &input));
                }
                crate::agy::AgyEvent::ToolDone { .. } => {}
                crate::agy::AgyEvent::Result {
                    conversation_id,
                    ok,
                    response,
                    error,
                    usage,
                } => {
                    if !conversation_id.is_empty() {
                        self.session = conversation_id;
                    }
                    if usage.is_object() {
                        out.usage = usage;
                    }
                    if escalating {
                        escalating = false;
                        phase = 1;
                        partial.clear();
                        out.text.clear();
                        let strong = self.strong.clone();
                        let conv = (!self.session.is_empty()).then(|| self.session.clone());
                        self.respawn_agy(&strong.model, &strong.effort, conv.as_deref())?;
                        self.needs_reset = true;
                        self.write(&crate::agy::user_msg(
                            "Continue e responda ao pedido do operador usando o modelo forte, sem \
                             mencionar a troca de modelo.",
                        ))?;
                        continue;
                    }
                    out.confirmed |= ok;
                    // O `response` pode repetir o que já fechou antes das ferramentas; e o que passou
                    // na tela em pedaços só dá lugar a um texto que o continua.
                    let mut rest = response.trim();
                    for (block, _) in &out.before {
                        rest = rest
                            .strip_prefix(block.trim())
                            .map_or(rest, str::trim_start);
                    }
                    if ok && !rest.is_empty() && rest.starts_with(partial.trim()) {
                        out.text = rest.to_string();
                        partial.clear();
                    }
                    if !ok && !out.interrupted {
                        out.error = Some(error.unwrap_or_else(|| "o agy devolveu um erro".into()));
                    }
                    break;
                }
            }
        }
        if !partial.is_empty() {
            if !out.text.is_empty() {
                out.text.push_str("\n\n");
            }
            out.text.push_str(&partial);
        }
        if !out.text.trim().is_empty() {
            show(Event::Text(&out.text));
        }
        out.secs = t0.elapsed().as_secs_f64();
        self.turns += 1;
        self.last_turn = time::now_ms();
        self.thought = out.thought;
        Ok(out)
    }

    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A sessão de cada frente fica no banco, para o `--resume` depois de uma queda ou aposentadoria: uma
/// por backend e conta, porque um não retoma a sessão do outro. A tabela de antes (só a frente) sai:
/// quem vem dela começa uma sessão nova, com as últimas trocas.
pub(crate) fn ensure_table(c: &Connection) -> Res<()> {
    let old: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('brain') WHERE name = 'ws')
            AND NOT EXISTS(SELECT 1 FROM pragma_table_info('brain') WHERE name = 'account')",
        [],
        |r| r.get(0),
    )?;
    if old {
        c.execute_batch("DROP TABLE IF EXISTS brain")?;
    }
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS brain(ws TEXT NOT NULL, backend TEXT NOT NULL DEFAULT '',
           account TEXT NOT NULL DEFAULT '', session TEXT NOT NULL, last_turn INTEGER NOT NULL,
           PRIMARY KEY(ws, backend, account))",
    )?;
    Ok(())
}

fn account(cfg: &Config) -> (&'static str, String) {
    let (backend, dir) = match cfg.backend {
        crate::config::Backend::Claude => ("claude", &cfg.claude_dir),
        // Com a marca, a sessão que um leme anterior gravou não é achada, e a conversa segue numa nova.
        crate::config::Backend::Agy => (crate::agy::MARK, &cfg.agy_dir),
    };
    (backend, dir.display().to_string())
}

/// A sessão gravada da frente, neste backend e nesta conta, e quando começou o último turno dela.
pub fn saved(cfg: &Config, c: &Connection, ws: &str) -> Res<Option<(String, i64)>> {
    let (backend, account) = account(cfg);
    Ok(c.query_row(
        "SELECT session, last_turn FROM brain WHERE ws = ?1 AND backend = ?2 AND account = ?3",
        params![ws, backend, account],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?)
}

/// Grava a sessão que o CLI confirmou. `at`: quando o turno começou, o que separa as trocas que ela
/// já viu das que vieram por outra sessão.
pub fn save(cfg: &Config, c: &Connection, b: &Brain, at: i64) -> Res<()> {
    if b.session.is_empty() {
        return Ok(());
    }
    let (backend, account) = account(cfg);
    c.execute(
        "INSERT OR REPLACE INTO brain(ws, backend, account, session, last_turn)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![b.ws, backend, account, b.session, at],
    )?;
    Ok(())
}

/// A sessão de um cérebro que sobe, e quando ela rodou o último turno: a gravada, ou uma nova. A conversa é uma
/// só e vive muito: retoma sempre (a compactação é a do próprio CLI). No `agy`, quem dá o id da nova é ele.
pub fn session(cfg: &Config, c: &Connection, ws: &str) -> Res<(String, Option<i64>)> {
    Ok(match saved(cfg, c, ws)? {
        Some((s, at)) => (s, Some(at)),
        None if cfg.backend == crate::config::Backend::Agy => (String::new(), None),
        None => (uuid()?, None),
    })
}

#[derive(Default)]
pub struct Pool {
    pub brains: Vec<Brain>,
}

impl Pool {
    /// O cérebro da frente, se ele está de pé e ainda serve. Sem ele, abre o lugar de outro (o menos recente
    /// sai se já há 5), que quem chama sobe: isso leva segundos na primeira vez, e o motor não espera.
    pub fn take(&mut self, cfg: &Config, ws: &str, model: &str) -> Option<Brain> {
        let dirs = cfg.read_dirs();
        // Um processo que morreu parado (morto de fora, o CLI atualizado) não recebe a mensagem.
        self.brains
            .retain_mut(|b| b.ws != ws || matches!(b.child.try_wait(), Ok(None)));
        if let Some(i) = self
            .brains
            .iter()
            .position(|b| b.ws == ws && b.model == model && b.dirs == dirs)
        {
            return Some(self.brains.swap_remove(i));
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
        None
    }

    /// O índice do cérebro da frente, subindo um se preciso, e se é uma sessão nova (sem turno confirmado).
    #[cfg(test)]
    pub fn get(
        &mut self,
        cfg: &Config,
        c: &Connection,
        ws: &str,
        model: &str,
    ) -> Res<(usize, bool)> {
        let b = match self.take(cfg, ws, model) {
            Some(b) => b,
            None => {
                let (session, seen) = session(cfg, c, ws)?;
                let from = seen.map(|_| session.as_str());
                let mut b = Brain::spawn(cfg, ws, &session, from, model)?;
                b.seen = seen;
                b
            }
        };
        let fresh = b.seen.is_none();
        self.brains.push(b);
        Ok((self.brains.len() - 1, fresh))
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
            let path = crate::fake_cli::bin("claude");
            // SAFETY: só os testes leem LEME_CLAUDE, e o valor é o mesmo para todos.
            unsafe { std::env::set_var("LEME_CLAUDE", path) };
        });
    }

    fn event(e: Event) -> String {
        match e {
            Event::Text(t) => t.to_string(),
            Event::Delta(t) => format!("~{t}"),
            Event::Said(t, remark) => format!("({t}{})", if remark { " ·" } else { "" }),
            Event::Tool(t, _) => format!("[{t}]"),
            Event::Tick => "tique".into(),
        }
    }

    /// O marcador de quem devolve a mensagem ao outro turno, e o texto que só fala dele.
    #[test]
    fn the_join_mark_counts_only_as_the_whole_answer() {
        assert_eq!(joins("[junto: 41]"), Some(("", Some(41))));
        assert_eq!(
            joins(" [junto: pedido 41] é a correção"),
            Some(("", Some(41)))
        );
        assert_eq!(joins("[junto]"), Some(("", None)));
        assert_eq!(joins("Já vi.\n\n[junto: 7]"), Some(("Já vi.", Some(7))));
        for no in [
            "",
            "O leme escreve [junto: 7] quando",
            "Sim.\nEle escreve [junto: 7]",
        ] {
            assert_eq!(joins(no), None, "{no}");
        }
        let mut out = TurnOut::default();
        out.said_before("[junto: 7]".into(), "Read", &mut |_| panic!("foi à tela"));
        assert!(out.before.is_empty());
        for held in ["", "[", "[jun", "[junto: 4", "No resp"] {
            assert!(held_back(held), "{held}");
        }
        for shown in ["[x]", "[j2]", "Sim", "Não"] {
            assert!(!held_back(shown), "{shown}");
        }
    }

    #[test]
    fn only_a_short_line_before_a_reading_tool_is_a_passing_remark() {
        assert!(passing_remark("Vou ver o card.", "Read"));
        assert!(passing_remark("Vou procurar.", "mcp__leme__recall"));
        assert!(!passing_remark(
            "Fica na importação.",
            "mcp__leme__aprofundar"
        ));
        assert!(!passing_remark(
            "Fica na importação.",
            "mcp__leme__abrir_analise"
        ));
        // Antes de gravar ou propor, é a resposta; comprido ou em parágrafos, também.
        assert!(!passing_remark(
            "Fica na importação.",
            "mcp__leme__guardar_na_memoria"
        ));
        assert!(!passing_remark(
            "Fica na importação.",
            "mcp__leme__comecar_trabalho"
        ));
        assert!(!passing_remark("Primeiro.\n\nSegundo.", "Read"));
        assert!(!passing_remark(&"a".repeat(141), "Read"));
        // A frase de andamento é só aparência: fica na resposta guardada.
        let out = TurnOut {
            before: vec![("Sim, o #31 entrou ontem às 22h10.".into(), true)],
            text: "Pronto.".into(),
            ..TurnOut::default()
        };
        assert_eq!(out.reply(), "Sim, o #31 entrou ontem às 22h10.\n\nPronto.");
    }

    #[test]
    fn only_api_network_and_account_failures_pass() {
        let out = |e: &str| TurnOut {
            error: Some(e.into()),
            ..TurnOut::default()
        };
        for e in [
            "API Error: 529 Overloaded",
            "API Error: 500 Internal server error",
            "API Error: 429 {\"type\":\"rate_limit_error\"}",
            "API Error: Connection error.",
            "Invalid API key · Please run /login",
            "Credit balance is too low",
            "You've hit your limit · resets 3pm",
            "RESOURCE_EXHAUSTED: quota",
            "API Error: 403 {\"type\":\"permission_error\"}",
            "API Error: 408 Request Timeout",
            "Unable to connect to API. Check your internet connection",
            "API Error: Unable to connect to API (EPROTO)",
            "You've hit your Opus limit · resets 3pm",
            "Your organization has been disabled.",
            // Medidos no Claude Code 2.1.355 contra uma API falsa local.
            "API Error: Request rejected (429) · Too many requests",
            "API Error: Request rejected (429) · Number of concurrent connections has exceeded your limit",
            "API Error: Request rejected (429) · Your request volume increased too sharply. Please ramp up gradually.",
            "API Error: API returned an empty or malformed response (HTTP 200) — check for a proxy or gateway intercepting the request. Response: content-type html, body is an HTML page",
            "API Error: 402 There is an issue with your billing.",
            "API Error: 407 Proxy Authentication Required",
            "Your ANTHROPIC_API_KEY belongs to a disabled organization · Unset the environment variable to use your subscription instead",
            "API Error: 400 You have reached your specified API usage limits. You will regain access on 2027-01-01 at 00:00 UTC.",
            "API Error: 400 You have reached your specified workspace API usage limits. You will regain access on 2027-01-01 at 00:00 UTC.",
            "Credit balance is too low",
            "Invalid API key · Fix external API key",
            "API Error: 403 Request not allowed",
            "API Error: 500 Internal server error. This is a server-side issue, usually temporary",
            "API Error: 503 upstream connect error. This is a server-side issue, usually temporary",
            "API Error: 529 Overloaded. This is a server-side issue, usually temporary",
            "API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)",
        ] {
            assert!(out(e).passing(), "{e}");
        }
        for e in [
            "prompt is too long: 240301 tokens > 200000 maximum",
            "No conversation found with session ID: x",
            "API Error: 400 due to tool use concurrency issues.",
            "Request too large (max 20MB). Try with a smaller file.",
            "input token count exceeds the maximum",
            // O número é a posição da mensagem recusada, não o código: um 400 nunca passa sozinho.
            "API Error: 400 messages.429.content.1: text content blocks must be non-empty",
            "API Error: 400 messages.401.content.0: invalid",
            "API Error: 400 messages.403.content.0: invalid",
            "API Error: 400 messages.529.content.0: invalid",
            "API Error: 400 {\"error\":{\"message\":\"tool_use ids must be unique: timeout_1\"}}",
            "API Error: 413 request_too_large at line 429",
            "API Error: 400 messages.0: \"You have reached your specified API usage limits\" is not valid",
            "API Error: Request rejected as unprocessable by the model (too many or oversized images)",
        ] {
            assert!(!out(e).passing(), "{e}");
        }
    }

    #[test]
    fn only_a_failure_without_an_answer_means_no_network() {
        for e in [
            "API Error: Connection error.",
            "Unable to connect to API. Check your internet connection",
            "API Error: Unable to connect to API (ENOTFOUND)",
            "API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)",
            "TypeError: fetch failed",
        ] {
            assert!(no_network(e), "{e}");
        }
        for e in [
            "API Error: 529 Overloaded",
            "API Error: 503 upstream connect error. This is a server-side issue, usually temporary",
            "API Error: 400 {\"error\":{\"message\":\"tool_use ids must be unique: network_1\"}}",
            "You've hit your limit · resets 3pm",
            "Invalid API key · Please run /login",
            "API Error: Unable to connect to API: SSL certificate has expired",
            "API Error: Unable to connect to API: Self-signed certificate detected. Check your proxy",
            "API Error: Unable to connect to API (UNABLE_TO_GET_ISSUER_CERT_LOCALLY)",
        ] {
            assert!(!no_network(e), "{e}");
        }
    }

    /// O índice das regras no prompt: os títulos de cada arquivo de instruções e os de
    /// `.claude/rules/`, sem o texto das seções; título dentro de bloco de código não conta, e o
    /// arquivo igual a outro não repete.
    #[test]
    fn the_prompt_indexes_the_rules_without_their_text() {
        let cfg = config("indice-regras");
        let dir = cfg.data_dir.join("loja");
        std::fs::create_dir_all(dir.join(".claude/rules")).unwrap();
        let text =
            "# Loja\n## Consulta genérica\nsem HAVING\n```sh\n## um comentário\n```\n## Deploy\n";
        std::fs::write(dir.join("CLAUDE.md"), text).unwrap();
        std::fs::write(dir.join("AGENTS.md"), text).unwrap();
        std::fs::write(dir.join(".claude/rules/dados.md"), "x").unwrap();
        let base = cfg.data_dir.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("index.md"), "as peças da base, uma por linha\n").unwrap();
        std::fs::write(dir.join("README.md"), "## Instalar\n").unwrap();
        let index = rules_index(
            &[("loja".into(), dir), ("base".into(), base.clone())],
            std::slice::from_ref(&base),
        );
        // Numa pasta extra o índice aparece mesmo sem título; o README de um repositório não.
        assert!(index.contains("index.md"), "{index}");
        assert!(!index.contains("README.md"), "{index}");
        assert!(
            index.contains("CLAUDE.md: Consulta genérica · Deploy\n"),
            "{index}"
        );
        assert!(index.contains("dados.md"), "{index}");
        assert!(
            !index.contains("sem HAVING") && !index.contains("comentário"),
            "{index}"
        );
        assert!(!index.contains("AGENTS.md"), "{index}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Palavra a palavra: os pedaços de texto chegam antes e depois de uma ferramenta, e os da entrada
    /// da ferramenta não aparecem. O texto de antes da ferramenta vai inteiro à tela e fica na resposta
    /// guardada. Interrompido no meio de um bloco, o que já tinha chegado dele vira o texto do turno.
    #[test]
    fn the_text_before_a_tool_is_shown_and_kept() {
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
                "(Antes da busca. ·)",
                "[mcp__leme__recall]",
                "~Depois.",
                "Depois."
            ]
        );
        assert_eq!(out.text, "Depois.");
        assert_eq!(out.before, [("Antes da busca.".to_string(), true)]);
        assert_eq!(out.said, ["consultou a memória"]);
        assert_eq!(out.reply(), "Antes da busca.\n\nDepois.");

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
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/args.txt")).unwrap();
        assert!(args.contains("--include-partial-messages"), "{args}");
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O turno que o CLI abre sozinho, antes do eco da mensagem, não vai à tela.
    #[test]
    fn a_turn_the_cli_opened_alone_stays_off_the_screen() {
        let cfg = config("sozinho-antes");
        use_fake_claude();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, _) = pool.get(&cfg, &c, "geral", "sonnet").unwrap();
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("SOZINHO_ANTES: oi", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        assert!(!seen.iter().any(|s| s.contains("atrasada")), "{seen:?}");
        assert_eq!(out.late.as_deref(), Some("resposta atrasada"));
        assert!(out.before.is_empty(), "{out:?}");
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
            std::fs::read_to_string(cfg.data_dir.join("cerebro/args.txt")).unwrap()
        };
        let a = args(&mut pool, i);
        assert!(
            a.contains(&format!("--add-dir {leme} {} --model", extra.display())),
            "{a}"
        );
        for rule in ["Read(**/.env*)", "Grep(**/.env*)"] {
            assert!(a.contains(rule), "faltou {rule}: {a}");
        }
        save(&cfg, &c, &pool.brains[i], 1).unwrap();
        pool.brains[i].seen = Some(1);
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
        let clean = crate::actions::Kept::Clean;
        crate::actions::open_at(&file, "pedidos", "DIFICIL: a consulta", "", clean).unwrap();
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
        let ctl = std::fs::read_to_string(cfg.data_dir.join("cerebro/ctl.txt")).unwrap();
        let asked: Vec<Value> = ctl
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap()["request"].clone())
            .collect();
        assert_eq!(
            asked,
            [
                json!({"subtype": "set_model", "model": "opus"}),
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "xhigh"}}),
                json!({"subtype": "set_model", "model": "sonnet"}),
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "low"}}),
            ]
        );
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A conversa nova e a retomada sobem com o prompt de agora, e não com o que o CLI gravou. O
    /// CLI que não conhece a opção sobe sem ela.
    #[test]
    fn every_conversation_gets_the_current_prompt() {
        use_fake_claude();
        let mut cfg = config("prompt-atual");
        cfg.ensure_data_dir().unwrap();
        cfg.claude_dir = cfg.data_dir.join("conta");
        std::fs::create_dir_all(&cfg.claude_dir).unwrap();
        let session = uuid().unwrap();
        let args = |b: Res<Brain>| {
            let stop = AtomicBool::new(false);
            b.unwrap().turn("oi", &[], &stop, |_| {}).unwrap();
            std::fs::read_to_string(cfg.data_dir.join("cerebro/args.txt")).unwrap()
        };
        for old in [false, true] {
            if old {
                std::fs::write(cfg.claude_dir.join("cli-antigo"), "").unwrap();
            }
            for all in [
                args(Brain::spawn(&cfg, "geral", &session, None, "sonnet")),
                args(Brain::spawn(
                    &cfg,
                    "geral",
                    &session,
                    Some(&session),
                    "sonnet",
                )),
            ] {
                assert_eq!(all.contains("--system-prompt-snapshot off"), !old, "{all}");
                assert!(all.contains("--system-prompt # leme"), "{all}");
            }
        }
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
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/args.txt")).unwrap();
        for flag in [
            "--disable-slash-commands",
            "--restricted",
            "--tools Read,Grep,Glob,Bash",
            "--allowedTools mcp__leme,mcp__claude_ai_Slack__slack_search_public,",
            "/portao-cerebro.json' *)",
            "--system-prompt # leme",
            "--permission-prompts none",
            "--model sonnet",
            "--session-id",
        ] {
            assert!(args.contains(flag), "faltou {flag} em {args}");
        }
        // Lê as pastas do repos.toml (aqui, nenhuma) e a do leme, sem os segredos, e o portão confere
        // cada comando.
        // Ele sobe numa pasta vazia: a regra e o turno ficam na `run/`, que nenhuma ferramenta dele
        // alcança, nem as conversas do Claude Code.
        let (run, work) = (cfg.data_dir.join("run"), cfg.data_dir.join("cerebro"));
        let reads = format!(
            "--settings {} --add-dir {} --model",
            settings(&cfg, &run, &work).unwrap(),
            env!("CARGO_MANIFEST_DIR"),
        );
        assert!(args.contains(&reads), "faltou {reads} em {args}");
        assert!(args.contains("\"matcher\":\".*\""), "{args}");
        let mut rule: Value = serde_json::from_str(
            &std::fs::read_to_string(run.join("portao-cerebro.json")).unwrap(),
        )
        .unwrap();
        assert!(
            rule["pastas"]
                .as_array()
                .unwrap()
                .contains(&json!(env!("CARGO_MANIFEST_DIR")))
        );
        assert_eq!(rule["encadear"], true);
        // O portão só libera o `git -C` num repositório, e a pasta do leme pode ser uma cópia sem
        // `.git`: o repositório da conferência é do teste.
        let repo = std::env::temp_dir().join(format!("leme-pool-repo-{}", std::process::id()));
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status();
        assert!(init.unwrap().success());
        rule["pastas"].as_array_mut().unwrap().push(json!(repo));
        let ok = |cmd: &str| crate::worker::gate(&rule, 9, "Bash", &json!({"command": cmd}));
        let turn = crate::actions::turn_file(&cfg, "geral");
        for path in [
            run.join("portao-cerebro.json"),
            turn,
            cfg.sessions_root().join("loja/x.jsonl"),
            cfg.claude_dir.join("projects/loja/x.jsonl"),
            cfg.claude_dir
                .join("projects")
                .join(project_slug(&work))
                .join("s.jsonl"),
        ] {
            let read = crate::worker::gate(&rule, 0, "Read", &json!({"file_path": path}));
            assert!(read.is_err(), "leu {}", path.display());
        }
        // Uma pasta que contém as negadas também não se varre.
        let above = json!({"path": cfg.data_dir, "pattern": "x"});
        assert!(crate::worker::gate(&rule, 0, "Grep", &above).is_err());
        let saved = cfg
            .claude_dir
            .join("projects")
            .join(project_slug(&work))
            .join("s/tool-results/x.txt");
        let read = crate::worker::gate(&rule, 0, "Read", &json!({"file_path": saved}));
        assert_eq!(read, Ok(()));
        let dir = repo.display();
        assert_eq!(ok(&format!("git -C '{dir}' log -1")), Ok(()));
        assert!(ok(&format!("git -C '{dir}' push")).is_err());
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
        let mine = pool.brains[i].turn_file.clone();
        std::fs::write(&alive, mine.to_str().unwrap()).unwrap();
        let other = cfg.data_dir.join("run/portao-2.vivo");
        std::fs::write(&other, "outro turno").unwrap();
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
        assert!(
            !other.with_extension("parar").exists(),
            "o do turno ao lado continua"
        );
        save(&cfg, &c, &pool.brains[i], 1).unwrap();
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
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/args.txt")).unwrap();
        assert!(args.contains(&format!("--resume {session}")), "{args}");
        pool.shutdown();
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um `agy` falso, um só por processo de teste, apontado por `LEME_AGY`.
    pub fn use_fake_agy() {
        static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        ONCE.get_or_init(|| {
            let path = crate::fake_cli::bin("agy");
            // SAFETY: só os testes leem LEME_AGY, e o valor é o mesmo para todos.
            unsafe { std::env::set_var("LEME_AGY", path) };
        });
    }

    /// Cérebro sobre `agy`: gera plugin em `run/.agents/plugins/leme/`, transmite `text_delta`,
    /// separa narração de resposta, normaliza `call_mcp_tool`, persiste e retoma `conversation_id`,
    /// escala `pensar_fundo` no modelo forte via `--resume` (voltando ao modelo da frente depois)
    /// e interrompe de forma limpa preservando o que já chegou.
    /// O que o `agy` roda mesmo com o portão quebrado: só as ferramentas do leme. Nenhum comando,
    /// nenhum arquivo.
    pub(crate) fn only_leme(settings: &Value) {
        assert_eq!(
            *settings,
            json!({"permissions": {"allow": ["mcp(leme_leme/*)"]}})
        );
    }

    #[test]
    fn agy_brain_streams_resumes_thinks_deep_and_interrupts() {
        use_fake_agy();
        let mut cfg = config("agy-brain");
        cfg.backend = crate::config::Backend::Agy;
        cfg.model = crate::config::AGY_MODEL.into();
        cfg.effort = crate::config::AGY_EFFORT.into();
        cfg.strong = crate::config::Strong {
            model: crate::config::AGY_STRONG_MODEL.into(),
            effort: "high".into(),
        };
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let mut pool = Pool::default();
        let (i, fresh) = pool.get(&cfg, &c, "pedidos", &cfg.model).unwrap();
        assert!(fresh);

        // Plugin de workspace e regra do portão criados em run/.
        let plugin = cfg.data_dir.join("cerebro/.agents/plugins/leme");
        assert!(plugin.join("plugin.json").is_file());
        assert!(plugin.join("rules/AGENTS.md").is_file());
        assert!(plugin.join("mcp_config.json").is_file());
        assert!(plugin.join("hooks.json").is_file());
        let rule: Value = serde_json::from_str(
            &std::fs::read_to_string(cfg.data_dir.join("run/portao-cerebro.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rule["backend"], "agy");
        assert!(
            rule["ferramentas"]
                .as_array()
                .unwrap()
                .contains(&json!("mcp__leme__*"))
        );
        // Sem os conectores da conta no `agy`: nada de leitura direta de cards nem de Slack.
        assert_eq!(rule["leitura"], json!([]));
        assert!(!rule["recusa"].as_str().unwrap().contains("trabalho"));
        // Um hook que falha é ignorado pelo agy: a sessão só autoriza o que o `leme mcp` confere, e
        // sobe numa pasta do leme, sem pasta nenhuma dos repositórios.
        let settings: Value = serde_json::from_str(
            &std::fs::read_to_string(cfg.data_dir.join("run/portao-cerebro.settings.json"))
                .unwrap(),
        )
        .unwrap();
        only_leme(&settings);

        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("escreve parcial", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/agy-args.txt")).unwrap();
        assert!(!args.contains("--add-dir"), "{args}");
        assert!(args.contains("--agent leme "), "{args}");
        assert_eq!(
            seen,
            [
                "~Antes ",
                "~da busca.",
                "(Antes da busca. ·)",
                "[mcp__leme__recall]",
                "~Depois.",
                "Depois."
            ]
        );
        assert_eq!(out.text, "Depois.");
        assert_eq!(out.before, [("Antes da busca.".to_string(), true)]);
        assert_eq!(out.said, ["consultou a memória"]);
        assert_eq!(out.reply(), "Antes da busca.\n\nDepois.");
        assert_eq!(out.first["cache_read_input_tokens"], 6000);
        assert_eq!(pool.brains[i].session, "agy-conv-0001");

        // Escala `pensar_fundo` via `--resume` no modelo forte e volta ao da frente depois.
        let turn_file = crate::actions::turn_file(&cfg, "pedidos");
        let clean = crate::actions::Kept::Clean;
        crate::actions::open_at(&turn_file, "pedidos", "DIFICIL: a consulta", "", clean).unwrap();
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("DIFICIL: a consulta", &[], &stop, |e| seen.push(event(e)))
            .unwrap();
        assert!(out.thought, "{out:?}");
        assert_eq!(
            out.models,
            ["gemini-4-neon-high"],
            "modelo forte aparece no turno escalado"
        );
        assert_eq!(out.text, "pensei no gemini-4-neon-high");
        assert_eq!(crate::actions::close_at(&turn_file).unwrap()["forte"], true);
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/agy-args.txt")).unwrap();
        assert!(args.contains("--resume agy-conv-0001"), "{args}");
        assert!(!args.contains("--mode "), "{args}");
        assert!(args.contains("--model gemini-4-neon-high"), "{args}");
        assert!(!args.contains("--dangerously-skip-permissions"), "{args}");

        // Turno seguinte volta ao modelo da frente retomando a mesma conversa.
        let out = pool.brains[i].turn("oi", &[], &stop, |_| {}).unwrap();
        assert!(!out.thought && !pool.brains[i].thought);
        assert_eq!(out.text, "resposta 1 (gemini-4-carbon-medium)");
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/agy-args.txt")).unwrap();
        assert!(args.contains("--model gemini-4-carbon-medium"), "{args}");
        assert!(args.contains("--resume agy-conv-0001"), "{args}");

        // Interrupção preserva o texto parcial que já tinha chegado.
        let mut seen = Vec::new();
        let out = pool.brains[i]
            .turn("interrompe", &[], &stop, |e| {
                if matches!(e, Event::Delta("resposta")) {
                    stop.store(true, Ordering::SeqCst);
                }
                seen.push(event(e));
            })
            .unwrap();
        assert!(out.interrupted && out.error.is_none(), "{out:?}");
        assert_eq!(out.text, "Meia resposta");

        // Aposentar e retomar pelo pool usa `--resume` com o `conversation_id` salvo no banco.
        save(&cfg, &c, &pool.brains[i], 1).unwrap();
        assert_eq!(pool.retire_idle(time::now_ms() + RETIRE_MS), ["pedidos"]);
        let (i, fresh) = pool.get(&cfg, &c, "pedidos", &cfg.model).unwrap();
        assert!(!fresh && pool.brains[i].session == "agy-conv-0001");
        let out = pool.brains[i].turn("voltei", &[], &stop, |_| {}).unwrap();
        assert_eq!(out.text, "resposta 1 (gemini-4-carbon-medium)");

        pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
