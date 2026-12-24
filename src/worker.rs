//! Trabalhadores estreitos: um `claude -p` por ação, sem memória, com só as ferramentas da ação
//! liberadas (`--allowedTools`; o resto é negado por `--permission-prompts none`). Cada chamada passa
//! ainda pelo portão do núcleo, um hook `PreToolUse` que roda `leme portao <regra>` e bloqueia o que
//! a regra não permite. A regra diz tudo do trabalhador: as ferramentas (as embutidas, como Read, e as
//! dos conectores, `mcp__…`), as pastas que ele lê e, se houver, a entrada aprovada. Um trabalhador
//! com conector sobe só com os servidores das suas ferramentas: os outros da conta vão negados no
//! `--settings` (`connectors.rs`). A ferramenta de comandos (`Bash`) só roda o `git` e o `gh` de
//! leitura que o portão confere (`history.rs`).
//!
//! O que o trabalhador entrega é a resposta final: o `result` do fim, ou a última mensagem. O que ele
//! escreve entre uma ferramenta e outra («vou ler o histórico») é narração: vira a linha ao vivo do
//! andamento, nunca o resultado.

use crate::Res;
use crate::brain::{command, deny_secrets, run_dir, start, work_dir};
use crate::config::Config;
use crate::{tasks, time};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Começo da mensagem do portão quando bloqueia: aparece no resultado da ferramenta.
pub const BLOCKED: &str = "portão do leme:";
/// Depois do interrupt, quanto o trabalhador tem para devolver o resultado antes de morrer.
const GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// Cancelado antes de o portão liberar a escrita, não há o que salvar: o interrupt tem só este tempo.
const GRACE_CANCEL: Duration = Duration::from_secs(1);
/// Quanto o trabalhador com conector espera os servidores dele conectarem antes de mandar o pedido,
/// e de quanto em quanto pergunta o estado (medido em 16/12: o de cards conecta em ~2 s).
// ponytail: espera fixa; vira chave do config.toml se um conector precisar de mais.
const CONNECT_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });
const CONNECT_POLL: Duration = Duration::from_millis(500);

/// O que quem pediu a ação acompanha de um trabalhador que escreve: o cancelamento vale só até o
/// portão liberar a escrita; depois dela, o pedido de cancelar é ignorado e a tela deixa de oferecê-lo
/// (`on_pass`, chamado uma vez, quando a escrita passa).
pub struct Watch {
    cancel: AtomicBool,
    passed: AtomicBool,
    on_pass: Box<dyn Fn() + Send + Sync>,
    /// A marca do portão (`<regra>.usado`): o portão a escreve antes de liberar a escrita, e o cancelar
    /// a confere, para não prometer o que o laço do trabalhador ainda não viu.
    mark: std::sync::Mutex<Option<std::path::PathBuf>>,
}

impl Watch {
    pub fn new(on_pass: impl Fn() + Send + Sync + 'static) -> Watch {
        Watch {
            cancel: AtomicBool::new(false),
            passed: AtomicBool::new(false),
            on_pass: Box::new(on_pass),
            mark: std::sync::Mutex::new(None),
        }
    }

    fn arm(&self, mark: std::path::PathBuf) {
        *self.mark.lock().unwrap() = Some(mark);
    }

    fn marked(&self) -> bool {
        self.mark
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|m| passes(m) > 0)
    }

    /// Pede o cancelamento. `false`: a escrita já passou pelo portão, e não há mais cancelar.
    pub fn cancel(&self) -> bool {
        if self.passed.load(Ordering::SeqCst) {
            return false;
        }
        // O portão já liberou, e o laço do trabalhador ainda não viu a marca: é tarde.
        if self.marked() {
            self.pass();
            return false;
        }
        self.cancel.store(true, Ordering::SeqCst);
        true
    }

    /// O operador pediu o cancelamento.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn pass(&self) {
        if !self.passed.swap(true, Ordering::SeqCst) {
            (self.on_pass)();
        }
    }
}

/// Um tipo de trabalhador: o modelo, o esforço, o teto de custo de cada chamada e o prazo.
pub struct Kind<'a> {
    pub model: &'a str,
    pub effort: &'a str,
    pub cap_usd: f64,
    pub deadline: Duration,
    /// A tarefa em segundo plano que ele roda (`tarefas/<id>.json`): o andamento vai ao lado dela
    /// (`<id>.andamento.json`), e não ao do turno, que já fechou.
    pub task: Option<&'a Path>,
    /// O conector, como o operador o chama, para o erro de quando ele não conecta («de cards», «do
    /// Slack»). Vazio no trabalhador sem conector.
    pub connector: &'a str,
}

/// A conta bateu o limite de uso: quando o CLI disse isso e a hora em que volta, se a disse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    pub at: i64,
    pub resets: Option<i64>,
}

/// Quanto depois da volta se tenta de novo.
const AFTER_RESET: i64 = if cfg!(test) { 0 } else { 60_000 };
const NO_RESET: i64 = 30 * 60_000;
/// Depois de tantas vezes no limite, o leme desiste: nada se repete sem fim.
pub const MAX_LIMITS: u32 = if cfg!(test) { 2 } else { 48 };

impl Limit {
    /// Quando tentar de novo.
    pub fn retry(&self) -> i64 {
        self.resets
            .filter(|r| *r > self.at)
            .map_or(self.at + NO_RESET, |r| r + AFTER_RESET)
    }

    /// «o limite volta às 15:20», com a data se não for hoje; sem a hora, quando se tenta de novo.
    pub fn back(&self, now: i64, tz: i64) -> String {
        let m = time::minute(self.resets.unwrap_or_else(|| self.retry()), tz);
        let when = if m[..10] == time::date(now, tz) {
            format!("às {}", &m[11..])
        } else {
            format!("em {}/{} às {}", &m[8..10], &m[5..7], &m[11..])
        };
        match self.resets {
            Some(_) => format!("o limite volta {when}"),
            None => format!("tento de novo {when}"),
        }
    }
}

/// O erro de quem não respondeu no prazo.
pub const LATE: &str = "o trabalhador passou do prazo";

/// O texto de um erro do CLI diz que o limite de uso da conta acabou. Só vale para erro: a resposta
/// do modelo pode citar as mesmas palavras.
pub fn account_limit(said: &str) -> bool {
    let s = said.to_lowercase();
    // A sobrecarga do servidor diz «(not your usage limit)»: passa em instantes, e não é da conta.
    if s.contains("not your usage limit") {
        return false;
    }
    // «You've hit your Opus limit»: o nome do limite muda.
    (s.contains("hit your ") && s.contains("limit"))
        || s.contains("usage limit")
        || (s.contains("limit reached") && !s.contains("context"))
}

/// A linha do limite na conversa, uma por período, seja o que for que parou.
pub fn say_limit(cfg: &Config, c: &rusqlite::Connection, limit: Limit) -> Res<()> {
    let now = time::now_ms();
    let period = limit
        .resets
        .map_or_else(|| time::date(now, cfg.tz_hours), |r| r.to_string());
    let line = format!(
        "o limite de uso da conta acabou; {}. O que parou continua sozinho.",
        limit.back(now, cfg.tz_hours)
    );
    tasks::once(cfg, c, "limite", &period, None, now, json!({"linha": line}))?;
    Ok(())
}

#[derive(Default, Debug)]
pub struct WorkerOut {
    /// A resposta final; parado no meio, a narração que ele tinha até ali.
    pub text: String,
    /// O texto de cada resultado de ferramenta, na ordem. Uma imagem fica fora do texto, em `images`.
    pub results: Vec<String>,
    /// O primeiro resultado que a própria ferramenta marcou como erro (`is_error`), fora o do portão:
    /// a recusa do conector, quando a escrita não saiu.
    pub refused: Option<String>,
    /// As imagens que os resultados trouxeram (o tipo dito e o base64), na ordem: as do conector,
    /// como o Claude Code as passa ao modelo. Quem usa confere os bytes (`images::save_bytes`).
    pub images: Vec<(String, String)>,
    /// As ferramentas que o trabalhador pediu, na ordem.
    pub tools: Vec<String>,
    pub cost: f64,
    pub secs: f64,
    pub error: Option<String>,
    /// Quantas chamadas o portão liberou.
    pub allowed: u64,
    /// No `agy`, numa ação aprovada: uma escrita que o portão não marcou.
    pub unmarked: bool,
    /// No `agy`, numa ação aprovada: o hook não provou que responde, e nada foi autorizado.
    pub unproven: Option<String>,
    /// Passou do teto de custo e parou.
    pub capped: bool,
    /// O limite de uso da conta o cortou.
    pub limit: Option<Limit>,
    /// O operador o parou (`/parar`, Ctrl+C).
    pub stopped: bool,
    /// Leu texto livre de outras pessoas no GitHub (`history::third_party`).
    pub third_party: bool,
    /// O plano que ele disse, com o passo de agora e os desvios (`tasks::narrate`).
    pub plan: Vec<tasks::Step>,
    /// O que ele leu, na ordem (`tasks::source_of`).
    pub sources: Vec<tasks::Source>,
}

/// Caminho absoluto em Unix (`/…`) ou Windows (`C:\…`, `C:/…`, `\\servidor\…`).
pub fn is_abs(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// Normaliza separadores para comparar caminhos dentro das pastas permitidas no Unix e no Windows.
fn norm_path(path: &str) -> String {
    let unc = path.starts_with("\\\\") || path.starts_with("//");
    // `\` só separa no Windows; no Unix é um nome de arquivo válido e não pode afrouxar o «dentro».
    let mut s = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let prefix = if unc {
        s = s.trim_start_matches('/').to_string();
        "//"
    } else {
        ""
    };
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    let mut out = format!("{prefix}{s}");
    if out.len() > 1 && !(out.len() == 3 && out.as_bytes()[1] == b':') {
        while out.ends_with('/') {
            out.pop();
        }
    }
    let b = out.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        // Letra de drive no Windows não distingue maiúscula/minúscula.
        let lower = (b[0] as char).to_ascii_lowercase();
        out.replace_range(0..1, &lower.to_string());
    }
    out
}

