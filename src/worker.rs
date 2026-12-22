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
        self.mark.lock().unwrap().as_ref().is_some_and(|m| {
            std::fs::read_to_string(m)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .is_some_and(|n| n > 0)
        })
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
    /// Passou do teto de custo e parou.
    pub capped: bool,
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
/// liberar a escrita é `Halt::Cancelled`; parado ou sem resultado depois de o portão liberar é
/// `Halt::Unsure`, porque não se sabe se a escrita saiu e refazê-la em silêncio duplicaria; o resto é
/// falha de antes da escrita, que se pode tentar de novo.
pub fn written(
    out: &WorkerOut,
    watch: Option<&Watch>,
    who: &str,
    act: &str,
    thing: &str,
) -> Res<String> {
    let result = out.results.join("\n");
    let gate_passed = out.allowed > 0;
    if !gate_passed && watch.is_some_and(Watch::cancelled) {
        return Err(crate::actions::Halt::Cancelled.into());
    }
    if !gate_passed || result.contains(BLOCKED) {
        let why = match (&out.error, result.is_empty()) {
            (Some(e), _) => e.clone(),
            (None, true) if out.capped => format!("{who} passou do teto antes de {act}"),
            (None, true) if out.stopped => format!("o operador parou {who} antes de {act}"),
            (None, true) => format!("{who} não chamou a ferramenta de {act}"),
            (None, false) => result.clone(),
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
        let done = if thing == "a mensagem" {
            "enviada"
        } else {
            "criado"
        };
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

/// Portão para o contrato `PreToolUse` do `agy` (`toolCall.name` / `toolCall.args`):
/// - No modo `trabalho` (trabalho em segundo plano e análise na pasta), a lista de `gate_agy_work`.
/// - No modo padrão (cérebro e trabalhadores estreitos), aplica allowlist rígida: bloqueia
///   segredos, normaliza apenas ferramentas conhecidas (`read_file`/`view_file`, `grep_search`,
///   `find_by_name`, `list_dir`, `run_command`, `search_web`, `read_url_content`, `call_mcp_tool`)
///   e delega para `gate()`, recusando todo o resto (escrita, browser, subagente, MCP não listado).
pub fn gate_agy(rule: &Value, used: u64, raw_tool: &str, raw_args: &Value) -> Result<(), String> {
    gate_agy_call(rule, used, raw_tool, raw_args)?;
    if raw_tool == "run_command" {
        let cmd = raw_args["CommandLine"]
            .as_str()
            .or_else(|| raw_args["command"].as_str())
            .unwrap_or_default();
        crate::history::agy_covers(cmd, rule)?;
    }
    Ok(())
}

fn gate_agy_call(rule: &Value, used: u64, raw_tool: &str, raw_args: &Value) -> Result<(), String> {
    if raw_tool.trim().is_empty() {
        return Err(format!("{BLOCKED} chamada sem nome de ferramenta"));
    }
    let path_arg = |keys: &[&str]| -> Option<&str> {
        keys.iter()
            .find_map(|k| raw_args[*k].as_str())
            .filter(|s| !s.is_empty())
    };
    one_target(rule, raw_tool, raw_args)?;
    // O comando roda na pasta de `Cwd`: fora das pastas (e da que o agy sobe, `cwd`), não roda.
    if raw_tool == "run_command"
        && let Some(cwd) = path_arg(&["Cwd", "cwd"])
    {
        let mut dirs = rule["pastas"].as_array().cloned().unwrap_or_default();
        dirs.push(rule["cwd"].clone());
        if !inside(cwd, &dirs) {
            return Err(format!(
                "{BLOCKED} {cwd} fica fora das pastas: não rode de lá"
            ));
        }
    }

    if rule["modo"] == "trabalho" {
        return gate_agy_work(rule, raw_tool, raw_args);
    }

    // Bloqueio explícito de segredos em leitura e busca antes mesmo de checar `pastas`.
    match raw_tool {
        "read_file" | "view_file" => {
            let p = path_arg(&["Path", "AbsolutePath", "file_path"])
                .ok_or_else(|| format!("{BLOCKED} {raw_tool} exige caminho absoluto"))?;
            if crate::agy::is_secret_path(p) {
                return Err(format!("{BLOCKED} {p} é arquivo de segredo"));
            }
        }
        "grep_search" => {
            path_arg(&["SearchPath", "path"])
                .ok_or_else(|| format!("{BLOCKED} grep_search exige SearchPath"))?;
            crate::agy::grep_reads_secret(raw_args).map_err(|e| format!("{BLOCKED} {e}"))?;
        }
        "find_by_name"
            if rule["pastas"].is_array() && path_arg(&["SearchDirectory", "path"]).is_none() =>
        {
            return Err(format!("{BLOCKED} find_by_name exige SearchDirectory"));
        }
        "list_dir"
            if rule["pastas"].is_array() && path_arg(&["DirectoryPath", "path"]).is_none() =>
        {
            return Err(format!("{BLOCKED} list_dir exige DirectoryPath"));
        }
        _ => {}
    }

    let (canonical, input) = crate::agy::normalize_tool(raw_tool, raw_args);
    gate(rule, used, &canonical, &input)
}

/// O que vale nos dois modos, antes da lista de cada um. Um campo pode chegar com mais de um nome e o
/// portão confere um, então dois valores diferentes não passam. E uma ligação simbólica não leva a
/// leitura nem a busca a um segredo ou para fora das `pastas`.
fn one_target(rule: &Value, raw_tool: &str, raw_args: &Value) -> Result<(), String> {
    let keys: &[&str] = match raw_tool {
        "read_file" | "view_file" => &["Path", "AbsolutePath", "file_path"],
        "grep_search" => &["SearchPath", "path"],
        "find_by_name" => &["SearchDirectory", "path"],
        "list_dir" => &["DirectoryPath", "path"],
        "run_command" => &["CommandLine", "command"],
        _ => return Ok(()),
    };
    let mut given = keys
        .iter()
        .filter_map(|k| raw_args[*k].as_str())
        .filter(|s| !s.is_empty());
    let Some(first) = given.next() else {
        return Ok(());
    };
    if given.any(|v| v != first) {
        return Err(format!(
            "{BLOCKED} {raw_tool} veio com dois valores para o mesmo campo"
        ));
    }
    if raw_tool == "run_command" {
        return Ok(());
    }
    let real = resolve(Path::new(first));
    if crate::agy::is_secret_path(&real.to_string_lossy()) {
        return Err(format!("{BLOCKED} {first} é arquivo de segredo"));
    }
    if let Some(dirs) = rule["pastas"].as_array()
        && inside(first, dirs)
        && !dirs
            .iter()
            .filter_map(Value::as_str)
            .any(|d| real.starts_with(resolve(Path::new(d))))
    {
        return Err(format!("{BLOCKED} {first} leva para fora das pastas"));
    }
    Ok(())
}

/// O portão do trabalho e da análise no `agy` (`"modo": "trabalho"`). É uma lista fechada, sem rede
/// própria e sem executar código: lê as `pastas`, escreve só em `escreve` (o trabalho; a análise não
/// tem), e o terminal é o mesmo `git` e `gh` de leitura do cérebro (`history::check`), com o `-C` na
/// `raiz`. Teste, commit e push ficam com o operador: rodar o código que o próprio agente escreve é
/// sair do portão, e o `agy` headless não tem a quem perguntar.
fn gate_agy_work(rule: &Value, raw_tool: &str, raw_args: &Value) -> Result<(), String> {
    let deny = |why: String| Err(format!("{BLOCKED} {why}"));
    let list = |k: &str| rule[k].as_array().map(Vec::as_slice).unwrap_or_default();
    let within = |keys: &[&str]| {
        let p = keys
            .iter()
            .find_map(|k| raw_args[*k].as_str())
            .unwrap_or("");
        if inside(p, list("pastas")) {
            Ok(p)
        } else {
            Err(format!(
                "{BLOCKED} «{p}» fica fora das pastas deste trabalho"
            ))
        }
    };
    match raw_tool {
        "read_file" | "view_file" => {
            let p = within(&["Path", "AbsolutePath", "file_path"])?;
            if crate::agy::is_secret_path(p) {
                return deny(format!("{p} é arquivo de segredo"));
            }
            Ok(())
        }
        "grep_search" => {
            within(&["SearchPath", "path"])?;
            crate::agy::grep_reads_secret(raw_args).or_else(deny)
        }
        "find_by_name" => within(&["SearchDirectory", "path"]).map(drop),
        "list_dir" => within(&["DirectoryPath", "path"]).map(drop),
        // Andamento do próprio agente: nada sai nem muda.
        "search_web" | "command_status" | "wait" | "wait_5_seconds" | "finish" => Ok(()),
        "manage_task"
            if matches!(
                raw_args["Action"].as_str(),
                Some("status" | "kill" | "list")
            ) =>
        {
            Ok(())
        }
        "run_command" => {
            let cmd = raw_args["CommandLine"]
                .as_str()
                .or_else(|| raw_args["command"].as_str())
                .unwrap_or_default();
            let root = rule["raiz"].as_str().unwrap_or_default();
            let history = json!({"pastas": [root], "repos": rule["repos"]});
            crate::history::check(cmd, &history).map_err(|e| {
                format!(
                    "{e}. Aqui o terminal só lê o histórico: teste, commit e push ficam com o \
                     operador"
                )
            })?;
            // O `-C` é a raiz, nunca uma subpasta: um repositório forjado lá dentro traria um
            // config que executa comando.
            let words = crate::history::words(cmd)?;
            if words[0] == "git" && !inside(root, &[json!(words[2])]) {
                return deny(format!(
                    "o git roda na raiz do repositório: git -C '{root}'"
                ));
            }
            Ok(())
        }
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
            "{t} não roda aqui: o que sai para outras pessoas só sai pelo cartão e o Enter do \
             operador"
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
/// Cada decisão vai para `<regra>.log`.
pub fn gate_main(rule_path: &Path) -> i32 {
    let mut stdin = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin);
    let parsed: Result<Value, _> = serde_json::from_str(&stdin);
    let rule: Value = std::fs::read_to_string(rule_path)
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let is_agy = rule["backend"] == "agy"
        || parsed
            .as_ref()
            .is_ok_and(|c| c.get("toolCall").is_some() || c.get("hookEventName").is_some());
    let used_path = rule_path.with_extension("usado");
    let used: u64 = std::fs::read_to_string(&used_path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);

    if is_agy {
        let (tool, decision, cmd_for_taint) = match parsed {
            Ok(call) => {
                let tc = &call["toolCall"];
                let raw_tool = tc["name"].as_str().unwrap_or_default().to_string();
                let raw_args = &tc["args"];
                let decision = gate_agy(&rule, used, &raw_tool, raw_args);
                let cmd = (raw_tool == "run_command").then(|| {
                    raw_args["CommandLine"]
                        .as_str()
                        .or_else(|| raw_args["command"].as_str())
                        .unwrap_or_default()
                        .to_string()
                });
                (raw_tool, decision, cmd)
            }
            Err(_) => (
                String::new(),
                Err(format!("{BLOCKED} entrada JSON inválida no hook")),
                None,
            ),
        };
        if decision.is_ok() {
            let _ = std::fs::write(&used_path, (used + 1).to_string());
            if let Some(cmd) = cmd_for_taint
                && crate::history::third_party(&cmd)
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
            Ok(()) => println!("{}", json!({"decision": "allow"})),
            Err(e) => println!("{}", json!({"decision": "deny", "reason": e})),
        }
        return 0;
    }

    let call = parsed.unwrap_or_default();
    let tool = call["tool_name"].as_str().unwrap_or_default();
    let decision = gate(&rule, used, tool, &call["tool_input"]);
    if decision.is_ok() {
        let _ = std::fs::write(&used_path, (used + 1).to_string());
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
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

/// Pede a cada trabalhador vivo que pare (`/parar`, Ctrl+C): ele manda o interrupt documentado e
/// devolve o que tinha. Devolve quantos estavam vivos.
pub fn stop_all(run: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(run) else {
        return 0;
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vivo"))
        .filter(|p| std::fs::write(p.with_extension("parar"), "").is_ok())
        .count()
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
    let hook = crate::platform::hook_command(&std::env::current_exe()?, &rule_path);
    let list = |k: &str| -> Vec<&str> {
        rule[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let tools = list("ferramentas");
    // A ferramenta de comandos só com os começos de leitura do histórico, ainda que o portão falhe.
    let allowed: Vec<&str> = tools
        .iter()
        .flat_map(|t| match *t {
            "Bash" => crate::history::ALLOWED.to_vec(),
            t => vec![t],
        })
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
        "hooks": {"PreToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": hook}]}]},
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
    ])
    .args(["--allowedTools", &allowed.join(",")])
    .arg("--settings")
    .arg(&settings_path);
    // `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a `run/` e estas.
    if !dirs.is_empty() {
        cmd.arg("--add-dir").args(&dirs);
    }
    cmd.args(["--model", kind.model, "--effort", kind.effort])
        .args(["--max-budget-usd", &kind.cap_usd.to_string()]);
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
    std::fs::write(&alive, "")?;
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
        let tmp = progress.with_extension("novo");
        let mut v = json!({"model": kind.model, "since": since, "tools": out.tools,
            "plano": out.plan, "fontes": out.sources});
        if !note.is_empty() {
            v["nota"] = note.into();
        }
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &progress);
        }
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
    let used = || -> u64 {
        std::fs::read_to_string(rule_path.with_extension("usado"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    };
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
            if !sent {
                // Parado antes do pedido: não há turno para interromper.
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
            Err(RecvTimeoutError::Timeout) if t0.elapsed() < kind.deadline => continue,
            Err(RecvTimeoutError::Timeout) => {
                out.error = Some("o trabalhador passou do prazo".into());
                break;
            }
            Err(RecvTimeoutError::Disconnected) => {
                if !out.stopped {
                    out.error = Some("o trabalhador saiu sem resultado".into());
                }
                break;
            }
        };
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
            Some("assistant") => {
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
                    out.error = Some(why.unwrap_or("erro no trabalhador").into());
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

/// Trabalhador estreito rodando sobre o `agy`: sobe numa pasta isolada `run/w-<id>/` com seu
/// próprio `.agents/plugins/leme-worker/{plugin.json, hooks.json}` apontando `PreToolUse` `"*"`
/// para `leme portao <regra>`. Garante a mesma barreira de segurança e a marca `.usado` antes de
/// qualquer escrita.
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
    std::fs::create_dir_all(&work_dir)?;
    agy_rule["cwd"] = work_dir.display().to_string().into();
    std::fs::write(&rule_path, agy_rule.to_string())?;
    if let Some(w) = watch {
        w.arm(rule_path.with_extension("usado"));
    }

    let exe = std::env::current_exe()?;
    crate::agy::write_gate_plugin(&work_dir, "leme-worker", &exe, &rule_path)?;

    let list = |k: &str| -> Vec<&str> {
        rule[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let dirs = list("pastas");
    let mut allow = crate::history::agy_grants(rule);
    // Cada ferramenta de conector pelo nome, nunca o servidor inteiro.
    allow.extend(list("ferramentas").iter().filter_map(|t| {
        let (server, tool) = t.strip_prefix("mcp__")?.split_once("__")?;
        Some(format!("mcp({server}/{tool})"))
    }));
    let settings_path = stem.with_extension("settings.json");
    crate::agy::write_settings(&settings_path, &allow)?;

    let read_dirs: Vec<std::path::PathBuf> = dirs.iter().map(Into::into).collect();
    let model = cfg.resolve_model(kind.model);
    let cmd = crate::agy::stream_command(
        &work_dir,
        &model,
        kind.effort,
        None,
        &read_dirs,
        Some(&settings_path),
        false,
    );

    let (alive, stop) = (stem.with_extension("vivo"), stem.with_extension("parar"));
    std::fs::write(&alive, "")?;
    let progress = kind.task.map_or_else(
        || crate::actions::progress_path(cfg),
        |t| t.with_extension("andamento.json"),
    );
    let since = time::now_ms();
    let report = |out: &WorkerOut, note: &str| {
        let tmp = progress.with_extension("novo");
        let mut v = json!({"model": model, "since": since, "tools": out.tools,
            "plano": out.plan, "fontes": out.sources});
        if !note.is_empty() {
            v["nota"] = note.into();
        }
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &progress);
        }
    };
    let mut out = WorkerOut::default();
    report(&out, "");
    let (mut child, mut stdin, rx) = start(cmd)?;
    let msg = crate::agy::user_msg(prompt);
    writeln!(stdin, "{msg}")?;
    stdin.flush()?;

    let t0 = Instant::now();
    let (mut last, mut said, mut note) = (String::new(), Vec::<String>::new(), String::new());
    let task_stop = kind.task.map(|t| t.with_extension("parar"));
    let mut seen_tools = std::collections::HashSet::<u64>::new();
    let used = || -> u64 {
        std::fs::read_to_string(rule_path.with_extension("usado"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    };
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
                out.error = Some("o trabalhador passou do prazo".into());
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
        match ev {
            crate::agy::AgyEvent::Init { .. } => {}
            crate::agy::AgyEvent::Delta { text, .. } => {
                last.push_str(&text);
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
                if is_error && !output.contains(BLOCKED) && out.refused.is_none() {
                    out.refused = Some(output.clone());
                }
                if !output.is_empty() {
                    out.results.push(output);
                }
            }
            crate::agy::AgyEvent::Result {
                ok,
                response,
                error,
                ..
            } => {
                if ok && !response.trim().is_empty() {
                    last = response;
                }
                if !ok && !out.stopped {
                    out.error = Some(error.unwrap_or_else(|| "erro no trabalhador".into()));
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
    out.secs = t0.elapsed().as_secs_f64();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&work_dir);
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

/// O texto de um resultado de ferramenta. Os blocos de imagem (`source.data` no stream-json, `data`
/// no formato do MCP) vão para `images` e ficam no texto como `[imagem]`: o base64 nunca vira texto.
fn result_text(content: &Value, images: &mut Vec<(String, String)>) -> String {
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
        assert!(written(&ok, None, "o escritor", "criar", "o card").is_ok());
        let refused = WorkerOut {
            allowed: 1,
            results: vec!["error: sem permissão".into()],
            refused: Some("error: sem permissão".into()),
            ..WorkerOut::default()
        };
        // Um erro da ferramenta depois do portão pode ter saído mesmo assim (timeout, 502): dúvida,
        // com o texto dela depois da frase.
        let e = written(&refused, None, "o escritor", "criar", "o card").unwrap_err();
        assert!(
            matches!(e.downcast_ref::<crate::actions::Halt>(), Some(crate::actions::Halt::Unsure(w))
                if w == "a ferramenta devolveu um erro, e o card pode ter sido criado mesmo assim: confira no destino antes de pedir de novo\nerror: sem permissão"),
            "{e}"
        );
        let e = written(&refused, None, "o enviador", "enviar", "a mensagem").unwrap_err();
        assert_eq!(
            e.to_string(),
            "a ferramenta devolveu um erro, e a mensagem pode ter sido enviada mesmo assim: confira no destino antes de pedir de novo\nerror: sem permissão"
        );
        // Antes do portão, a falha é simples, e dá para tentar de novo.
        let before = WorkerOut {
            allowed: 0,
            ..WorkerOut::default()
        };
        let e = written(&before, None, "o escritor", "criar", "o card").unwrap_err();
        assert!(e.downcast_ref::<crate::actions::Halt>().is_none(), "{e}");
        let empty = WorkerOut {
            allowed: 1,
            ..WorkerOut::default()
        };
        let e = written(&empty, None, "o escritor", "criar", "o card").unwrap_err();
        assert!(
            matches!(
                e.downcast_ref::<crate::actions::Halt>(),
                Some(crate::actions::Halt::Unsure(w)) if w.starts_with("parou no meio e não sei se o card saiu (")
            ),
            "{e}"
        );
        let e = written(&empty, None, "o enviador", "enviar", "a mensagem").unwrap_err();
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
    fn agy_gate_enforces_allowlist_secrets_paths_history_and_mcp() {
        let dir = std::env::temp_dir().join(format!("leme-agy-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // O `git -C` só vale dentro de um repositório.
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&dir)
            .status()
            .unwrap();
        assert!(init.success());
        let dir_s = dir.to_string_lossy().to_string();
        let brain_rule = json!({
            "backend": "agy",
            "ferramentas": ["Read", "Grep", "Glob", "Bash", "mcp__leme"],
            "pastas": [dir_s],
            "repos": ["acme/loja"],
        });

        // Leitura/busca dentro da pasta liberada funciona.
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "read_file",
                &json!({"Path": format!("{dir_s}/src/main.rs")})
            ),
            Ok(())
        );
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "view_file",
                &json!({"AbsolutePath": format!("{dir_s}/README.md")})
            ),
            Ok(())
        );
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "grep_search",
                &json!({"SearchPath": dir_s, "Query": "fn main"})
            ),
            Ok(())
        );
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "find_by_name",
                &json!({"SearchDirectory": dir_s, "Pattern": "*.rs"})
            ),
            Ok(())
        );
        assert_eq!(
            gate_agy(&brain_rule, 0, "list_dir", &json!({"DirectoryPath": dir_s})),
            Ok(())
        );
        // Uma pasta com `.env` dentro não se busca inteira no cérebro, nem com o agy.
        std::fs::write(Path::new(&dir_s).join(".env"), "TOKEN=isca\n").unwrap();
        let grep = |extra: Value| {
            let mut args = json!({"SearchPath": dir_s, "Query": "TOKEN"});
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            gate_agy(&brain_rule, 0, "grep_search", &args)
        };
        assert!(grep(json!({})).unwrap_err().contains("segredo"));
        assert_eq!(grep(json!({"Includes": ["*.rs"]})), Ok(()));
        // Segredos são sempre negados mesmo dentro da pasta liberada.
        for bad_path in [
            format!("{dir_s}/.env"),
            format!("{dir_s}/.env.local"),
            format!("{dir_s}/certs/prod.pem"),
            format!("{dir_s}/id_rsa"),
            format!("{dir_s}/google_credentials.json"),
            format!("{dir_s}/tmp/local_secret.txt"),
            format!("{dir_s}/.kamal/secrets"),
        ] {
            let err =
                gate_agy(&brain_rule, 0, "read_file", &json!({"Path": bad_path})).unwrap_err();
            assert!(err.contains("segredo"), "{bad_path}: {err}");
        }
        assert!(
            gate_agy(
                &brain_rule,
                0,
                "grep_search",
                &json!({"SearchPath": dir_s, "Query": "KEY", "Includes": [".env*"]})
            )
            .unwrap_err()
            .contains("segredo")
        );
        // Fora das pastas é bloqueado.
        assert!(
            gate_agy(&brain_rule, 0, "read_file", &json!({"Path": "/etc/passwd"}))
                .unwrap_err()
                .contains("fora das pastas")
        );
        assert!(
            gate_agy(
                &brain_rule,
                0,
                "list_dir",
                &json!({"DirectoryPath": "/etc"})
            )
            .unwrap_err()
            .contains("fora das pastas")
        );
        // Escrita, browser e subagente são bloqueados.
        for forbidden in [
            "write_to_file",
            "replace_file_content",
            "multi_replace_file_content",
            "sed_file",
            "browser_click_element",
            "invoke_subagent",
        ] {
            let err = gate_agy(&brain_rule, 0, forbidden, &json!({})).unwrap_err();
            assert!(err.starts_with(BLOCKED), "{forbidden}: {err}");
        }
        // `run_command` passa pelo `history::check`.
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "run_command",
                &json!({"CommandLine": format!("git -C '{dir_s}' log -1")})
            ),
            Ok(())
        );
        assert!(
            gate_agy(
                &brain_rule,
                0,
                "run_command",
                &json!({"CommandLine": format!("git -C '{dir_s}' push")})
            )
            .is_err()
        );
        assert!(
            gate_agy(
                &brain_rule,
                0,
                "run_command",
                &json!({"CommandLine": "echo hi; rm -rf /"})
            )
            .is_err()
        );
        // MCP do leme liberado; MCP alheio bloqueado.
        assert_eq!(
            gate_agy(
                &brain_rule,
                0,
                "call_mcp_tool",
                &json!({"ServerName": "leme_leme", "ToolName": "recall", "Arguments": {"texto": "x"}})
            ),
            Ok(())
        );
        assert!(
            gate_agy(
                &brain_rule,
                0,
                "call_mcp_tool",
                &json!({"ServerName": "outro_srv", "ToolName": "delete_all", "Arguments": {}})
            )
            .is_err()
        );
        // Trabalhador de escrita MCP confere entrada exata e só uma vez.
        let writer_rule = json!({
            "backend": "agy",
            "ferramentas": ["mcp__cartoes__criar_card"],
            "entrada": {"board": "acme-loja", "body": "texto aprovado"}
        });
        assert_eq!(
            gate_agy(
                &writer_rule,
                0,
                "call_mcp_tool",
                &json!({"ServerName": "cartoes", "ToolName": "criar_card", "Arguments": {"board": "acme-loja", "body": "texto aprovado"}})
            ),
            Ok(())
        );
        assert!(
            gate_agy(
                &writer_rule,
                1,
                "call_mcp_tool",
                &json!({"ServerName": "cartoes", "ToolName": "criar_card", "Arguments": {"board": "acme-loja", "body": "texto aprovado"}})
            )
            .unwrap_err()
            .contains("já rodou")
        );
        assert!(
            gate_agy(
                &writer_rule,
                0,
                "call_mcp_tool",
                &json!({"ServerName": "cartoes", "ToolName": "criar_card", "Arguments": {"board": "outro", "body": "texto aprovado"}})
            )
            .unwrap_err()
            .contains("«board»")
        );
        // A análise (`"modo": "trabalho"` sem `escreve`) lê, mas não escreve nem manda nada.
        let sess_rule = json!({"backend": "agy", "modo": "trabalho", "pastas": [dir_s],
            "escreve": [], "raiz": dir_s, "repos": []});
        let write = json!({"TargetFile": format!("{dir_s}/out.txt")});
        for (tool, args) in [
            ("write_to_file", write.clone()),
            ("run_command", json!({"CommandLine": "git push"})),
            (
                "call_mcp_tool",
                json!({"ServerName": "slack", "ToolName": "send", "Arguments": {}}),
            ),
        ] {
            gate_agy(&sess_rule, 0, tool, &args).unwrap_err();
        }
        assert!(
            gate_agy(
                &sess_rule,
                0,
                "read_file",
                &json!({"Path": format!("{dir_s}/.env")})
            )
            .unwrap_err()
            .contains("segredo")
        );
        // Com `escreve`, o trabalho grava na pasta, mas nunca no que outro programa executa.
        let mut job = sess_rule.clone();
        job["escreve"] = json!([dir_s]);
        assert_eq!(gate_agy(&job, 0, "write_to_file", &write), Ok(()));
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
            assert!(gate_agy(&job, 0, "write_to_file", &args).is_err(), "{bad}");
        }
        // Um link para fora da pasta não leva a escrita com ele.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), dir.join("atalho")).unwrap();
            let args = json!({"TargetFile": format!("{dir_s}/atalho/x.txt")});
            gate_agy(&job, 0, "write_to_file", &args).unwrap_err();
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
        crate::brain::tests::only_reads(&v["permissions"]["allow"]);
        assert_eq!(
            v["permissions"]["deny"],
            json!(["command(git push)", "command(gh pr merge)"])
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