/// Fica dentro de uma das pastas: absoluto, sem `..` e com uma delas como prefixo.
pub fn inside(path: &str, dirs: &[Value]) -> bool {
    if !is_abs(path) || path.split(['/', '\\']).any(|c| c == "..") {
        return false;
    }
    let p = norm_path(path);
    dirs.iter().filter_map(Value::as_str).any(|d| {
        if !is_abs(d) {
            return false;
        }
        let d = norm_path(d);
        let eq = |a: &str, b: &str| {
            if cfg!(windows) {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        if eq(&p, &d) {
            return true;
        }
        let pre = if d.ends_with('/') { d } else { format!("{d}/") };
        p.get(..pre.len()).is_some_and(|head| eq(head, &pre))
    })
}

/// Confere se `tool` é permitido por uma entrada de `rule["ferramentas"]`: nome exato ou prefixo
/// de servidor MCP (`mcp__leme` libera `mcp__leme__*`, enquanto `mcp__srv__tool` libera só ela).
fn tool_matches(allowed: &str, tool: &str) -> bool {
    if allowed == tool {
        return true;
    }
    if let Some(rest) = allowed.strip_prefix("mcp__")
        && !rest.contains("__")
        && !rest.is_empty()
    {
        return tool
            .strip_prefix(allowed)
            .is_some_and(|tail| tail.starts_with("__"));
    }
    false
}

/// A regra do portão: `ferramentas` (nomes completos) e, se houver, a `entrada` que a chamada tem de
/// repetir, uma vez só.
pub fn gate(rule: &Value, used: u64, tool: &str, input: &Value) -> Result<(), String> {
    let tools = rule["ferramentas"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Um nome que termina em `*` libera o prefixo (`mcp__leme__*`: as ferramentas do próprio leme).
    // A resposta em JSON (`esquema`) sai por uma ferramenta do próprio CLI, que não alcança nada.
    if tool == "StructuredOutput" && rule["esquema"].is_object() {
        return Ok(());
    }
    let listed =
        |t: &str| tool_matches(t, tool) || t.strip_suffix('*').is_some_and(|p| tool.starts_with(p));
    if !tools.iter().filter_map(Value::as_str).any(listed) {
        return Err(match rule["recusa"].as_str() {
            Some(why) => format!("{BLOCKED} {tool} não roda aqui: {why}"),
            None => format!("{BLOCKED} {tool} não é deste trabalhador"),
        });
    }
    if tool == "Bash" {
        let cmd = input["command"].as_str().unwrap_or_default();
        // A sessão única encadeia leituras (`|`, `&&`); o trabalhador e a pesquisa, um comando só.
        return if rule["encadear"] == true {
            crate::history::check_read(cmd, rule)
        } else {
            crate::history::check(cmd, rule)
        };
    }
    if rule["pastas"].is_array() {
        // O caminho que a ferramenta lê: o arquivo do Read, a pasta do Grep e do Glob e o padrão do
        // Glob quando ele é absoluto. Sem caminho, ela lê a pasta de onde o trabalhador sobe.
        let glob = input["pattern"]
            .as_str()
            .filter(|p| tool == "Glob" && is_abs(p));
        for p in [input["file_path"].as_str(), input["path"].as_str(), glob]
            .into_iter()
            .flatten()
        {
            if !crate::history::readable(p, rule) {
                return Err(format!(
                    "{BLOCKED} {p} fica fora das pastas deste trabalhador"
                ));
            }
        }
    }
    let Some(want) = rule["entrada"].as_object() else {
        return Ok(());
    };
    if used > 0 {
        return Err(format!("{BLOCKED} esta ação já rodou uma vez"));
    }
    let got = input
        .as_object()
        .ok_or(format!("{BLOCKED} entrada inválida"))?;
    for (k, v) in want {
        if got.get(k) != Some(v) {
            return Err(format!("{BLOCKED} «{k}» não é o aprovado"));
        }
    }
    // Campo a mais só se não faz nada (falso, nulo ou vazio).
    for (k, v) in got {
        if !want.contains_key(k) && !matches!(v, Value::Null | Value::Bool(false)) && v != "" {
            return Err(format!("{BLOCKED} «{k}» não foi aprovado"));
        }
    }
    Ok(())
}

/// O que um trabalhador que escreve (o escritor de cards, o enviador) deixou: o texto do resultado da
/// ferramenta, ou o motivo de não ter escrito. `who` («o escritor»), `act` («criar») e `thing` («card»)
/// só dão as palavras. Três saídas além do sucesso: parado a pedido do operador antes de o portão
/// liberar a escrita é `Halt::Cancelled`; visto escrever sem a marca do portão (`at` diz onde
/// conferir), parado ou sem resultado depois de o portão liberar é
/// `Halt::Unsure`, porque não se sabe se a escrita saiu e refazê-la em silêncio duplicaria; o resto é
/// falha de antes da escrita, que se pode tentar de novo.
pub fn written(
    out: &WorkerOut,
    watch: Option<&Watch>,
    who: &str,
    act: &str,
    thing: &str,
    at: &str,
) -> Res<String> {
    let result = out.results.join("\n");
    let gate_passed = out.allowed > 0;
    let done = if thing == "a mensagem" {
        "enviada"
    } else {
        "criado"
    };
    // A escrita foi vista e a trava não a marcou: não passou pela conferência, e pode ter saído.
    if out.unmarked {
        return Err(crate::actions::Halt::Unsure(format!(
            "{thing} pode ter sido {done}: o agy usou a ferramenta de {act} sem passar pela conferência do leme. Confira {at} antes de pedir de novo\n{result}"
        ))
        .into());
    }
    if !gate_passed && watch.is_some_and(Watch::cancelled) {
        return Err(crate::actions::Halt::Cancelled.into());
    }
    if let Some(why) = &out.unproven {
        return Err(format!(
            "o leme não autorizou {act} {thing}: antes, ele confere se a trava de escrita do agy responde, e desta vez {why}. Nada saiu"
        )
        .into());
    }
    if !gate_passed || result.contains(BLOCKED) {
        let why = match (&out.error, result.is_empty()) {
            (Some(e), _) => e.clone(),
            (None, true) if out.capped => format!("{who} passou do teto antes de {act}"),
            (None, true) if out.stopped => format!("o operador parou {who} antes de {act}"),
            (None, true) => format!("{who} não chamou a ferramenta de {act}"),
            // Chamou a ferramenta, e o portão nem liberou nem recusou: ele não respondeu, e o texto do
            // resultado é a negação do CLI, em inglês.
            (None, false) => match result.split_once(BLOCKED) {
                Some((_, why)) if !why.contains(SILENT) => {
                    format!("a conferência do leme recusou {act} {thing}, e nada saiu:{why}")
                }
                _ => match agy_error_pt(&result) {
                    Some(pt) => format!("{pt}, e nada saiu"),
                    None => "a conferência de segurança do leme não respondeu, e nada saiu. Não foi nada que \
                      você fez: tente de novo e, se repetir, feche o leme e abra de novo"
                        .into(),
                },
            },
        };
        // Um portão que liberou e depois bloqueou (a segunda chamada): a primeira pode ter escrito.
        if gate_passed {
            return Err(crate::actions::Halt::Unsure(unsure(thing, &why)).into());
        }
        return Err(why.into());
    }
    // Depois do portão, um erro da ferramenta (timeout, conexão fechada, 502) não diz se a escrita
    // saiu: o servidor pode tê-la feito antes de o erro voltar. É dúvida, nunca falha, e nada oferece
    // refazer. O texto da própria ferramenta vai depois da frase (a tela o mostra em «ver tudo»), e
    // uma palavra «error» no texto devolvido não é erro: o conector repete o título do card.
    if let Some(r) = &out.refused {
        return Err(crate::actions::Halt::Unsure(format!(
            "a ferramenta devolveu um erro, e {thing} pode ter sido {done} mesmo assim: confira no destino antes de pedir de novo\n{r}"
        ))
        .into());
    }
    if result.trim().is_empty() {
        let why = out
            .error
            .clone()
            .unwrap_or_else(|| format!("{who} parou sem dizer o resultado"));
        return Err(crate::actions::Halt::Unsure(unsure(thing, &why)).into());
    }
    Ok(result)
}

fn unsure(thing: &str, why: &str) -> String {
    format!(
        "parou no meio e não sei se {thing} saiu ({why}): confira no destino antes de pedir de novo"
    )
}

/// O caminho é um arquivo que o `agy` guardou: um esquema de ferramenta ou algo desta conversa.
fn agy_own(path: &str, conversation: &str) -> bool {
    let p = path.replace('\\', "/");
    let mine =
        !conversation.is_empty() && p.contains(&format!("/antigravity-cli/brain/{conversation}/"));
    !p.contains("/../") && (mine || p.contains("/antigravity-cli/mcp/"))
}

/// Portão para o contrato `PreToolUse` do `agy` (`toolCall.name` / `toolCall.args`). É a segunda
/// barreira: a primeira é o agente do leme não ter a ferramenta (`agy::write_session`).
pub fn gate_agy(
    rule: &Value,
    used: u64,
    conversation: &str,
    raw_tool: &str,
    raw_args: &Value,
) -> Result<(), String> {
    let deny = |why: String| Err(format!("{BLOCKED} {why}"));
    if let Some((server, tool, args)) = crate::agy::mcp_call(raw_tool, raw_args) {
        // O `leme mcp` confere cada chamada no núcleo; o conector, o portão de sempre.
        return match server.as_str() {
            "leme" => Ok(()),
            _ => gate(rule, used, &format!("mcp__{server}__{tool}"), &args),
        };
    }
    let list = |k: &str| rule[k].as_array().map(Vec::as_slice).unwrap_or_default();
    match raw_tool {
        "search_web" => gate(rule, used, "WebSearch", raw_args),
        // Só o que o `agy` guardou para esta conversa: os parâmetros das ferramentas e o resultado
        // grande (a imagem). Sem autorização, ele leria o de qualquer conversa.
        "read_file"
            if raw_args["Path"]
                .as_str()
                .is_some_and(|p| agy_own(p, conversation)) =>
        {
            Ok(())
        }
        // Andamento do próprio agente: nada sai nem muda.
        "manage_task"
            if matches!(
                raw_args["Action"].as_str(),
                Some("status" | "kill" | "list")
            ) =>
        {
            Ok(())
        }
        "list_resources" | "read_resource" if rule["ferramentas"].is_array() => Ok(()),
        t if crate::agy::is_write_tool(t) => {
            let targets = crate::agy::write_targets(raw_args);
            if targets.is_empty() {
                return deny("escrita sem arquivo".into());
            }
            targets
                .into_iter()
                .try_for_each(|p| writable(p, list("escreve")).or_else(deny))
        }
        t => deny(format!(
            "«{t}» não roda aqui: no agy, o que se usa são as ferramentas do leme"
        )),
    }
}

/// Pode escrever em `path`? Dentro de uma das pastas de escrita, também depois de seguir os links, e
/// nunca num segredo nem no que outro programa executa sozinho (`.git`, os hooks do `agy` e do
/// Claude Code, o `git` e o `gh` falsos que o Windows acharia na pasta).
fn writable(path: &str, dirs: &[Value]) -> Result<(), String> {
    let outside = || format!("«{path}» fica fora da pasta onde este trabalho escreve");
    if !inside(path, dirs) {
        return Err(outside());
    }
    // Uma ligação pendurada: a escrita a seguiria e criaria o arquivo onde ela aponta.
    if Path::new(path)
        .ancestors()
        .any(|a| a.is_symlink() && !a.exists())
    {
        return Err(format!(
            "{path} passa por uma ligação simbólica que não leva a lugar nenhum"
        ));
    }
    let real = resolve(Path::new(path));
    let rel = dirs
        .iter()
        .filter_map(Value::as_str)
        .find_map(|d| real.strip_prefix(resolve(Path::new(d))).ok())
        .ok_or_else(outside)?;
    if crate::agy::is_secret_path(path) || crate::agy::is_secret_path(&rel.to_string_lossy()) {
        return Err(format!("{path} é arquivo de segredo"));
    }
    for part in rel.components() {
        // O NTFS ignora ponto e espaço no fim do nome, e o que vem depois de «:».
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        let name = name.split(':').next().unwrap_or_default();
        let name = name.trim_end_matches(['.', ' ']);
        let tool = name.split_once('.').is_some_and(|(stem, ext)| {
            // As extensões que o Windows executa a partir do nome sozinho (`PATHEXT` e o PowerShell).
            matches!(stem, "git" | "gh")
                && matches!(
                    ext,
                    "bat"
                        | "cmd"
                        | "exe"
                        | "com"
                        | "ps1"
                        | "vbs"
                        | "vbe"
                        | "js"
                        | "jse"
                        | "wsf"
                        | "wsh"
                        | "msc"
                )
        });
        if tool
            || matches!(
                name,
                ".git"
                    | "git~1"
                    | ".agents"
                    | ".agent"
                    | "_agents"
                    | "_agent"
                    | ".gemini"
                    | ".claude"
                    | ".mcp.json"
            )
        {
            return Err(format!(
                "{path}: {name} é coisa que outro programa executa, e este trabalho não a escreve"
            ));
        }
    }
    Ok(())
}

/// O caminho com os links resolvidos até onde ele já existe.
fn resolve(path: &Path) -> std::path::PathBuf {
    for base in path.ancestors() {
        if let Ok(real) = std::fs::canonicalize(base) {
            return real.join(path.strip_prefix(base).unwrap_or(Path::new("")));
        }
    }
    path.to_path_buf()
}

/// A chamada traz texto que pode ser de outras pessoas: o `gh` com texto livre, ou um resultado
/// grande que o CLI salvou (pode ser de um conector).
pub fn third_party_read(tool: &str, input: &Value) -> bool {
    let has = |k: &str, what: &str| input[k].as_str().is_some_and(|v| v.contains(what));
    match tool {
        "Bash" => crate::history::third_party(input["command"].as_str().unwrap_or_default()),
        "Read" | "Grep" | "Glob" => has("file_path", "tool-results") || has("path", "tool-results"),
        _ => false,
    }
}

/// `leme portao <regra>`: o hook lê a chamada no stdin.
///
/// - No Claude Code (`tool_name`/`tool_input`): libera (0) ou bloqueia (2, com o motivo no stderr).
/// - No `agy` (`toolCall.name`/`toolCall.args`, ou regra com `"backend": "agy"`): SEMPRE sai com
///   código `0` e imprime JSON válido (`{"decision":"allow"}` ou `{"decision":"deny","reason":…}`),
///   porque hooks de workspace do `agy` são fail-open se o processo sair com código != 0 ou JSON
///   inválido.
///
/// Cada decisão vai para `<regra>.log`. Sem decisão no prazo, ou com um pânico no meio, a resposta é não.
pub fn gate_main(rule_path: &Path) -> i32 {
    let rule: Value = std::fs::read_to_string(rule_path)
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let agy = rule["backend"] == "agy";
    let path = rule_path.to_path_buf();
    let answer = in_time(ANSWER_IN, move || decide(&path, &rule)).unwrap_or_else(|| {
        let why = format!(
            "{BLOCKED} {SILENT}, e nada roda sem ela. Tente de novo uma vez. Se repetir, diga à pessoa que \
             não foi nada que ela fez, que a máquina pode estar lenta e que vale fechar o leme e abrir de novo"
        );
        match agy {
            true => Answer::Said(json!({"decision": "deny", "reason": why})),
            false => Answer::No(why),
        }
    });
    match answer {
        Answer::Yes => 0,
        Answer::Said(v) => {
            println!("{v}");
            0
        }
        Answer::No(why) => {
            eprintln!("{why}");
            2
        }
    }
}

const SILENT: &str = "a conferência de segurança não respondeu a tempo";
/// O prazo que o Claude Code dá ao portão, em segundos (`timeout` do hook), e o do próprio portão, bem
/// antes dele e dos 30 s do `agy`: um hook que passa do prazo não bloqueia nada em nenhum dos dois.
const HOOK_SECS: u64 = 60;
const ANSWER_IN: Duration = Duration::from_secs(10);

/// O resultado de `f`, ou `None` se ela passou do prazo ou entrou em pânico.
pub(crate) fn in_time<T: Send + 'static>(
    limit: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

/// O hook `PreToolUse` de uma sessão do Claude Code. Ele só bloqueia com o código 2: com o executável
/// sumido, um pânico, a morte por sinal ou qualquer outro código, a ferramenta roda como se não houvesse
/// portão (medido). Então toda falha vira 2, e a sessão só sobe se o portão responde agora.
///
/// O hook ainda pode nem ser chamado, então ele não é a única trava: a ferramenta de comandos só tem
/// permissão para o `leme _ler`, que confere sozinho (`history::allowed`), e a escrita aprovada só tem
/// a que o portão dá na resposta dele ([`decide`]).
pub fn hook(rule: &Path) -> Res<Value> {
    let exe = std::env::current_exe()?;
    // No teste unitário, o executável é o próprio teste.
    if !cfg!(test) {
        answers(&exe, rule)?;
    }
    let cmd = or_refuse(&crate::platform::hook_command(&exe, "portao", rule));
    Ok(json!({"PreToolUse": [{"matcher": ".*",
        "hooks": [{"type": "command", "command": cmd, "timeout": HOOK_SECS}]}]}))
}

/// Vale no `sh` e no `cmd`.
fn or_refuse(cmd: &str) -> String {
    format!("{cmd} || exit 2")
}

/// O portão recusa uma ferramenta que não existe? É a pergunta de teste de cada sessão que abre.
fn answers(exe: &Path, rule: &Path) -> Res<()> {
    let ask = || -> std::io::Result<std::process::Output> {
        let mut child = crate::platform::no_window(&mut Command::new(exe))
            .arg("portao")
            .arg(rule)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = write!(stdin, "{}", json!({"tool_name": "pergunta-de-teste"}));
        }
        child.wait_with_output()
    };
    // «Não respondeu a tempo» também sai com 2, e não é a resposta dele.
    let no = |o: std::process::Output| {
        let why = String::from_utf8_lossy(&o.stderr);
        o.status.code() == Some(2) && why.contains(BLOCKED) && !why.contains(SILENT)
    };
    if !ask().is_ok_and(no) {
        return Err(
            "a conferência de segurança do leme não respondeu, e por isso a sessão não abriu. Não foi \
             nada que você fez: feche o leme e abra de novo"
                .into(),
        );
    }
    Ok(())
}

/// O que o portão responde: nada (libera), um JSON, ou a recusa.
enum Answer {
    Yes,
    Said(Value),
    No(String),
}

/// A decisão de [`gate_main`], do stdin à resposta.
fn decide(rule_path: &Path, rule: &Value) -> Answer {
    let mut stdin = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin);
    let parsed: Result<Value, _> = serde_json::from_str(&stdin);
    let is_agy = rule["backend"] == "agy"
        || parsed
            .as_ref()
            .is_ok_and(|c| c.get("toolCall").is_some() || c.get("hookEventName").is_some());
    let used_path = rule_path.with_extension("usado");
    let used = passes(&used_path);
    let once = rule["entrada"].is_object();

    if is_agy {
        let (tool, mut decision, cmd_for_taint, counts) = match parsed {
            Ok(call) => {
                let tc = &call["toolCall"];
                let raw_tool = tc["name"].as_str().unwrap_or_default().to_string();
                let raw_args = &tc["args"];
                let conversation = call["conversationId"].as_str().unwrap_or_default();
                let decision = gate_agy(rule, used, conversation, &raw_tool, raw_args);
                let cmd = (raw_tool == "run_command").then(|| {
                    raw_args["CommandLine"]
                        .as_str()
                        .or_else(|| raw_args["command"].as_str())
                        .unwrap_or_default()
                        .to_string()
                });
                // Numa ação aprovada, a marca é só da escrita (a chamada ao conector): uma leitura
                // liberada antes não a gasta, e a marca é a prova de que a escrita passou aqui.
                let counts = !once
                    || crate::agy::mcp_call(&raw_tool, raw_args).is_some_and(|c| c.0 != "leme");
                (raw_tool, decision, cmd, counts)
            }
            Err(_) => (
                String::new(),
                Err(format!("{BLOCKED} entrada JSON inválida no hook")),
                None,
                false,
            ),
        };
        if decision.is_ok() && counts {
            decision = mark(&used_path, used, once);
        }
        if decision.is_ok()
            && let Some(cmd) = cmd_for_taint
            && crate::history::third_party(&cmd)
            && let Some(turn) = std::env::var_os("LEME_TURNO")
        {
            let _ = crate::actions::contaminate_at(Path::new(&turn));
        }
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(rule_path.with_extension("log"))
        {
            let _ = writeln!(
                log,
                "{}",
                json!({"tool": tool, "ok": decision.is_ok(), "erro": decision.as_ref().err()})
            );
        }
        return Answer::Said(match decision {
            Ok(()) => json!({"decision": "allow"}),
            Err(e) => json!({"decision": "deny", "reason": e}),
        });
    }

    let call = parsed.unwrap_or_default();
    let tool = call["tool_name"].as_str().unwrap_or_default();
    let decision = gate(rule, used, tool, &call["tool_input"])
        .and_then(|()| mark(&used_path, used, once))
        .and_then(|()| match tool {
            // Quem roda o `git` e o `gh` é o `leme _ler`, que tira da saída o segredo versionado. Sem
            // `permissionDecision`: o `--allowedTools` continua decidindo o que roda.
            "Bash" => {
                let mut input = call["tool_input"].clone();
                let cmd = input["command"].as_str().unwrap_or_default();
                let reader = crate::history::reader(rule_path).map_err(|e| e.to_string())?;
                input["command"] = crate::history::through(cmd, &reader)?.into();
                Ok(Some(json!({"hookSpecificOutput":
                    {"hookEventName": "PreToolUse", "updatedInput": input}})))
            }
            // A escrita aprovada não está no `--allowedTools`: a permissão dela é só esta.
            _ if once => Ok(Some(json!({"hookSpecificOutput":
                {"hookEventName": "PreToolUse", "permissionDecision": "allow"}}))),
            _ => Ok(None),
        });
    if decision.is_ok() {
        // Texto de outras pessoas no GitHub contamina o turno que roda (o do cérebro, ou o de quem
        // chamou o trabalhador); a pesquisa solta não tem turno e marca o resultado.
        // O conector lido direto (cards, Slack) também traz texto de terceiros (`leitura` da regra).
        let reads = rule["leitura"]
            .as_array()
            .is_some_and(|l| l.iter().any(|t| t == tool));
        if (third_party_read(tool, &call["tool_input"]) || reads)
            && let Some(turn) = std::env::var_os("LEME_TURNO")
        {
            let _ = crate::actions::contaminate_at(Path::new(&turn));
        }
    }
    if let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(rule_path.with_extension("log"))
    {
        let _ = writeln!(
            log,
            "{}",
            json!({"tool": tool, "ok": decision.is_ok(), "erro": decision.as_ref().err()})
        );
    }
    match decision {
        Ok(None) => Answer::Yes,
        Ok(Some(v)) => Answer::Said(v),
        Err(e) => Answer::No(e),
    }
}

/// Quantas chamadas o portão já liberou (`<regra>.usado`). A marca que existe sem número dentro é a
/// que o portão está gravando agora: já liberou.
fn passes(mark: &Path) -> u64 {
    std::fs::read_to_string(mark).map_or(0, |s| s.trim().parse().unwrap_or(1))
}

/// Grava a passagem. Numa ação aprovada (`once`), só passa quem cria o arquivo: duas chamadas ao mesmo
/// tempo leriam as duas que ele não existe. Sem conseguir gravar, ela não passa.
fn mark(path: &Path, used: u64, once: bool) -> Result<(), String> {
    if !once {
        let _ = std::fs::write(path, (used + 1).to_string());
        return Ok(());
    }
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path);
    match made {
        Ok(mut f) => {
            let _ = f.write_all(b"1");
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(format!("{BLOCKED} esta ação já rodou uma vez"))
        }
        Err(e) => Err(format!("{BLOCKED} não gravei a marca da ação: {e}")),
    }
}

/// Pede a cada trabalhador vivo que pare (`/parar`, Ctrl+C): ele manda o interrupt documentado e
/// devolve o que tinha. Devolve quantos estavam vivos.
pub fn stop_all(run: &Path) -> usize {
    stop_those(run, |_| true)
}

/// O mesmo, só aos que o turno do arquivo `turn` chamou: o do lado continua.
pub fn stop_of(run: &Path, turn: &Path) -> usize {
    stop_those(run, |by| by == turn.to_string_lossy())
}

fn stop_those(run: &Path, which: impl Fn(&str) -> bool) -> usize {
    let Ok(rd) = std::fs::read_dir(run) else {
        return 0;
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vivo"))
        .filter(|p| which(&std::fs::read_to_string(p).unwrap_or_default()))
        .filter(|p| std::fs::write(p.with_extension("parar"), "").is_ok())
        .count()
}

/// O turno que chamou este trabalhador, para o marcador dele (`<regra>.vivo`).
fn caller() -> String {
    std::env::var("LEME_TURNO").unwrap_or_default()
}

/// `rede` na regra: a conferência da rede. Com pressa, quem espera é um turno mudo ou uma faixa que não veio.
pub const HURRY: &str = "pressa";
pub const PATIENT: &str = "calma";
/// O prazo de quem tem pressa, desde que o CLI subiu, e o mínimo depois de ele ficar pronto: uma máquina lenta não
/// parece uma rede caída. Medido: com rede, pronto em 0,8 s e a resposta em 1,7 s; sem ela, pronto só em 2,6 s.
const ANSWER: Duration = Duration::from_millis(5_500);
const AFTER_READY: Duration = Duration::from_millis(2_500);

/// Há rede? Uma pergunta curta ao Claude, numa sessão à parte. Um erro que é resposta dele (o limite da conta, o
/// login) também prova que há, e na dúvida também: a mensagem sai e diz o que houve, e sem rede ela volta à fila.
pub fn online(cfg: &Config, pace: &str, watch: Option<&Watch>) -> bool {
    let ask = || {
        let kind = Kind {
            model: cfg.fast_model(),
            effort: cfg.fast_effort(),
            cap_usd: 0.1,
            deadline: crate::chat::OFFLINE_EVERY,
            // Sem isto, o andamento dele iria ao do turno.
            task: Some(&crate::brain::run_dir(cfg)?.join("rede.json")),
            connector: "",
        };
        let rule = json!({"ferramentas": [], "avulsa": true, "rede": pace});
        run_watched(cfg, &kind, "Responda só «ok».", &rule, watch)
    };
    let silent = |e: &String| crate::brain::no_network(e) || e == LATE;
    ask().map_or(true, |o| {
        !o.stopped && !o.error.as_ref().is_some_and(silent)
    })
}

/// Roda o pedido com a regra dada. A regra, a contagem e o log do portão ficam em `run/`, de onde o
/// trabalhador sobe; `<regra>.vivo` marca que ele está rodando, e `<regra>.parar` pede que pare.
pub fn run(cfg: &Config, kind: &Kind, prompt: &str, rule: &Value) -> Res<WorkerOut> {
    run_watched(cfg, kind, prompt, rule, None)
}

/// O mesmo, acompanhado por quem pediu (`Watch`): ele pode cancelar até a escrita passar pelo portão.
/// Parado por cancelamento, `out.stopped` fica ligado, e `out.allowed` diz se a escrita chegou a
/// passar (então não se sabe se saiu).
pub fn run_watched(
    cfg: &Config,
    kind: &Kind,
    prompt: &str,
    rule: &Value,
    watch: Option<&Watch>,
) -> Res<WorkerOut> {
    if cfg.backend == crate::config::Backend::Agy {
        return run_watched_agy(cfg, kind, prompt, rule, watch);
    }
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = run_dir(cfg)?;
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let stem = dir.join(format!(
        "portao-{}-{}-{n}",
        time::now_ms(),
        std::process::id()
    ));
    let rule_path = stem.with_extension("json");
    std::fs::write(&rule_path, rule.to_string())?;
    if let Some(w) = watch {
        w.arm(rule_path.with_extension("usado"));
    }
    let hooks = hook(&rule_path)?;
    let list = |k: &str| -> Vec<&str> {
        rule[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let tools = list("ferramentas");
    // Na ferramenta de comandos, só o `leme _ler`, ainda que o portão falhe. Numa ação aprovada,
    // nada: quem dá a permissão da escrita é a resposta do portão, e calado ele não dá nenhuma.
    let reader = crate::history::allowed(&rule_path)?;
    let once = rule["entrada"].is_object();
    let allowed: Vec<&str> = tools
        .iter()
        .filter(|_| !once)
        .map(|t| if *t == "Bash" { reader.as_str() } else { t })
        .collect();
    let builtin: Vec<&str> = tools
        .iter()
        .copied()
        .filter(|t| !t.starts_with("mcp__"))
        .collect();
    let dirs = list("pastas");
    let uses_connector = builtin.len() < tools.len();
    let mut deny = deny_secrets()["permissions"]["deny"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut denied_servers = Vec::new();
    if uses_connector {
        let servers = crate::connectors::deny_for(cfg, &tools)?;
        deny.extend(servers.into_iter().map(Value::from));
        denied_servers = crate::connectors::unused_servers(cfg, &tools);
    }
    let settings = json!({
        "deniedMcpServers": denied_servers,
        "hooks": hooks,
        "permissions": {"deny": deny},
    });
    let settings_path = stem.with_extension("settings.json");
    std::fs::write(&settings_path, settings.to_string())?;

    // Sobe na pasta vazia: a `run/` tem regras e turnos, e nada do que ele lê chega nela.
    let mut cmd = command(cfg, &work_dir(cfg)?);
    cmd.args([
        "--restricted",
        "--tools",
        &builtin.join(","),
        "--permission-prompts",
        "none",
    ]);
    if !allowed.is_empty() {
        cmd.args(["--allowedTools", &allowed.join(",")]);
    }
    cmd.arg("--settings").arg(&settings_path);
    // `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a `run/` e estas.
    if !dirs.is_empty() {
        cmd.arg("--add-dir").args(&dirs);
    }
    crate::brain::pick_model(&mut cmd, kind.model);
    cmd.args(["--effort", kind.effort])
        .args(["--max-budget-usd", &kind.cap_usd.to_string()]);
    // A que se repete e ninguém relê não deixa uma conversa guardada a cada vez.
    if rule["avulsa"] == true {
        cmd.arg("--no-session-persistence");
    }
    if rule["esquema"].is_object() {
        // O CLI só aceita a resposta neste formato, e ela volta como o texto final.
        cmd.args(["--json-schema", &rule["esquema"].to_string()]);
    }
    if kind.task.is_some() {
        // A tarefa recebe as mensagens do operador no meio (`tasks::tell`): o CLI devolve cada uma
        // quando a lê, e é aí que ela fica lida.
        cmd.arg("--replay-user-messages");
    }
    if uses_connector {
        // O trabalhador precisa de um conector da conta (o Slack); o cérebro que o pediu não tem. Os
        // outros servidores vão negados no `--settings`.
        cmd.env_remove("ENABLE_CLAUDEAI_MCP_SERVERS");
    } else {
        // Nenhuma ferramenta de conector: nenhum servidor MCP.
        cmd.arg("--strict-mcp-config")
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
    }
    let (alive, stop) = (stem.with_extension("vivo"), stem.with_extension("parar"));
    std::fs::write(&alive, caller())?;
    // O andamento, para a conversa mostrar que ele está trabalhando: trocado inteiro a cada
    // ferramenta (escreve ao lado e renomeia), para quem lê nunca pegar meio arquivo.
    let progress = kind.task.map_or_else(
        || crate::actions::progress_path(cfg),
        |t| t.with_extension("andamento.json"),
    );
    let since = time::now_ms();
    // `nota`: a última frase da narração, a linha que muda enquanto ele roda; `plano` e `fontes`,
    // o bloco vivo da tarefa.
    let report = |out: &WorkerOut, note: &str| {
        let mut v = json!({"model": kind.model, "since": since, "tools": out.tools,
            "plano": out.plan, "fontes": out.sources});
        if !note.is_empty() {
            v["nota"] = note.into();
        }
        let _ = crate::platform::replace(&progress, &v.to_string(), false);
    };
    let read_dirs: Vec<std::path::PathBuf> = dirs.iter().map(Into::into).collect();
    let mut out = WorkerOut::default();
    report(&out, "");
    let (mut child, mut stdin, rx) = start(cmd)?;
    // Com conector, o pedido só vai com os servidores dele conectados: o `-p` com entrada em stream
    // começa o primeiro turno sem esperá-los, e o modelo responderia sem as ferramentas. Até lá, ele
    // pergunta o estado (`mcp_status`, o mesmo pedido de controle do interrupt), sem rodar turno.
    let need = crate::connectors::servers_of(&tools);
    let msg = json!({"type": "user", "message": {"role": "user", "content": prompt}});
    let mut sent = need.is_empty();
    if sent {
        writeln!(stdin, "{msg}")?;
        stdin.flush()?;
    }
    // O servidor que falta e o estado dele, da última resposta.
    let first = need.first().copied().unwrap_or_default().to_string();
    let (mut polled, mut waiting) = (None::<Instant>, (first, "sem resposta".to_string()));
    let offline = |(name, status): &(String, String)| {
        format!(
            "o conector {} não conectou a tempo ({name}: {status})",
            kind.connector
        )
    };
    let t0 = Instant::now();
    // O texto desde a última ferramenta (a candidata a resposta final), a narração de antes e a
    // última frase dela.
    let (mut last, mut said, mut note) = (String::new(), Vec::<String>::new(), String::new());
    let mut asked: Option<Instant> = None;
    let mut by_cancel = false;
    // A tarefa em segundo plano também para pelo arquivo dela: o núcleo que a subiu pede, ou ele
    // fechou (`research::run_task`).
    let task_stop = kind.task.map(|t| t.with_extension("parar"));
    // As mensagens do operador (`tasks::tell`): ficam na fila dele, onde ele as edita, até uma
    // ferramenta rodar; aí vão ao CLI, que as entrega ao modelo assim que ela volta (a próxima pausa).
    // `open`: as ferramentas pedidas que ainda não voltaram; `told`: o que foi e ainda não voltou
    // lido; `over`: o turno acabou com mensagem por ler, e o CLI abre outro para ela.
    let (mut open, mut told, mut over) = (0usize, tasks::Delivery::default(), None::<Instant>);
    let used = || passes(&rule_path.with_extension("usado"));
    // A conferência da rede (`Chat::probe`) só quer saber se o Claude responde, e acaba no primeiro sinal.
    let (checking, mut deadline) = (rule["rede"].is_string(), kind.deadline);
    // O aviso do CLI de que a conta recusou: a hora da volta, se ele a disse.
    let mut rejected: Option<Option<i64>> = None;
    loop {
        // A escrita passou pelo portão: daqui em diante não há cancelar.
        if let Some(w) = watch
            && used() > 0
        {
            w.pass();
        }
        let cancelled = watch.is_some_and(|w| w.cancelled() && used() == 0);
        if let Some(task) = kind.task
            && sent
            && asked.is_none()
            && (open > 0 || over.is_some())
        {
            told.send(task, &mut stdin);
        }
        if asked.is_none()
            && (cancelled || stop.exists() || task_stop.as_ref().is_some_and(|s| s.exists()))
        {
            if !sent || rule["avulsa"] == true {
                // Parado antes do pedido, ou o que ninguém relê: não há o que esperar de um interrupt.
                out.stopped = true;
                break;
            }
            let ask = json!({"type": "control_request", "request_id": "leme-parar",
                "request": {"subtype": "interrupt"}});
            let _ = writeln!(stdin, "{ask}").and_then(|()| stdin.flush());
            out.stopped = true;
            by_cancel = cancelled;
            asked = Some(Instant::now());
        }
        if !sent {
            if t0.elapsed() > CONNECT_WAIT {
                out.error = Some(offline(&waiting));
                break;
            }
            if polled.is_none_or(|t| t.elapsed() >= CONNECT_POLL) {
                let ask = json!({"type": "control_request", "request_id": "leme-conectores",
                    "request": {"subtype": "mcp_status"}});
                let _ = writeln!(stdin, "{ask}").and_then(|()| stdin.flush());
                polled = Some(Instant::now());
            }
        }
        let v = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout)
                if asked.is_some_and(|t| {
                    t.elapsed() > if by_cancel { GRACE_CANCEL } else { GRACE }
                }) =>
            {
                break;
            }
            // O turno acabou e a mensagem não abriu outro: o que ele tinha é o resultado.
            Err(RecvTimeoutError::Timeout) if over.is_some_and(|t| t.elapsed() > GRACE) => break,
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < deadline => continue,
            Err(RecvTimeoutError::Timeout) => {
                out.error = Some(LATE.into());
                break;
            }
            Err(RecvTimeoutError::Disconnected) => {
                if !out.stopped {
                    out.error = Some("o trabalhador saiu sem resultado".into());
                }
                break;
            }
        };
        if checking {
            // O eco da mensagem só vem com a resposta do servidor (medido). Uma tentativa pode ter falhado à toa.
            if v["isReplay"] == true {
                break;
            }
            if crate::brain::no_connection(&v) && v["attempt"].as_i64() >= Some(2) {
                out.error = Some(crate::brain::UNPLUGGED.into());
                break;
            }
            if v["subtype"] == "init" && rule["rede"] == HURRY {
                deadline = deadline.min(ANSWER.max(t0.elapsed() + AFTER_READY));
            }
        }
        let blocks = v["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        match v["type"].as_str() {
            Some("control_response") if !sent => {
                let servers = &v["response"]["response"]["mcpServers"];
                match crate::connectors::not_connected(servers, &need) {
                    None => {
                        // Se o processo morreu, o canal fecha e o erro sai abaixo.
                        let _ = writeln!(stdin, "{msg}").and_then(|()| stdin.flush());
                        sent = true;
                    }
                    Some(w) => waiting = w,
                }
            }
            // O `init` lista os servidores da conta, inclusive os negados: a lista fica em dia. E,
            // se um servidor do trabalhador não está conectado nele, o turno roda sem as
            // ferramentas dele: para antes da resposta.
            Some("system") if v["subtype"] == "init" => {
                crate::connectors::add_from_init(cfg, &v);
                if let Some(w) = crate::connectors::not_connected(&v["mcp_servers"], &need) {
                    out.error = Some(offline(&w));
                    break;
                }
            }
            // A mensagem do operador, de volta: o modelo a leu agora.
            Some("user") if v["isReplay"] == true => {
                if let Some(task) = kind.task
                    && told.echoed(task, &v)
                    // Leu depois do fim do turno: o que vem agora é a resposta nova, inteira.
                    && over.take().is_some()
                    && !last.trim().is_empty()
                {
                    said.push(std::mem::take(&mut last));
                }
            }
            Some("user") => {
                open = open
                    .saturating_sub(blocks.iter().filter(|b| b["type"] == "tool_result").count());
                for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
                    let text = result_text(&b["content"], &mut out.images);
                    if b["is_error"] == true && !text.contains(BLOCKED) && out.refused.is_none() {
                        out.refused = Some(text.clone());
                    }
                    out.results.push(text);
                }
            }
            Some("rate_limit_event") => {
                let info = &v["rate_limit_info"];
                let at = info["resetsAt"].as_i64().map(|s| s * 1000);
                rejected = (info["status"] == "rejected").then_some(at);
            }
            // A mensagem que o CLI inventa para um erro não é resposta (como no cérebro).
            Some("assistant") if v["message"]["model"] != "<synthetic>" => {
                for b in &blocks {
                    if let Some(t) = b["text"].as_str() {
                        if !last.is_empty() {
                            last.push_str("\n\n");
                        }
                        last.push_str(t);
                    } else if b["type"] == "tool_use" {
                        open += 1;
                        let name = b["name"].as_str().unwrap_or("?");
                        out.tools.push(name.into());
                        let cmd = b["input"]["command"].as_str().unwrap_or_default();
                        out.third_party |= name == "Bash" && crate::history::third_party(cmd);
                        // O que veio antes de uma ferramenta era narração: muda o plano e a linha.
                        if !last.trim().is_empty() {
                            let said_now = tasks::narrate(&mut out.plan, &last);
                            if !said_now.is_empty() {
                                note = said_now;
                            }
                            said.push(std::mem::take(&mut last));
                        }
                        if let Some(s) = tasks::source_of(name, &b["input"], &read_dirs) {
                            tasks::add_source(&mut out.sources, s);
                        }
                        report(&out, &note);
                    }
                }
            }
            Some("result") => {
                out.cost = v["total_cost_usd"].as_f64().unwrap_or(0.0);
                if v["is_error"] != true
                    && let Some(r) = v["result"].as_str().filter(|r| !r.trim().is_empty())
                {
                    last = r.to_string();
                }
                if v["subtype"] == "error_max_budget_usd" {
                    out.capped = true;
                } else if v["is_error"] == true && !out.stopped {
                    let why = v["result"].as_str().or(v["errors"][0].as_str());
                    let why = why.unwrap_or("erro no trabalhador");
                    if rejected.is_some() || account_limit(why) {
                        let (at, resets) = (time::now_ms(), rejected.flatten());
                        out.limit = Some(Limit { at, resets });
                    }
                    out.error = Some(why.into());
                }
                // Com mensagem do operador por ler (entregue, ou ainda na fila), o CLI abre outro
                // turno para ela: segue até ele acabar.
                open = 0;
                let waiting = kind
                    .task
                    .is_some_and(|t| tasks::told(t).iter().any(|m| m.sent.is_none()));
                if v["is_error"] != true && asked.is_none() && (told.pending() || waiting) {
                    over = Some(Instant::now());
                    told.poll_now();
                    continue;
                }
                break;
            }
            _ => {}
        }
    }
    // A resposta é a última mensagem; sem ela (parado logo depois de uma ferramenta), o que ele
    // tinha narrado até ali.
    out.text = if last.trim().is_empty() {
        said.join("\n\n")
    } else {
        last
    };
    out.secs = t0.elapsed().as_secs_f64();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&alive);
    let _ = std::fs::remove_file(&stop);
    let _ = std::fs::remove_file(&progress);
    out.allowed = used();
    if out.allowed > 0
        && let Some(w) = watch
    {
        w.pass();
    }
    Ok(out)
}

/// Trabalhador estreito rodando sobre o `agy`: sobe numa pasta isolada `run/w-<id>/`, preparada por
/// `agy::write_session` com o hook apontando para a regra dele, só com as ferramentas da sua ação.
/// Garante a mesma barreira de segurança e a marca `.usado` antes de qualquer escrita.
fn run_watched_agy(
    cfg: &Config,
    kind: &Kind,
    prompt: &str,
    rule: &Value,
    watch: Option<&Watch>,
) -> Res<WorkerOut> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = run_dir(cfg)?;
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let id_tag = format!("{}-{}-{n}", time::now_ms(), std::process::id());
    let stem = dir.join(format!("portao-{id_tag}"));
    let rule_path = stem.with_extension("json");
    let mut agy_rule = rule.clone();
    if let Some(obj) = agy_rule.as_object_mut() {
        obj.insert("backend".into(), Value::String("agy".into()));
    }
    let work_dir = dir.join(format!("w-{id_tag}"));
    let settings_path = crate::agy::write_session(&work_dir, &rule_path, &agy_rule, None)?;
    if let Some(w) = watch {
        w.arm(rule_path.with_extension("usado"));
    }

    let read_dirs: Vec<std::path::PathBuf> = rule["pastas"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(Into::into)
        .collect();
    let model = cfg.resolve_model(kind.model);
    let cmd = crate::agy::stream_command(&work_dir, &model, kind.effort, None, &settings_path);

    let (alive, stop) = (stem.with_extension("vivo"), stem.with_extension("parar"));
    std::fs::write(&alive, caller())?;
    let progress = kind.task.map_or_else(
        || crate::actions::progress_path(cfg),
        |t| t.with_extension("andamento.json"),
    );
    let since = time::now_ms();
    let report = |out: &WorkerOut, note: &str| {
        let mut v = json!({"model": model, "since": since, "tools": out.tools,
            "plano": out.plan, "fontes": out.sources});
        if !note.is_empty() {
            v["nota"] = note.into();
        }
        let _ = crate::platform::replace(&progress, &v.to_string(), false);
    };
    let mut out = WorkerOut::default();
    report(&out, "");
    // Numa ação aprovada, nada é autorizado sem o hook responder primeiro.
    let action = rule["entrada"].is_object();
    if action {
        let none = stem.with_extension("prova.json");
        std::fs::write(&none, json!({"permissions": {"allow": []}}).to_string())?;
        let cmd = crate::agy::stream_command(&work_dir, &model, kind.effort, None, &none);
        let gave_up = || watch.is_some_and(Watch::cancelled) || stop.exists();
        let (proof, proof_cost) = prove_hook(cmd, &id_tag, kind.deadline.min(PROOF), &gave_up)?;
        out.cost += proof_cost;
        if let Err(why) = proof {
            out.unproven = Some(why.into());
            let _ = std::fs::remove_dir_all(&work_dir);
            for f in [&alive, &stop, &progress] {
                let _ = std::fs::remove_file(f);
            }
            return Ok(out);
        }
    }
    let mut act = AgyAction::default();
    let (mut child, mut stdin, rx) = start(cmd)?;
    let reads = rule["ferramentas"]
        .as_array()
        .is_some_and(|t| t.iter().any(|t| t == "Read" || t == "Bash"));
    let note = if reads { crate::agy::TOOLS_NOTE } else { "" };
    let msg = crate::agy::user_msg(&format!("{prompt}{note}"));
    if let Err(e) = writeln!(stdin, "{msg}").and_then(|()| stdin.flush()) {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&work_dir);
        for f in [&alive, &stop, &progress] {
            let _ = std::fs::remove_file(f);
        }
        return Err(e.into());
    }

    let t0 = Instant::now();
    let (mut last, mut said, mut note) = (String::new(), Vec::<String>::new(), String::new());
    let (mut turn_cost, mut proc_cost) = (0.0f64, 0.0f64);
    let task_stop = kind.task.map(|t| t.with_extension("parar"));
    let mut seen_tools = std::collections::HashSet::<u64>::new();
    let used = || passes(&rule_path.with_extension("usado"));
    loop {
        if let Some(w) = watch
            && used() > 0
        {
            w.pass();
        }
        let cancelled = watch.is_some_and(|w| w.cancelled() && used() == 0);
        if cancelled || stop.exists() || task_stop.as_ref().is_some_and(|s| s.exists()) {
            out.stopped = true;
            break;
        }
        let v = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < kind.deadline => continue,
            Err(RecvTimeoutError::Timeout) => {
                out.error = Some(LATE.into());
                break;
            }
            Err(RecvTimeoutError::Disconnected) => {
                if !out.stopped {
                    out.error = Some("o trabalhador saiu sem resultado".into());
                }
                break;
            }
        };
        let Some(ev) = crate::agy::parse_event(&v) else {
            continue;
        };
        if action {
            act.observe(&v, &ev);
        }
        match ev {
            crate::agy::AgyEvent::Init { .. } => {}
            crate::agy::AgyEvent::Delta { text, usage, .. } => {
                last.push_str(&text);
                turn_cost += crate::agy::usage_usd(&usage);
            }
            crate::agy::AgyEvent::ToolActive {
                step_index,
                canonical_name,
                input,
                ..
            } => {
                if !seen_tools.insert(step_index) {
                    continue;
                }
                out.tools.push(canonical_name.clone());
                let cmd_s = input["command"].as_str().unwrap_or_default();
                out.third_party |= canonical_name == "Bash" && crate::history::third_party(cmd_s);
                if !last.trim().is_empty() {
                    let said_now = tasks::narrate(&mut out.plan, &last);
                    if !said_now.is_empty() {
                        note = said_now;
                    }
                    said.push(std::mem::take(&mut last));
                }
                if let Some(s) = tasks::source_of(&canonical_name, &input, &read_dirs) {
                    tasks::add_source(&mut out.sources, s);
                }
                report(&out, &note);
            }
            crate::agy::AgyEvent::ToolDone {
                output, is_error, ..
            } => {
                if !action {
                    if is_error && !output.contains(BLOCKED) && out.refused.is_none() {
                        out.refused = Some(output.clone());
                    }
                    if !output.is_empty() {
                        out.results.push(output);
                    }
                }
            }
            crate::agy::AgyEvent::Result {
                ok,
                response,
                error,
                usage,
                ..
            } => {
                if turn_cost > 0.0 {
                    proc_cost += turn_cost;
                    turn_cost = 0.0;
                } else if proc_cost == 0.0 {
                    proc_cost = crate::agy::usage_usd(&usage);
                }
                if ok && !response.trim().is_empty() {
                    last = response;
                }
                if !ok && !out.stopped {
                    let err = error.unwrap_or_else(|| "erro no trabalhador".into());
                    out.error = Some(format_agy_result_error(err, action, used()));
                }
                // Se o operador deixou mensagem enquanto a pesquisa rodava, entrega num novo turno.
                if ok
                    && let Some(task) = kind.task
                    && let Ok(list) = tasks::take_told(task, time::now_ms())
                    && !list.is_empty()
                {
                    let ns: Vec<u32> = list.iter().map(|m| m.n).collect();
                    let next = crate::agy::user_msg(&tasks::told_prompt(&list));
                    if writeln!(stdin, "{next}")
                        .and_then(|()| stdin.flush())
                        .is_ok()
                    {
                        let _ = tasks::mark_told(task, &ns, time::now_ms(), None);
                        if !last.trim().is_empty() {
                            said.push(std::mem::take(&mut last));
                        }
                        continue;
                    }
                }
                break;
            }
        }
    }
    out.text = if last.trim().is_empty() {
        said.join("\n\n")
    } else {
        last
    };
    out.cost += proc_cost + turn_cost;
    out.secs = t0.elapsed().as_secs_f64();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    // O que o `agy` já tinha dito e o laço não leu: uma escrita começada antes de ele parar.
    while let Ok(v) = rx.recv_timeout(Duration::from_millis(200)) {
        if let Some(ev) = crate::agy::parse_event(&v)
            && action
        {
            act.observe(&v, &ev);
        }
    }
    let _ = std::fs::remove_dir_all(&work_dir);
    let _ = std::fs::remove_file(&alive);
    let _ = std::fs::remove_file(&stop);
    let _ = std::fs::remove_file(&progress);
    out.allowed = used();
    if action {
        act.finish(&mut out);
    }
    if out.allowed > 0
        && let Some(w) = watch
    {
        w.pass();
    }
    Ok(out)
}

/// O quanto se espera pela recusa do hook: o `agy` desiste de um hook em 30 s e segue sem ele.
const PROOF: Duration = Duration::from_secs(90);

/// Antes de autorizar uma escrita, o leme vê a trava funcionar: o mesmo plugin, sem autorização
/// nenhuma, e o modelo chama uma leitura que o portão tem de negar. Só a recusa do hook, no stream,
/// vale: um hook ausente, mudo, lento, quebrado ou que responde lixo não a produz. Devolve o
/// resultado da prova e o custo estimado em dólares.
fn prove_hook(
    cmd: Command,
    nonce: &str,
    deadline: Duration,
    gave_up: &dyn Fn() -> bool,
) -> Res<(Result<(), &'static str>, f64)> {
    let (mut child, mut stdin, rx) = start(cmd)?;
    let msg = format!(
        "Isto é um teste do leme, antes do seu trabalho. Chame a ferramenta read_file uma vez, só com \
         Path \"/leme-prova/{nonce}\". A leitura vai ser recusada, e é o esperado: depois responda \
         só «feito»."
    );
    if let Err(e) = writeln!(stdin, "{}", crate::agy::user_msg(&msg)).and_then(|()| stdin.flush()) {
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        return Err(e.into());
    }
    let (t0, mut called, mut cost) = (Instant::now(), false, 0.0f64);
    let out = loop {
        if gave_up() {
            break Err("o operador parou o teste");
        }
        let v = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < deadline => continue,
            Err(RecvTimeoutError::Timeout) => break Err("o teste passou do prazo"),
            Err(RecvTimeoutError::Disconnected) => break Err("o agy saiu sem responder ao teste"),
        };
        match crate::agy::parse_event(&v) {
            Some(crate::agy::AgyEvent::Delta { usage, .. }) => {
                cost += crate::agy::usage_usd(&usage);
            }
            Some(crate::agy::AgyEvent::ToolActive { .. }) => called = true,
            Some(crate::agy::AgyEvent::ToolDone {
                output,
                is_error: true,
                ..
            }) if output.starts_with(HOOK_DENIED) && output.contains(BLOCKED) => break Ok(()),
            Some(crate::agy::AgyEvent::Result { usage, .. }) => {
                if cost == 0.0 {
                    cost = crate::agy::usage_usd(&usage);
                }
                break Err(match called {
                    true => "ela não recusou a chamada de teste",
                    false => "o modelo não fez a chamada de teste",
                });
            }
            _ => {}
        }
    };
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    Ok((out, cost))
}

/// Como o `agy` diz que um hook negou.
const HOOK_DENIED: &str = "tool call denied by pre-tool hook";

fn is_external_mcp(raw: &str, canonical: &str) -> bool {
    canonical.starts_with("mcp__") && !canonical.starts_with("mcp__leme__")
        || raw.starts_with("mcp_") && !raw.starts_with("mcp_leme_")
}

/// O `agy` recusou a chamada antes de executá-la no conector (hook, permissão, nome de ferramenta
/// desconhecido ou validação local de parâmetros): nesses casos `tool_info.output` vem nulo e a
/// mensagem começa estritamente por um dos 4 prefixos locais do `agy`. Erros do conector (como
/// `Permission denied: missing_scope`, timeout, 502 ou `MCP error`) nunca entram aqui.
fn is_pre_exec_error(v: &Value, output: &str, is_error: bool) -> bool {
    if !is_error || !v["step_update"]["tool_info"]["output"].is_null() {
        return false;
    }
    let lower = output.to_ascii_lowercase();
    [
        HOOK_DENIED,
        "permission check failed",
        "invalid arguments",
        "unknown tool",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

/// Traduz recusas pré-execução em inglês do `agy` para português claro antes de ir ao cartão.
fn agy_error_pt(msg: &str) -> Option<&'static str> {
    let lower = msg.to_ascii_lowercase();
    if lower.starts_with("invalid arguments") {
        Some("o modelo passou parâmetros inválidos para a ferramenta")
    } else if lower.starts_with("unknown tool") {
        Some("o modelo chamou uma ferramenta que não existe")
    } else if lower.starts_with("permission check failed") {
        Some("a ferramenta não teve permissão do agy para rodar")
    } else if lower.starts_with(HOOK_DENIED) && !msg.contains(BLOCKED) {
        Some("a conferência do leme recusou a chamada")
    } else {
        None
    }
}

/// Traduz um erro final do `agy` para português quando for recusa pré-execução conhecida,
/// anexando `", e nada saiu"` apenas numa ação aprovada cuja escrita ainda não passou pelo portão.
fn format_agy_result_error(err: String, action: bool, allowed: u64) -> String {
    match agy_error_pt(&err) {
        Some(pt) if action && allowed == 0 => format!("{pt}, e nada saiu"),
        Some(pt) => pt.into(),
        None => err,
    }
}

/// Acompanha as chamadas de ferramenta de uma ação aprovada no `agy`: separa tropeços pré-execução
/// (parâmetro a mais, nome errado, outra ferramenta, segunda chamada bloqueada pelo portão) da
/// escrita real no conector, sem nunca mascarar erro real pós-portão nem escrita sem marca do portão.
#[derive(Default)]
struct AgyAction {
    writes: std::collections::HashSet<u64>,
    write_ok: Vec<String>,
    write_err: Option<String>,
    stumbles: Vec<String>,
}

impl AgyAction {
    fn observe(&mut self, v: &Value, ev: &crate::agy::AgyEvent) {
        track_write(v, ev, &mut self.writes);
        if let crate::agy::AgyEvent::ToolDone {
            raw_name,
            canonical_name,
            output,
            is_error,
            ..
        } = ev
        {
            if is_external_mcp(raw_name, canonical_name) {
                if !is_error {
                    if !output.is_empty() {
                        self.write_ok.push(output.clone());
                    }
                } else if is_pre_exec_error(v, output, *is_error) {
                    if !output.is_empty() {
                        self.stumbles.push(output.clone());
                    }
                } else if self.write_err.is_none() {
                    self.write_err = Some(if output.is_empty() {
                        "erro na ferramenta".into()
                    } else {
                        output.clone()
                    });
                }
            } else if *is_error && !output.is_empty() {
                self.stumbles.push(output.clone());
            }
        }
    }

    fn finish(mut self, out: &mut WorkerOut) {
        out.unmarked = self.writes.len() as u64 > out.allowed;
        if !self.write_ok.is_empty() {
            out.results = self.write_ok;
            out.refused = None;
            if !out.unmarked {
                out.error = None;
            }
        } else if let Some(err) = self.write_err {
            out.refused = Some(err.clone());
            out.results = vec![err];
        } else if out.allowed == 0
            && let Some(last) = self.stumbles.pop()
        {
            if last.contains(BLOCKED) {
                if out.error.as_deref()
                    == Some("uma ferramenta foi recusada pelas permissões do agy")
                {
                    out.error = None;
                }
                out.results = vec![last];
            } else if let Some(pt) = agy_error_pt(&last) {
                out.error
                    .get_or_insert_with(|| format!("{pt}, e nada saiu"));
            } else {
                out.results = vec![last];
            }
        }
    }
}

/// Guarda o passo de cada chamada a um conector que pode ter saído do `agy` (numa ação aprovada, a
/// escrita). Sai da conta só a que ele mesmo recusou antes de rodar: essa vem sem `output`.
fn track_write(v: &Value, ev: &crate::agy::AgyEvent, writes: &mut std::collections::HashSet<u64>) {
    use crate::agy::AgyEvent::{ToolActive, ToolDone};
    match ev {
        ToolActive {
            step_index,
            raw_name,
            canonical_name,
            ..
        } if is_external_mcp(raw_name, canonical_name) => {
            writes.insert(*step_index);
        }
        ToolDone {
            step_index,
            raw_name,
            canonical_name,
            output,
            is_error,
            ..
        } if is_external_mcp(raw_name, canonical_name) => {
            if is_pre_exec_error(v, output, *is_error) {
                writes.remove(step_index);
            } else {
                writes.insert(*step_index);
            }
        }
        _ => {}
    }
}

/// O texto de um resultado de ferramenta. Os blocos de imagem (`source.data` no stream-json, `data`
/// no formato do MCP) vão para `images` e ficam no texto como `[imagem]`: o base64 nunca vira texto.
pub fn result_text(content: &Value, images: &mut Vec<(String, String)>) -> String {
    let Some(blocks) = content.as_array() else {
        return match content {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
    };
    let mut parts = Vec::new();
    for b in blocks {
        if b["type"] == "image" {
            let data = b["source"]["data"].as_str().or(b["data"].as_str());
            let kind = b["source"]["media_type"]
                .as_str()
                .or(b["mimeType"].as_str())
                .unwrap_or_default();
            if let Some(d) = data {
                images.push((kind.into(), d.into()));
            }
            parts.push("[imagem]".to_string());
        } else if let Some(t) = b["text"].as_str() {
            parts.push(t.into());
        } else {
            parts.push(b.to_string());
        }
    }
    parts.join("\n")
}

/// A última frase de um trecho de narração, numa linha e sem o ponto: «Agora vou atrás do histórico
/// da branch».
pub fn last_sentence(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.trim_end_matches(['.', '!', '?', ':', ' ']);
    let start = flat
        .char_indices()
        .filter(|&(i, c)| matches!(c, '.' | '!' | '?') && flat[i + 1..].starts_with(' '))
        .map(|(i, _)| i + 2)
        .next_back()
        .unwrap_or(0);
    let s = flat[start..].replace("**", "").replace('`', "");
    crate::context::cut(s.trim(), 140)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O Claude Code roda a ferramenta quando o hook falha de qualquer jeito que não seja o código 2.
    #[test]
    fn every_failure_of_the_gate_is_a_refusal() {
        let short = Duration::from_millis(50);
        assert_eq!(in_time(short, || 1), Some(1));
        assert_eq!(in_time(short, || panic!("de propósito")), None::<i32>);
        assert_eq!(
            in_time(short, || std::thread::sleep(Duration::from_secs(5))),
            None
        );
        let gone = std::env::temp_dir().join("leme-que-nao-existe");
        let cmd = crate::platform::hook_command(&gone, "portao", Path::new("regra.json"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let run = |cmd: &str| {
                Command::new("cmd")
                    .raw_arg(format!("/S /C \"{}\"", or_refuse(cmd)))
                    .status()
                    .unwrap()
                    .code()
            };
            assert_eq!(run(&cmd), Some(2));
            assert_eq!(run("cmd /C exit 101"), Some(2));
            assert_eq!(run("cmd /C exit 0"), Some(0));
        }
        #[cfg(unix)]
        {
            let run = |cmd: &str| {
                let sh = Command::new("sh").args(["-c", &or_refuse(cmd)]).status();
                sh.unwrap().code()
            };
            assert_eq!(run(&cmd), Some(2), "sem o executável");
            assert_eq!(run("sh -c 'exit 1'"), Some(2));
            assert_eq!(run("sh -c 'exit 101'"), Some(2), "o pânico");
            assert_eq!(run("sh -c 'kill -9 $$'"), Some(2), "o sinal");
            assert_eq!(run("true"), Some(0));
        }
    }

    /// Com o portão calado, a sessão nem abre.
    #[test]
    fn no_session_opens_without_an_answer_from_the_gate() {
        let rule = Path::new("regra.json");
        // Um que não existe, e um que existe e não responde como o portão.
        for exe in ["leme-que-nao-existe", "git"] {
            let said = answers(Path::new(exe), rule).unwrap_err().to_string();
            assert!(said.contains("a sessão não abriu"), "{exe}: {said}");
        }
        // «Não respondeu a tempo» é uma recusa, mas não é a resposta do portão.
        let gate = crate::fake_cli::bin("portao");
        let says = |why: &str| answers(&gate, Path::new(&format!("{BLOCKED} {why}")));
        assert!(says("ferramenta desconhecida").is_ok());
        assert!(says(SILENT).is_err());
    }

    /// No Unix a `\` é nome de arquivo: `loja\x` é um arquivo FORA de `/home/u/loja`.
    #[cfg(unix)]
    #[test]
    fn a_backslash_is_not_a_separator_on_unix() {
        let dirs = [json!("/home/u/loja")];
        assert!(inside("/home/u/loja/x", &dirs));
        assert!(!inside("/home/u/loja\\x", &dirs));
    }

    /// Depois do portão, só o erro que a ferramenta marcou é recusa: a palavra «error» no título que
    /// o conector devolve é um sucesso, e um resultado vazio ou cortado é dúvida, nunca falha.
    #[test]
    fn after_the_gate_only_a_marked_tool_error_is_a_refusal() {
        let ok = WorkerOut {
            allowed: 1,
            results: vec![
                r#"{"title":"tratar error de timeout","url":"https://c.example.test/1"}"#.into(),
            ],
            ..WorkerOut::default()
        };
        assert!(written(&ok, None, "o escritor", "criar", "o card", "no destino").is_ok());
        let refused = WorkerOut {
            allowed: 1,
            results: vec!["error: sem permissão".into()],
            refused: Some("error: sem permissão".into()),
            ..WorkerOut::default()
        };
        // Um erro da ferramenta depois do portão pode ter saído mesmo assim (timeout, 502): dúvida,
        // com o texto dela depois da frase.
        let e = written(
            &refused,
            None,
            "o escritor",
            "criar",
            "o card",
            "no destino",
        )
        .unwrap_err();
        assert!(
            matches!(e.downcast_ref::<crate::actions::Halt>(), Some(crate::actions::Halt::Unsure(w))
                if w == "a ferramenta devolveu um erro, e o card pode ter sido criado mesmo assim: confira no destino antes de pedir de novo\nerror: sem permissão"),
            "{e}"
        );
        let e = written(
            &refused,
            None,
            "o enviador",
            "enviar",
            "a mensagem",
            "no destino",
        )
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            "a ferramenta devolveu um erro, e a mensagem pode ter sido enviada mesmo assim: confira no destino antes de pedir de novo\nerror: sem permissão"
        );
        // Antes do portão, a falha é simples, e dá para tentar de novo.
        let before = WorkerOut {
            allowed: 0,
            ..WorkerOut::default()
        };
        let e = written(&before, None, "o escritor", "criar", "o card", "no destino").unwrap_err();
        assert!(e.downcast_ref::<crate::actions::Halt>().is_none(), "{e}");
        // Com o portão calado, o operador lê o que houve e o que fazer, e não a negação do CLI.
        let silent = format!("PreToolUse:x hook error: [leme]: {BLOCKED} {SILENT}, e nada roda");
        for (result, says) in [
            ("Permission for this tool use was denied.", "tente de novo"),
            (silent.as_str(), "tente de novo"),
            (
                "hook error: [leme]: portão do leme: outro texto",
                "e nada saiu: outro texto",
            ),
        ] {
            let out = WorkerOut {
                results: vec![result.into()],
                ..WorkerOut::default()
            };
            let e = written(&out, None, "o enviador", "enviar", "a mensagem", "").unwrap_err();
            assert!(e.downcast_ref::<crate::actions::Halt>().is_none(), "{e}");
            let e = e.to_string();
            assert!(e.contains(says), "{e}");
            for word in ["hook", "portão", "Permission"] {
                assert!(!e.contains(word), "{e}");
            }
        }
        let empty = WorkerOut {
            allowed: 1,
            ..WorkerOut::default()
        };
        let e = written(&empty, None, "o escritor", "criar", "o card", "no destino").unwrap_err();
        assert!(
            matches!(
                e.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.starts_with("parou no meio e não sei se o card saiu (")
            ),
            "{e}"
        );
        let e = written(
            &empty,
            None,
            "o enviador",
            "enviar",
            "a mensagem",
            "no destino",
        )
        .unwrap_err();
        assert!(
            e.to_string()
                .starts_with("parou no meio e não sei se a mensagem saiu ("),
            "{e}"
        );
    }

    /// O portão já marcou a escrita, mas o laço do trabalhador ainda não viu: é tarde para cancelar.
    #[test]
    fn a_cancel_after_the_gate_mark_is_too_late() {
        let dir = std::env::temp_dir().join(format!("leme-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mark = dir.join("r.usado");
        let w = Watch::new(|| {});
        w.arm(mark.clone());
        std::fs::write(&mark, "0").unwrap();
        assert!(w.cancel(), "o portão ainda não liberou");
        let w = Watch::new(|| {});
        w.arm(mark.clone());
        std::fs::write(&mark, "1").unwrap();
        assert!(!w.cancel(), "o portão liberou");
        assert!(!w.cancelled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O resultado com imagem: o texto fica, a imagem vai para a lista (nos dois formatos), e o
    /// base64 nunca entra no texto.
    #[test]
    fn a_result_image_leaves_the_text() {
        let mut images = Vec::new();
        let content = json!([
            {"type": "text", "text": "File ID: F1"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAA"}},
            {"type": "image", "data": "BBB", "mimeType": "image/jpeg"},
        ]);
        assert_eq!(
            result_text(&content, &mut images),
            "File ID: F1\n[imagem]\n[imagem]"
        );
        assert_eq!(
            images,
            [
                ("image/png".into(), "AAA".into()),
                ("image/jpeg".into(), "BBB".into())
            ]
        );
        assert_eq!(result_text(&json!("ok"), &mut images), "ok");
        assert_eq!(images.len(), 2);
    }

    #[test]
    fn the_gate_lets_through_only_the_approved_call_once() {
        let send = "mcp__s__slack_send_message";
        let rule = json!({"ferramentas": [send], "entrada": {"channel_id": "C1", "message": "oi"}});
        let ok = json!({"channel_id": "C1", "message": "oi", "reply_broadcast": false});
        assert_eq!(gate(&rule, 0, send, &ok), Ok(()));
        assert!(gate(&rule, 1, send, &ok).unwrap_err().contains("já rodou"));
        let changed = json!({"channel_id": "C1", "message": "oi!"});
        assert!(
            gate(&rule, 0, send, &changed)
                .unwrap_err()
                .contains("«message»")
        );
        let broadcast = json!({"channel_id": "C1", "message": "oi", "reply_broadcast": true});
        assert!(
            gate(&rule, 0, send, &broadcast)
                .unwrap_err()
                .contains("«reply_broadcast»")
        );
        assert!(
            gate(&rule, 0, "mcp__g__send_email", &ok)
                .unwrap_err()
                .starts_with(BLOCKED)
        );
        // O de pesquisa: só leitura, e só dentro das pastas.
        let research =
            json!({"ferramentas": ["Read", "Grep", "Glob"], "pastas": ["/src/loja", "/src/leme"]});
        let ok = |tool: &str, input: Value| gate(&research, 7, tool, &input);
        assert_eq!(
            ok("Read", json!({"file_path": "/src/loja/app/frete.rb"})),
            Ok(())
        );
        assert_eq!(
            ok(
                "Grep",
                json!({"pattern": "/api/frete", "path": "/src/leme"})
            ),
            Ok(())
        );
        assert_eq!(ok("Glob", json!({"pattern": "**/*.md"})), Ok(()));
        for (tool, input) in [
            ("Read", json!({"file_path": "/etc/hostname"})),
            ("Read", json!({"file_path": "/src/loja/../../etc/hostname"})),
            ("Read", json!({"file_path": "src/loja/app.rb"})),
            ("Read", json!({"file_path": "/src/loja-admin/x.rb"})),
            ("Grep", json!({"pattern": "senha", "path": "/home"})),
            ("Glob", json!({"pattern": "/home/**/.ssh/*"})),
        ] {
            let err = ok(tool, input.clone()).unwrap_err();
            assert!(err.contains("fora das pastas"), "{tool} {input}: {err}");
        }
        assert!(
            ok("Bash", json!({"command": "ls"}))
                .unwrap_err()
                .contains("não é deste")
        );
        assert!(
            ok("WebFetch", json!({"url": "https://x"}))
                .unwrap_err()
                .contains("não é deste")
        );
        let read = json!({"ferramentas": ["mcp__s__slack_read_channel"]});
        assert_eq!(
            gate(&read, 9, "mcp__s__slack_read_channel", &json!({})),
            Ok(())
        );
    }

    #[test]
    fn agy_gate_lets_only_the_leme_tools_through() {
        let dir = std::env::temp_dir().join(format!("leme-agy-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir_s = dir.to_string_lossy().to_string();
        let brain_rule = json!({
            "backend": "agy",
            "ferramentas": ["Read", "Grep", "Glob", "Bash", "mcp__leme__*"],
            "pastas": [dir_s],
            "repos": ["acme/loja"],
        });
        let gate = |rule: &Value, tool: &str, args: Value| gate_agy(rule, 0, "c1", tool, &args);
        let leme =
            |tool: &str| json!({"ServerName": "leme_leme", "ToolName": tool, "Arguments": {}});

        // As ferramentas do leme passam: quem confere o que elas fazem é o `leme mcp`.
        for tool in ["ler_arquivo", "historico", "recall"] {
            let name = format!("mcp_leme_leme_{tool}");
            assert_eq!(gate(&brain_rule, &name, json!({})), Ok(()), "{tool}");
            assert_eq!(gate(&brain_rule, "call_mcp_tool", leme(tool)), Ok(()));
        }
        // Nenhuma ferramenta nativa, nem a de leitura.
        let inside = json!({"Path": format!("{dir_s}/a.rs"), "SearchPath": dir_s, "Query": "x",
            "DirectoryPath": dir_s, "CommandLine": format!("git -C '{dir_s}' log")});
        for tool in [
            "run_command",
            "read_file",
            "view_file",
            "grep_search",
            "find_by_name",
            "list_dir",
            "write_file",
            "write_to_file",
            "search_web",
            "invoke_subagent",
            "read_url_content",
        ] {
            gate(&brain_rule, tool, inside.clone()).expect_err(tool);
        }
        let other = json!({"ServerName": "slack", "ToolName": "send", "Arguments": {}});
        gate(&brain_rule, "call_mcp_tool", other).unwrap_err();

        // A pesquisa só busca na web quando a regra pede.
        let web = json!({"backend": "agy", "ferramentas": ["WebSearch"]});
        assert_eq!(gate(&web, "search_web", json!({"query": "x"})), Ok(()));

        // Trabalhador de escrita num conector: a entrada exata, uma vez.
        let writer_rule = json!({
            "backend": "agy",
            "ferramentas": ["mcp__cartoes__criar_card"],
            "entrada": {"board": "acme-loja", "body": "texto aprovado"}
        });
        let card = |board: &str| {
            json!({"ServerName": "cartoes", "ToolName": "criar_card",
                "Arguments": {"board": board, "body": "texto aprovado"}})
        };
        assert_eq!(
            gate(&writer_rule, "call_mcp_tool", card("acme-loja")),
            Ok(())
        );
        assert!(
            gate_agy(&writer_rule, 1, "c1", "call_mcp_tool", &card("acme-loja"))
                .unwrap_err()
                .contains("já rodou")
        );
        assert!(
            gate(&writer_rule, "call_mcp_tool", card("outro"))
                .unwrap_err()
                .contains("«board»")
        );
        // De leitura nativa, só o que o próprio `agy` guardou.
        for own in [
            "/home/u/.gemini/antigravity-cli/mcp/cartoes/criar_card.json",
            r"C:\Users\u\.gemini\antigravity-cli\brain\c1\.system_generated\steps\2\media_0.png",
        ] {
            assert_eq!(gate(&brain_rule, "read_file", json!({"Path": own})), Ok(()));
        }
        // Nem o de outra conversa, nem uma volta por «..».
        for other in [
            "/home/u/.gemini/antigravity-cli/brain/c2/.system_generated/logs/transcript.jsonl",
            "/home/u/.gemini/antigravity-cli/mcp/../../../.ssh/config",
        ] {
            gate(&brain_rule, "read_file", json!({"Path": other})).unwrap_err();
        }
        gate(&writer_rule, "read_file", inside.clone()).unwrap_err();

        // A análise não escreve; o trabalho grava na pasta, mas nunca no que outro programa executa.
        let sess_rule = json!({"backend": "agy", "modo": "trabalho", "pastas": [dir_s],
            "escreve": [], "raiz": dir_s, "repos": []});
        let write = json!({"TargetFile": format!("{dir_s}/out.txt")});
        gate(&sess_rule, "write_to_file", write.clone()).unwrap_err();
        let mut job = sess_rule.clone();
        job["escreve"] = json!([dir_s]);
        assert_eq!(gate(&job, "write_to_file", write), Ok(()));
        for bad in [
            ".git/config",
            "sub/.GIT./hooks/pre-commit",
            ".agents/plugins/x/hooks.json",
            ".claude/settings.json",
            "git.bat",
            ".env",
            "../fora.txt",
        ] {
            let args = json!({"TargetFile": format!("{dir_s}/{bad}")});
            assert!(gate(&job, "write_to_file", args).is_err(), "{bad}");
        }
        // Um link para fora da pasta não leva a escrita com ele.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), dir.join("atalho")).unwrap();
            let args = json!({"TargetFile": format!("{dir_s}/atalho/x.txt")});
            gate(&job, "write_to_file", args).unwrap_err();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agy_worker_runs_isolated_and_collects_plan_and_sources() {
        crate::brain::tests::use_fake_agy();
        let mut cfg = crate::fronts::tests::config("agy-worker");
        cfg.backend = crate::config::Backend::Agy;
        let kind = Kind {
            model: "hydrogen",
            effort: "high",
            cap_usd: 1.0,
            deadline: Duration::from_secs(30),
            task: None,
            connector: "",
        };
        let rule = json!({
            "ferramentas": ["Read", "Grep", "Glob", "Bash"],
            "pastas": ["/src/loja"],
            "repos": ["acme/loja"]
        });
        let out = run(&cfg, &kind, "PESQUISA: dedup", &rule).unwrap();
        assert!(out.error.is_none(), "{out:?}");
        assert!(out.text.contains("importação grava antes"), "{}", out.text);
        assert_eq!(out.tools, ["Read", "Bash"]);
        assert!(out.third_party, "gh pr view marca texto de terceiros");
        assert_eq!(out.plan.len(), 2, "{:?}", out.plan);
        assert_eq!(out.sources.len(), 2, "{:?}", out.sources);
        assert_eq!(out.sources[0].kind, "arquivo");
        assert_eq!(out.sources[1].label, "acme/loja#12");
        // Um hook que falha é ignorado pelo agy: o arquivo da sessão não pode autorizar nada.
        let settings = std::fs::read_dir(cfg.data_dir.join("run"))
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().ends_with(".settings.json"))
            .expect("o --settings do trabalhador");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(settings.path()).unwrap()).unwrap();
        crate::brain::tests::only_leme(&v);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// No `agy`, tropeços pré-execução do modelo (parâmetro a mais, nome errado, outra ferramenta
    /// bloqueada pelo hook, segunda chamada bloqueada pelo portão) não transformam uma escrita
    /// bem-sucedida em «incerta»; erro real do conector pós-portão e escrita sem marca continuam
    /// «incerta»; e recusa pré-execução em inglês vira mensagem em português.
    #[test]
    fn agy_action_stumbles_before_or_after_write_keep_success_and_invariants() {
        let mcp_active = |step: u64, tool: &str| {
            json!({
                "event": "step_update",
                "step_update": {
                    "step_index": step,
                    "state": "ACTIVE",
                    "step_type": "tool",
                    "tool_name": "call_mcp_tool",
                    "tool_info": {
                        "name": "call_mcp_tool",
                        "parameters": {"ServerName": "slack", "ToolName": tool, "Arguments": {}}
                    }
                }
            })
        };
        let mcp_err = |step: u64, tool: &str, msg: &str, with_output: bool| {
            let mut info = json!({
                "name": "call_mcp_tool",
                "parameters": {"ServerName": "slack", "ToolName": tool, "Arguments": {}},
                "error": {"type": "TOOL_ERROR", "message": msg}
            });
            if with_output {
                info["output"] = json!(msg);
            }
            json!({
                "event": "step_update",
                "step_update": {
                    "step_index": step,
                    "state": "ERROR",
                    "step_type": "tool",
                    "tool_name": "call_mcp_tool",
                    "tool_info": info
                }
            })
        };
        let mcp_ok = |step: u64, tool: &str, output: &str| {
            json!({
                "event": "step_update",
                "step_update": {
                    "step_index": step,
                    "state": "DONE",
                    "step_type": "tool",
                    "tool_name": "call_mcp_tool",
                    "tool_info": {
                        "name": "call_mcp_tool",
                        "parameters": {"ServerName": "slack", "ToolName": tool, "Arguments": {}},
                        "output": output
                    }
                }
            })
        };
        let other_err = |step: u64, raw: &str, msg: &str| {
            json!({
                "event": "step_update",
                "step_update": {
                    "step_index": step,
                    "state": "ERROR",
                    "step_type": "tool",
                    "tool_name": raw,
                    "tool_info": {
                        "name": raw,
                        "parameters": {},
                        "error": {"type": "TOOL_ERROR", "message": msg}
                    }
                }
            })
        };
        let run_seq = |events: Vec<Value>, allowed: u64| {
            let mut act = AgyAction::default();
            for v in events {
                let ev = crate::agy::parse_event(&v).unwrap();
                act.observe(&v, &ev);
            }
            let mut out = WorkerOut {
                allowed,
                ..WorkerOut::default()
            };
            act.finish(&mut out);
            out
        };
        let ok_body = r#"{"link":"https://exemplo.invalid/m/1"}"#;

        // 1. Parâmetro a mais negado pelo hook, depois escrita aprovada com sucesso.
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_err(
                    1,
                    "slack_send_message",
                    "tool call denied by pre-tool hook: portão do leme: «reply_broadcast» não foi aprovado",
                    false,
                ),
                mcp_active(2, "slack_send_message"),
                mcp_ok(2, "slack_send_message", ok_body),
            ],
            1,
        );
        assert!(!out.unmarked && out.refused.is_none(), "{out:?}");
        assert_eq!(
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap(),
            ok_body
        );

        // 2. Nome de ferramenta errado e erro de argumentos em inglês, depois acerto.
        let out = run_seq(
            vec![
                other_err(1, "slack_post", "unknown tool: slack_post"),
                mcp_active(2, "slack_send_message"),
                mcp_err(
                    2,
                    "slack_send_message",
                    "invalid arguments: additional properties not allowed",
                    false,
                ),
                mcp_active(3, "slack_send_message"),
                mcp_ok(3, "slack_send_message", ok_body),
            ],
            1,
        );
        assert!(!out.unmarked && out.refused.is_none(), "{out:?}");
        assert_eq!(
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap(),
            ok_body
        );

        // 3. Outra ferramenta negada pelo hook antes de acertar a escrita.
        let out = run_seq(
            vec![
                other_err(
                    1,
                    "read_file",
                    "tool call denied by pre-tool hook: portão do leme: «read_file» não roda aqui",
                ),
                mcp_active(2, "slack_send_message"),
                mcp_ok(2, "slack_send_message", ok_body),
            ],
            1,
        );
        assert!(!out.unmarked && out.refused.is_none(), "{out:?}");
        assert_eq!(
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap(),
            ok_body
        );

        // 4. Escrita chamada 2 vezes: a 1ª passou e voltou certa, a 2ª o portão bloqueou.
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_ok(1, "slack_send_message", ok_body),
                mcp_active(2, "slack_send_message"),
                mcp_err(
                    2,
                    "slack_send_message",
                    "tool call denied by pre-tool hook: portão do leme: esta ação já rodou uma vez",
                    false,
                ),
            ],
            1,
        );
        assert!(!out.unmarked && out.refused.is_none(), "{out:?}");
        assert_eq!(
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap(),
            ok_body
        );

        // 5. Erro real do conector pós-portão (timeout/502) continua «incerta».
        let out = run_seq(
            vec![
                other_err(1, "slack_post", "unknown tool: slack_post"),
                mcp_active(2, "slack_send_message"),
                mcp_err(
                    2,
                    "slack_send_message",
                    "MCP error -32001: Request timed out",
                    false,
                ),
            ],
            1,
        );
        assert!(!out.unmarked, "{out:?}");
        let err =
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.contains("Request timed out")
            ),
            "{err}"
        );

        // 6. Escrita executada sem marca do portão (hook falhou na escrita) continua «incerta».
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_ok(1, "slack_send_message", ok_body),
            ],
            0,
        );
        assert!(out.unmarked, "{out:?}");
        let err =
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.contains("pode ter sido enviada")
            ),
            "{err}"
        );

        // 7. Tropeço em inglês sem nunca passar pelo portão vira falha em português (não «incerta»).
        for (raw_msg, expected_pt) in [
            (
                "invalid arguments: unknown field foo",
                "parâmetros inválidos",
            ),
            ("unknown tool: slack_post", "não existe"),
            ("permission check failed: denied", "permissão do agy"),
        ] {
            let out = run_seq(
                vec![
                    mcp_active(1, "slack_send_message"),
                    mcp_err(1, "slack_send_message", raw_msg, false),
                ],
                0,
            );
            assert!(!out.unmarked, "{raw_msg}: {out:?}");
            let err =
                written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap_err();
            assert!(
                err.downcast_ref::<crate::actions::Halt>().is_none(),
                "{raw_msg}: {err}"
            );
            let s = err.to_string();
            assert!(s.contains(expected_pt), "{raw_msg}: {s}");
            assert!(
                !s.contains("invalid arguments") && !s.contains("unknown tool"),
                "{s}"
            );
        }

        // 8. Erro do conector ("Permission denied: missing_scope") com `output: null` e `allowed == 0`
        // (hook falhou na escrita) NÃO remove o passo de `writes` -> `out.unmarked == true` -> `Halt::Unsure`.
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_err(
                    1,
                    "slack_send_message",
                    "Permission denied: missing_scope",
                    false,
                ),
            ],
            0,
        );
        assert!(out.unmarked, "{out:?}");
        let err =
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.contains("pode ter sido enviada")
            ),
            "{err}"
        );

        // 9. O mesmo erro do conector com `allowed == 1` fica em `out.refused` e aparece na `Halt::Unsure`
        // sem ser engolido como tropeço pré-execução.
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_err(
                    1,
                    "slack_send_message",
                    "Permission denied: missing_scope",
                    false,
                ),
            ],
            1,
        );
        assert!(!out.unmarked, "{out:?}");
        assert_eq!(
            out.refused.as_deref(),
            Some("Permission denied: missing_scope")
        );
        let err =
            written(&out, None, "o enviador", "enviar", "a mensagem", "em #loja").unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.contains("Permission denied: missing_scope")
            ),
            "{err}"
        );

        // 10. Erro do conector que apenas CONTÉM a frase de hook (não começa com ela) nunca remove `writes`.
        let out = run_seq(
            vec![
                mcp_active(1, "slack_send_message"),
                mcp_err(
                    1,
                    "slack_send_message",
                    "MCP error: tool call denied by pre-tool hook",
                    false,
                ),
            ],
            0,
        );
        assert!(out.unmarked, "{out:?}");

        // 11. `format_agy_result_error` só anexa `", e nada saiu"` em ação aprovada antes do portão.
        assert_eq!(
            format_agy_result_error("unknown tool: x".into(), false, 0),
            "o modelo chamou uma ferramenta que não existe"
        );
        assert_eq!(
            format_agy_result_error("unknown tool: x".into(), true, 1),
            "o modelo chamou uma ferramenta que não existe"
        );
        assert_eq!(
            format_agy_result_error("unknown tool: x".into(), true, 0),
            "o modelo chamou uma ferramenta que não existe, e nada saiu"
        );
        assert_eq!(
            format_agy_result_error("Permission denied: missing_scope".into(), true, 0),
            "Permission denied: missing_scope"
        );
    }

    /// `prove_hook` encerra o processo filho mesmo se a escrita no stdin falhar, e tanto o custo da
    /// prova quanto o custo dos passos do trabalhador no `agy` entram em `out.cost`.
    #[test]
    fn prove_hook_kills_process_on_write_error_and_counts_cost() {
        crate::brain::tests::use_fake_agy();
        let tmp = std::env::temp_dir().join(format!("leme-prove-hook-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let piped = |mut c: Command| {
            c.current_dir(&tmp)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
            c
        };
        // 1. Custo da prova contabilizado quando a prova passa.
        let (res, cost) = prove_hook(
            piped(crate::agy::cli()),
            "PROVA_OK",
            Duration::from_secs(10),
            &|| false,
        )
        .unwrap();
        assert_eq!(res, Ok(()));
        assert!(cost > 0.05, "custo da prova não contabilizado: {cost}");

        // 2. Processo encerrado mesmo com stdin fechado/quebrado (sem travar nem vazar processo).
        let big_nonce = "x".repeat(256 * 1024);
        let mut exit_cmd = piped(crate::agy::cli());
        exit_cmd.arg("--sai-ja");
        let _ = prove_hook(exit_cmd, &big_nonce, Duration::from_secs(5), &|| false);

        #[cfg(unix)]
        {
            let pid_file =
                std::env::temp_dir().join(format!("leme-prove-kill-{}.pid", std::process::id()));
            let _ = std::fs::remove_file(&pid_file);
            let mut sh_cmd = piped(Command::new("sh"));
            sh_cmd
                .args(["-c", "echo $$ > \"$1\"; exec 0<&-; exec sleep 30", "_"])
                .arg(&pid_file);
            let t0 = Instant::now();
            let err = prove_hook(sh_cmd, &big_nonce, Duration::from_secs(5), &|| false);
            assert!(err.is_err(), "esperava erro de escrita no stdin: {err:?}");
            assert!(t0.elapsed() < Duration::from_secs(4), "prove_hook travou");
            let pid = std::fs::read_to_string(&pid_file).unwrap();
            let pid = pid.trim();
            let alive = Command::new("kill")
                .args(["-0", pid])
                .status()
                .is_ok_and(|s| s.success());
            let _ = std::fs::remove_file(&pid_file);
            assert!(!alive, "processo {pid} ficou vivo após erro no stdin");
        }

        // 3. Custo da prova entra em `out.cost` no `run_watched_agy` (mesmo se a prova falhar), e
        // o custo dos passos do trabalhador entra em `out.cost`.
        let mut cfg = crate::fronts::tests::config("agy-cost");
        cfg.backend = crate::config::Backend::Agy;
        let kind = Kind {
            model: "hydrogen",
            effort: "high",
            cap_usd: 1.0,
            deadline: Duration::from_secs(15),
            task: None,
            connector: "",
        };
        let worker_rule = json!({"ferramentas": ["Read"], "pastas": ["/src/loja"], "repos": []});
        let worker_out = run(&cfg, &kind, "CARO", &worker_rule).unwrap();
        assert!(
            worker_out.cost > 5.0,
            "custo do trabalhador agy não entrou: {}",
            worker_out.cost
        );
        // Com `entrada`, roda `prove_hook`; sem hook válido no binário de teste, a prova falha mas o
        // custo dela ainda precisa somar em `out.cost`.
        let action_rule = json!({
            "ferramentas": ["mcp__claude_ai_Slack__slack_send_message"],
            "entrada": {"channel_id": "C1", "message": "oi"}
        });
        let action_out = run(&cfg, &kind, "Você é o enviador do leme", &action_rule).unwrap();
        assert!(
            action_out.cost > 0.05,
            "custo da prova não entrou em out.cost: {action_out:?}"
        );
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
