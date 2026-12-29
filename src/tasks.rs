//! As tarefas do painel da direita: um tipo de item só para tudo o que o leme começou e que trabalha
//! fora da conversa (a pesquisa, o trabalho num repositório, e as ações aprovadas que rodam ao lado:
//! o card, a mensagem no Slack e o merge). O painel não mostra mais nada: o que roda na conta sem o
//! leme ter começado não é dele. Cada fonte manda ao painel só o que mudou desde a leitura anterior
//! (`Seen`): `Out::Task` para a tarefa nova ou mudada, `Out::TaskGone` para a que sumiu.
//!
//! Toda tarefa fica em `tarefas/<id>.json` na pasta de dados (`Saved`): quem roda escreve, o núcleo
//! lê a pasta a cada segundo, manda ao painel e, quando uma termina, grava uma vez o evento `tarefa`,
//! de onde saem a linha «… terminou» na conversa e o resultado no L3 da próxima mensagem da frente. O
//! resultado fica no arquivo: o painel mostra as das últimas 24 h, e ele sobrevive a fechar o app.

use crate::config::Config;
use crate::{Res, db, redact, time};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// O painel mostra as tarefas terminadas há menos que isso.
pub const SHOWN_MS: i64 = 24 * 60 * 60_000;
/// Como a pesquisa diz que não concluiu (`research::prompt`).
pub const INCONCLUSIVE: &str = "Não deu para concluir";
/// A pesquisa que esbarrou numa parede de verdade (um repositório sem acesso): não é «falhou».
pub const OPEN: &str = "sem conclusão";
/// Os estados de quem acabou.
pub const ENDED: [&str; 4] = ["pronto", OPEN, "falhou", "parado"];
/// O trabalho parou esperando o operador: uma pergunta, uma decisão ou um pedido de permissão.
pub const ASKS: &str = "precisa de você";

/// Os estados do painel, na ordem em que aparecem: o que pede o operador primeiro. São os que mudam
/// o que ele faz: responder, abrir o resultado, esperar, ver o erro, ou nada.
pub const STATES: [&str; 6] = [ASKS, "pronto", OPEN, "rodando", "falhou", "parado"];

/// Os tetos das listas de uma tarefa: o plano, as fontes, os arquivos e os PRs. A tela mostra menos
/// (e um «+N»); o arquivo da tarefa nunca cresce sem limite.
pub const MAX_STEPS: usize = 8;
pub const MAX_LIST: usize = 40;

/// Um passo do plano de quem roda: o que ele disse que ia fazer, e em que pé está (`feito`, `agora`,
/// `depois` ou `falhou`), com o desvio ou o motivo da parede.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Step {
    pub label: String,
    pub state: String,
    pub note: Option<String>,
}

/// Uma fonte que a pesquisa leu, como chip: o rótulo (`acme/loja#41`, `src/frete/prazo.rb`), o tipo
/// (`pr`, `arquivo`, `historico`, `web`, `issue`) e o que ela é.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Source {
    pub label: String,
    pub kind: String,
    pub note: Option<String>,
}

/// Um arquivo que o trabalho mudou, com as linhas acrescentadas e tiradas.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Changed {
    pub file: String,
    pub add: u32,
    pub del: u32,
    /// Uma ferramenta o escreveu (a trava das dependências, o que o build gera): fica no fim da lista e
    /// fora do total.
    #[serde(default)]
    pub generated: bool,
}

/// Um PR do trabalho: o nome (`acme/loja#52`), o título e o estado (`aberto`, `em revisão`,
/// `CI vermelho`, `mergeado` ou `fechado`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Pr {
    pub name: String,
    pub title: String,
    pub state: String,
}

/// As ações aprovadas que rodam ao lado da conversa, cada uma como tarefa.
pub const ACTIONS: [&str; 3] = ["card", "mensagem", "merge"];

/// Um item do painel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Task {
    /// Único entre os tipos: `pesquisa:mj9x2k1f`, `trabalho:mj9x2k1g`, `card:…`
    pub id: String,
    /// `pesquisa`, `trabalho`, `card`, `mensagem` ou `merge`.
    pub kind: String,
    pub title: String,
    /// A frente, quando se sabe.
    pub ws: Option<String>,
    /// Um dos `STATES`.
    pub state: String,
    /// Onde: o repositório ou a pasta.
    pub place: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub started_at: i64,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub ended_at: Option<i64>,
    /// Quando ele de fato acabou (a última mensagem dele). Com o leme fechado, `ended_at` é a hora em que o leme
    /// abriu e viu.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub done_at: Option<i64>,
    /// `há 12 min`, desde o começo.
    pub since: String,
    /// Quando o operador pediu algo a ela pela última vez, depois do começo: é daí que o relógio conta.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub asked_at: Option<i64>,
    /// Roda, mas parada à espera de algo de fora (o CI, o limite da conta).
    #[serde(default)]
    pub waiting: bool,
    /// A linha ao vivo de quem está rodando.
    pub progress: Option<String>,
    /// O resultado em até duas linhas, à vista sem abrir.
    pub summary: Option<String>,
    /// A pergunta que ficou para o operador num trabalho que acabou: à vista no bloco também quando a
    /// resposta, longa, aparece só resumida.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ask: Option<String>,
    /// O que o operador pediu para depois deste trabalho, nas palavras dele: pronto ele, o leme volta a
    /// elas (`chat::Chat::after_job`). Sai quando ele tem a resposta, ou desiste.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub depois: Option<String>,
    /// O que o clique mostra antes do texto: a pasta, o modelo, o custo.
    pub detail: Vec<String>,
    /// O texto longo que o clique mostra: a última mensagem, a resposta.
    pub text: Option<String>,
    /// A linha que «abrir» (ou «responder») manda ao núcleo, como se o operador a digitasse; sem
    /// ela, não há o botão.
    pub open: Option<String>,
    /// O link do que a ação criou ou enviou (o card, a mensagem, o PR): o «abrir» de uma ação leva a
    /// ele, não à conversa da tarefa.
    #[serde(default)]
    pub link: Option<crate::actions::Link>,
    /// A linha que «parar» manda ao núcleo; sem ela, não há o botão.
    #[serde(default)]
    pub stop: Option<String>,
    /// O plano de quem roda, como ele o disse, com o passo de agora e os desvios.
    #[serde(default)]
    pub plan: Vec<Step>,
    /// O pedido do trabalho em itens (`contract.rs`), e como cada um ficou depois da conferência do
    /// leme: `depois`, `feito` ou `falhou`, com o que falta ou o que não deu para conferir.
    #[serde(default)]
    pub wanted: Vec<Step>,
    /// O que a pesquisa leu, na ordem.
    #[serde(default)]
    pub sources: Vec<Source>,
    /// O que o trabalho mudou na pasta dele, os maiores primeiro.
    #[serde(default)]
    pub files: Vec<Changed>,
    /// Os PRs do trabalho.
    #[serde(default)]
    pub prs: Vec<Pr>,
    /// As opções que o trabalho que precisa de você listou, para responder com um clique.
    #[serde(default)]
    pub options: Vec<String>,
    /// Quanto custou, em dólares, quando se sabe.
    #[serde(default)]
    pub cost: Option<f64>,
    /// O que o operador disse à pesquisa ou ao trabalho enquanto ele rodava (`tell`), na ordem. Vem
    /// do arquivo ao lado da tarefa (`told_path`), só na tela.
    #[serde(default)]
    pub told: Vec<Told>,
    /// A ordem agendada que achou esta novidade (`agenda.rs`): o app a notifica como a agenda.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agenda: Option<String>,
    /// O uuid da mensagem do operador que a pediu. Sem ele, não se sabe qual foi.
    #[serde(default)]
    pub from: Option<String>,
    /// O cartão que a aprovou, numa ação: é lá que se vê como ela acabou.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub proposal: Option<i64>,
    /// O trabalho que terminou em parte: o que «Pedir o que falta» manda a ele. Sem ele, não há o botão.
    #[serde(default)]
    pub rest: Option<String>,
    /// O que esse botão diz quando o clique libera um bypass ou um comando. Sem ele, «Pedir o que falta».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_label: Option<String>,
    /// A próxima etapa do pedido, que espera o clique dele (`In::Next`). Sem ela, não há o botão.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// O que o clique nesse botão leva junto: a pergunta da etapa e até onde o trabalho vai.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_note: Option<String>,
    /// O fim (`ended_at`) que o operador deixou como está, em parte: se ele roda de novo, deixa de valer.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub left: Option<i64>,
}

/// Uma mensagem na conversa de uma tarefa. A do operador fica na fila até a próxima pausa de quem
/// roda, quando o leme a entrega (`sent`); `read`, quando ele a leu. Na fila, edita-se e tira-se
/// (`retell`). A resposta do trabalho entra na mesma lista, com `from` (`heard`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Told {
    pub n: u32,
    pub text: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub at: i64,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub sent: Option<i64>,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub read: Option<i64>,
    /// Não chegou: o motivo. Editar a põe de volta na fila.
    pub error: Option<String>,
    /// Quem disse: vazio, o operador; numa resposta do trabalho, o id dela no transcript dele.
    #[serde(default)]
    pub from: Option<String>,
    /// Os caminhos das imagens que iam com a mensagem (`images::listed`): vão ao trabalho, e não à tela.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(skip))]
    pub pics: String,
}

/// Uma tarefa como fica no arquivo: o `Task` com os campos no topo, e o que é de quem a roda.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(flatten)]
    pub task: Task,
    /// A pergunta da pesquisa, ou o pedido do trabalho, inteiro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pergunta: Option<String>,
    /// O arquivo do briefing (o trabalho).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub briefing: Option<String>,
    /// Os repositórios da pesquisa; vazio, todos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<String>,
    /// Pediu (antes) ou usou (depois) a web: o resultado é texto de terceiros.
    #[serde(default)]
    pub web: bool,
    /// A conversa que a pediu não tinha texto de outras pessoas. Quem escreve o pedido é o cérebro: sem isto
    /// (e numa tarefa de antes desta versão), quem lê a tarefa fica com a marca (`actions::Kept`).
    #[serde(default)]
    pub limpa: bool,
    /// O processo que a roda; sem ele vivo, a que dizia «rodando» parou (o app fechou, a máquina
    /// caiu). Quem roda fora do leme (o `claude --bg` do trabalho) não o põe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// O núcleo que a pediu: fechado ele, a pesquisa para; a ação aprovada roda numa thread dele.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nucleo: Option<u32>,
    /// O trabalho: o id curto que o `claude --bg` devolveu e o da conversa dele, para acompanhar,
    /// parar e retomar com a resposta. Nunca vão à tela.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversa: Option<String>,
    /// A pasta onde o trabalho roda agora, como o CLI a lista: é dela que ele se retoma.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pasta: Option<String>,
    /// Quantas vezes o operador respondeu ao trabalho, e quando foi a última: o que o CLI dizia da
    /// sessão antes dela não vale mais.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub respostas: u32,
    /// Quantas vezes o leme esperou o limite de uso da conta voltar para retomar o trabalho.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub limites: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respondido: Option<i64>,
    /// Até quando o que o CLI lista da sessão não vale: enquanto o leme leva uma mensagem ao trabalho
    /// (para a sessão e a acorda), um prazo; depois, a hora em que ela acordou.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acordando: Option<i64>,
    /// Quantas vezes o trabalho já tinha acabado e voltou por uma mensagem do operador.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub voltas: u32,
    /// O estado em que ele tinha acabado, até ele mexer em algo depois disso: se só responder, volta a
    /// ele.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub antes: Option<String>,
    /// Modelo e esforço do trabalho (usado pelo executor de trabalhos no `agy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modelo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esforco: Option<String>,
    /// O pedido a uma análise que ainda não chegou ao operador: sai quando o leme responde com ele.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub espera: Option<Awaited>,
    /// Quantas vezes o passo de depois (`Task::depois`) já foi ao cérebro, como `Awaited::idas`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub idas_depois: i64,
    /// Um turno da volta (a análise ou o passo de depois) já começou e não acabou: o próximo confere o que foi
    /// feito.
    #[serde(default, skip_serializing_if = "is_default")]
    pub refazer: bool,
    /// O trabalho: o leme já o encerrou e tirou a cópia (`agents::sweep`). Sem valor, ele começou
    /// antes de o leme limpar o que abre, e fica como está.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limpo: Option<bool>,
    /// O trabalho: o cartão que liberou a pasta só para ele (`trust::close_once`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liberou: Option<i64>,
}

/// O que o leme precisa para responder ao operador quando a análise acabar (`sessions::ended`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Awaited {
    /// A sessão da análise e o número do pedido na pasta dela.
    pub sessao: String,
    pub n: String,
    /// As palavras do operador que a pediram: por elas se acha o pedido dele.
    pub ordem: String,
    /// O que ela trouxe, como o cérebro o lê, e o passo dela, com o custo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volta: Option<(String, serde_json::Value)>,
    /// Quantas vezes o resultado já foi ao cérebro: um que derruba o leme não vai para sempre.
    #[serde(default)]
    pub idas: i64,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub fn dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("tarefas")
}

/// O arquivo de uma tarefa: `tarefas/<id>.json` (com `:` trocado por `_` no nome do arquivo).
pub fn path(cfg: &Config, id: &str) -> PathBuf {
    let d = dir(cfg);
    let safe = d.join(format!("{}.json", crate::platform::safe_file_name(id)));
    #[cfg(unix)]
    if !safe.exists() {
        let legacy = d.join(format!("{id}.json"));
        if legacy.exists() {
            return legacy;
        }
    }
    safe
}

/// Um erro do sistema ao gravar: o cru vai ao stderr, e a tela recebe uma frase com o que fazer.
fn unsaved(e: std::io::Error) -> Box<dyn std::error::Error> {
    eprintln!("leme: não gravei na pasta das tarefas: {e}");
    "não consegui gravar na pasta de dados do leme: confira o espaço em disco e tente de novo"
        .into()
}

/// Uma trava na mão. Solta com `unlock`, e não só ao fechar: um processo que outra thread está abrindo herda o
/// arquivo até o exec, e a trava ficaria presa com ele, depois de quem a tinha já ter terminado.
pub(crate) struct Held(std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// A trava de um arquivo da tarefa (`<id>.<name>`), entre threads e processos (o app, a TUI, o MCP do
/// cérebro). O sistema a solta também quando quem a tinha morreu.
pub(crate) fn lock(task: &Path, name: &str) -> Res<Held> {
    let f = lock_file(task, name)?;
    f.lock().map_err(unsaved)?;
    Ok(Held(f))
}

/// A mesma trava, sem esperar: `None` se outro a tem.
pub(crate) fn try_lock(task: &Path, name: &str) -> Res<Option<Held>> {
    let f = lock_file(task, name)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(Held(f))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(unsaved(e)),
    }
}

fn lock_file(task: &Path, name: &str) -> Res<std::fs::File> {
    if let Some(d) = task.parent() {
        crate::platform::create_dir_private(d).map_err(unsaved)?;
    }
    crate::platform::open_private(
        std::fs::OpenOptions::new().write(true).create(true),
        &task.with_extension(name),
    )
    .map_err(unsaved)
}

/// Troca o arquivo inteiro (`platform::replace`), com a frase da tela em vez do erro do sistema.
pub(crate) fn replace(path: &Path, body: &str) -> Res<()> {
    crate::platform::replace(path, body, true).map_err(unsaved)
}

/// Grava a tarefa inteira, por cima do que houver: para quem a cria ou é o único a escrever nela. Quem
/// muda uma que já existe usa `edit`.
pub fn save(path: &Path, s: &Saved) -> Res<()> {
    let _held = lock(path, "trava")?;
    write(path, s)
}

/// Relê a tarefa, muda e grava, com a trava: o acompanhamento, a resposta do operador e a tela mexem
/// na mesma tarefa ao mesmo tempo, e uma leitura velha não pode apagar o que outro gravou. Com erro,
/// nada se grava. `f` não pode demorar.
pub fn edit<T>(path: &Path, f: impl FnOnce(&mut Saved) -> Res<T>) -> Res<T> {
    let _held = lock(path, "trava")?;
    let mut s = load(path)?;
    let before = s.clone();
    let out = f(&mut s)?;
    if s != before {
        write(path, &s)?;
    }
    Ok(out)
}

/// Pergunta, resumo e texto vão redigidos.
fn write(path: &Path, s: &Saved) -> Res<()> {
    let mut s = s.clone();
    let red = |t: &mut Option<String>| {
        if let Some(x) = t.as_mut() {
            *x = redact::redact(x).into_owned();
        }
    };
    red(&mut s.pergunta);
    red(&mut s.task.summary);
    red(&mut s.task.text);
    replace(path, &serde_json::to_string(&s)?)
}

/// Lê a tarefa, com os nomes de antes trocados pelos de agora: os estados do painel de sessões
/// (`atenção`, `esperando`, `feito`, `cancelado`, `inativo`) e o `agente`, que virou `trabalho`.
pub fn load(path: &Path) -> Res<Saved> {
    let mut s: Saved = serde_json::from_str(&crate::platform::read(path)?)?;
    let t = &mut s.task;
    let state = match t.state.as_str() {
        "atenção" => ASKS,
        "esperando" => "rodando",
        "feito" => "pronto",
        "cancelado" | "inativo" => "parado",
        st => st,
    };
    t.state = state.into();
    if t.kind == "agente" {
        t.kind = "trabalho".into();
        t.title = t.title.trim_start_matches("leme · ").into();
        if s.cli.is_none() {
            s.cli = t.id.strip_prefix("agente:").map(String::from);
        }
    }
    Ok(s)
}

/// Todas as tarefas da pasta; um arquivo que não se lê fica de fora.
pub fn all(cfg: &Config) -> Vec<Saved> {
    let Ok(rd) = std::fs::read_dir(dir(cfg)) else {
        return vec![];
    };
    // Pelo nome, sempre na mesma ordem: a do `read_dir` muda de um sistema de arquivos para outro.
    let mut paths: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && !is_aside(p))
        .collect();
    paths.sort();
    paths.iter().filter_map(|p| load(p).ok()).collect()
}

/// O andamento, as mensagens e o contrato ao lado da tarefa (`<id>.andamento.json`,
/// `<id>.dizer.json`, `<id>.contrato.json`) não são tarefa.
fn is_aside(p: &Path) -> bool {
    p.file_stem()
        .and_then(|s| Path::new(s).extension())
        .is_some()
}

/// Como começa o pedido do que ficou de fora ([`rest`]). Os itens que ele lista quem escreveu foi o modelo.
pub const REST: &str = "Complete o que faltou: ";

/// Quantas mensagens esperam a tarefa ler, e o tamanho de cada uma.
pub const MAX_TOLD: usize = 20;
pub const TOLD_CHARS: usize = 8_000;
/// Quanto cabe por ler, somado: elas vão juntas num argumento só, e a linha de comando do Windows para em
/// 32 mil caracteres.
const TOLD_TOTAL: usize = 24_000;
/// A mesma mensagem de novo antes disso é o segundo clique do mesmo gesto.
const DOUBLE_MS: i64 = 2_000;

/// As mensagens do operador a uma tarefa, ao lado dela: `tarefas/<id>.dizer.json`. Fora do arquivo da
/// tarefa porque quem a roda grava o arquivo inteiro e apagaria uma mensagem que chegou no meio.
pub fn told_path(task: &Path) -> PathBuf {
    task.with_extension("dizer.json")
}

/// As mensagens de uma tarefa; sem o arquivo, nenhuma.
pub fn told(task: &Path) -> Vec<Told> {
    crate::platform::read(&told_path(task))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Muda as mensagens com a trava delas: o núcleo do app, o da TUI, o MCP do cérebro e quem roda a
/// tarefa escrevem nelas, e um não pode apagar o que o outro gravou.
fn with_told<T>(task: &Path, f: impl FnOnce(&mut Vec<Told>) -> Res<T>) -> Res<T> {
    let _held = lock(task, "dizer.trava")?;
    let mut list = told(task);
    let out = f(&mut list)?;
    replace(&told_path(task), &serde_json::to_string(&list)?)?;
    Ok(out)
}

/// Guarda na conversa da tarefa as respostas dela que ainda não estão lá, pelo id de cada uma, na
/// ordem em que foram ditas.
// ponytail: a conversa inteira num arquivo só, regravado a cada resposta; milhares pedem um .jsonl.
pub fn heard(task: &Path, replies: &[Told]) -> Res<()> {
    let new = |list: &[Told], r: &Told| !list.iter().any(|m| source(m) == source(r));
    let known = told(task);
    if !replies.iter().any(|r| new(&known, r)) {
        return Ok(());
    }
    with_told(task, |list| {
        for r in replies {
            if new(list, r) {
                list.push(Told {
                    n: next(list),
                    ..r.clone()
                });
            }
        }
        list.sort_by_key(|m| m.at);
        Ok(())
    })
}

/// O fim de uma vez que o leme conferiu, no lugar da fala do trabalho com o mesmo id (`from`): a entrega
/// é a resposta, e «entreguei» não entra na conversa ao lado dela.
pub fn heard_as(task: &Path, reply: Told) -> Res<()> {
    with_told(task, |list| {
        let n = match list.iter().position(|m| source(m) == source(&reply)) {
            Some(i) => list.remove(i).n,
            None => next(list),
        };
        list.push(Told { n, ..reply });
        list.sort_by_key(|m| m.at);
        Ok(())
    })
}

/// De que fala do trabalho uma mensagem veio; a linha que o leme pôs no lugar dela leva `leme:` antes.
fn source(m: &Told) -> Option<&str> {
    m.from
        .as_deref()
        .map(|f| f.strip_prefix("leme:").unwrap_or(f))
}

/// A conversa com um trabalho, na ordem: o que o operador disse e o que ele respondeu. A de um
/// trabalho de antes de ela se guardar traz só o resultado.
pub fn talk(task: &Path, s: &Saved) -> Vec<Told> {
    let mut list = told(task);
    let t = &s.task;
    if t.state != "rodando"
        && !list.iter().any(|m| m.from.is_some())
        && let Some(text) = t.text.clone()
    {
        list.push(Told {
            text,
            at: t.ended_at.unwrap_or(t.started_at),
            from: Some("fim".into()),
            ..Told::default()
        });
        list.sort_by_key(|m| m.at);
    }
    list
}

fn next(list: &[Told]) -> u32 {
    list.iter().map(|m| m.n).max().unwrap_or(0) + 1
}

/// A tarefa de um id que veio de fora (a tela, o cérebro): nada de caminho.
pub fn by_id(cfg: &Config, id: &str) -> Res<(PathBuf, Saved)> {
    let missing = || format!("não há a tarefa «{id}»");
    if id.is_empty() || id.contains(['/', '.', '\\']) {
        return Err(missing().into());
    }
    let path = path(cfg, id);
    let s = load(&path).map_err(|_| missing())?;
    Ok((path, s))
}

/// O trabalho `id` parou antes de começar (`agents::unborn`).
pub fn stuck(cfg: &Config, id: &str) -> bool {
    by_id(cfg, id).is_ok_and(|(_, s)| crate::agents::unborn(&s))
}

/// Diz algo a uma pesquisa que roda ou a um trabalho: a mensagem entra na fila dele e vai na próxima
/// pausa (`worker::run`, `agents::deliver`), sem parar o que ele já fez. O trabalho parado também a
/// recebe, na pergunta ou depois do fim: ela o acorda.
pub fn tell(cfg: &Config, id: &str, text: &str) -> Res<String> {
    tell_with(cfg, id, text, "")
}

/// `tell`, com as imagens do turno junto (só um trabalho as recebe).
pub fn tell_with(cfg: &Config, id: &str, text: &str, pics: &str) -> Res<String> {
    let (path, s) = by_id(cfg, id)?;
    let t = &s.task;
    match t.kind.as_str() {
        "trabalho" => {
            crate::agents::jobs_on(cfg)?;
            match text.trim() {
                crate::agents::RETRY if crate::agents::unborn(&s) => {
                    return crate::agents::retry(cfg, &path);
                }
                crate::agents::GIVE_UP if crate::agents::unborn(&s) => {
                    return crate::agents::stop(cfg, &path);
                }
                _ => hears(cfg, &s)?,
            }
            queue_told(&path, text, pics, &t.title)?;
            Ok(format!("a mensagem foi para «{}»", t.title))
        }
        "pesquisa" if t.state != "rodando" => {
            Err(format!("«{}» já acabou: {}", t.title, t.state).into())
        }
        "pesquisa" => {
            queue_told(&path, text, "", &t.title)?;
            Ok(format!("vai na próxima pausa de «{}»", t.title))
        }
        _ => Err(format!("«{}» não recebe mensagem", t.title).into()),
    }
}

/// O operador deixa como está o trabalho que terminou em parte.
pub fn leave(cfg: &Config, id: &str) -> Res<()> {
    let (path, _) = by_id(cfg, id)?;
    edit(&path, |s| {
        if s.task.kind == "trabalho" {
            if s.task.state == OPEN {
                s.task.left = s.task.ended_at;
            }
            // Deixado como está, o passo de depois não vem.
            s.task.depois = None;
        }
        Ok(())
    })?;
    // O cartão que libera a pasta para a etapa seguinte sai junto: o Enter nele a começaria.
    crate::actions::drop_stage(&crate::db::open(&cfg.db_path())?, cfg, id)
}

/// O pedido do que faltou num trabalho que terminou em parte. Leva só os itens, que são do pedido: o motivo
/// de cada um quem escreveu foi o trabalho, e não volta a ele como palavra do operador.
pub fn rest(cfg: &Config, s: &Saved) -> Option<String> {
    let t = &s.task;
    // O que o portão segurou vai na frase do núcleo, que o clique libera (`outward::hear`).
    let held = crate::contract::load(&path(cfg, &t.id)).ok();
    let free = held.and_then(|c| crate::outward::line(&c.seguro));
    let missing: Vec<&str> = (t.wanted.iter())
        .filter(|i| i.state == "falhou" && !(free.is_some() && i.label.starts_with("Liberar ")))
        .map(|i| i.label.trim_end_matches('.'))
        .collect();
    let asks = t.kind == "trabalho" && t.state == OPEN && !(missing.is_empty() && free.is_none());
    (asks && hears(cfg, s).is_ok()).then(|| {
        let mut text = format!("{REST}{}.", missing.join("; "));
        if let Some(l) = free {
            text = match missing.is_empty() {
                true => l,
                // A frase do núcleo tem de chegar inteira: corta-se o que vem antes.
                false => {
                    let room = TOLD_CHARS.saturating_sub(l.chars().count() + 3);
                    format!("{} {l}", crate::context::cut(&text, room))
                }
            };
        }
        crate::context::cut(&text, TOLD_CHARS - 1)
    })
}

/// A próxima etapa de um trabalho que acabou em parte: o botão a mostra, e o clique a começa
/// (`agents::start_stage`).
pub fn waiting_stage(cfg: &Config, s: &Saved) -> Option<String> {
    let t = &s.task;
    // A que ele deixou como está não espera: nem o botão nem um cartão velho a começa.
    let left = t.left.is_some() && t.left == t.ended_at;
    if t.kind != "trabalho" || t.state != OPEN || left {
        return None;
    }
    let c = crate::contract::load(&path(cfg, &t.id)).ok()?;
    let first = c.seguir.is_object().then(|| c.later())?.into_iter().next();
    first.map(|w| w.label)
}

/// O que o clique na próxima etapa leva além do texto dela, dito junto do botão.
pub fn stage_note(cfg: &Config, s: &Saved) -> Option<String> {
    waiting_stage(cfg, s)?;
    let c = crate::contract::load(&path(cfg, &s.task.id)).ok()?;
    let ask = c.depois[0]["pergunta"]
        .as_str()
        .map(|q| format!("Antes, você decide: {q}"));
    let merge = (!crate::agents::passes(&c).is_empty()).then(|| "Vai até o merge.".to_string());
    Some(
        [ask, merge]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
    )
    .filter(|n| !n.is_empty())
}

/// O que o botão de [`rest`] diz (`outward::button`).
pub fn rest_label(cfg: &Config, s: &Saved) -> Option<String> {
    let held = crate::contract::load(&path(cfg, &s.task.id)).ok()?;
    crate::outward::button(&held.seguro)
}

/// Um trabalho ainda recebe mensagem; o erro diz por que não.
pub fn hears(cfg: &Config, s: &Saved) -> Res<()> {
    crate::agents::jobs_on(cfg)?;
    let title = &s.task.title;
    if crate::agents::unborn(s) {
        return Err(format!(
            "«{title}» ainda não começou, então não há a quem responder: dá para tentar de novo ou cancelar"
        )
        .into());
    }
    if s.task.state != "rodando" && s.conversa.is_none() {
        return Err(format!("«{title}» não chegou a começar: peça de novo").into());
    }
    Ok(())
}

/// Põe a mensagem na fila de `task` (a de uma tarefa, ou a de uma sessão na pasta), redigida, até
/// `MAX_TOLD` por ler. Quem a entrega é a `Delivery` de quem roda. A longa demais não vai, mas fica
/// guardada com o motivo, para o operador encurtar em vez de escrever de novo.
pub fn queue_told(task: &Path, text: &str, pics: &str, title: &str) -> Res<()> {
    let text = text.trim();
    if text.is_empty() {
        return Err("mensagem vazia".into());
    }
    let long = (text.chars().count() > TOLD_CHARS)
        .then(|| format!("a mensagem passa de {TOLD_CHARS} caracteres: encurte e mande de novo"));
    let now = time::now_ms();
    let size = text.chars().count();
    let text = redact::redact(text).into_owned();
    with_told(task, |list| {
        let waits = |m: &&Told| m.from.is_none() && m.read.is_none() && m.error.is_none();
        if list
            .last()
            .filter(waits)
            .is_some_and(|m| m.text == text && now - m.at < DOUBLE_MS)
        {
            return Ok(());
        }
        let unread: Vec<usize> = list
            .iter()
            .filter(waits)
            .map(|m| m.text.chars().count())
            .collect();
        if long.is_none()
            && (unread.len() >= MAX_TOLD || unread.iter().sum::<usize>() + size > TOLD_TOTAL)
        {
            return Err(format!("«{title}» já tem mensagens suas demais por ler").into());
        }
        list.push(Told {
            n: next(list),
            text,
            at: now,
            sent: long.as_ref().map(|_| now),
            error: long.clone(),
            pics: pics.to_string(),
            ..Told::default()
        });
        Ok(())
    })?;
    long.map_or(Ok(()), |e| Err(e.into()))
}

/// Edita (com `text`) ou tira (sem) uma mensagem que a tarefa ainda não leu. A que não chegou volta à
/// fila ao ser editada.
pub fn retell(cfg: &Config, id: &str, n: u32, text: Option<&str>) -> Res<String> {
    let (path, s) = by_id(cfg, id)?;
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    if text.is_some_and(|t| t.chars().count() > TOLD_CHARS) {
        return Err(format!("a mensagem passa de {TOLD_CHARS} caracteres").into());
    }
    with_told(&path, |list| {
        let i = list
            .iter()
            .position(|m| m.n == n && m.from.is_none())
            .ok_or("essa mensagem não existe mais")?;
        if list[i].sent.is_some() && list[i].error.is_none() {
            return Err(format!("«{}» já recebeu essa mensagem", s.task.title).into());
        }
        Ok(match text {
            Some(t) => {
                let m = &mut list[i];
                m.text = redact::redact(t).into_owned();
                // Vai de novo, então é de agora: no lugar de antes, ficaria atrás do que veio depois.
                (m.at, m.sent, m.error) = (time::now_ms(), None, None);
                "mensagem trocada: vai na próxima pausa".to_string()
            }
            None => {
                list.remove(i);
                "mensagem tirada: ela não vai".to_string()
            }
        })
    })
}

/// Tira da fila as mensagens que ainda não foram, marcando a hora: quem as entrega é um só, ainda que o
/// app e a TUI vejam a mesma pausa. Sem nenhuma na fila, nem trava.
pub fn take_told(task: &Path, now: i64) -> Res<Vec<Told>> {
    if !told(task).iter().any(|m| m.sent.is_none()) {
        return Ok(vec![]);
    }
    with_told(task, |list| {
        Ok(list
            .iter_mut()
            .filter(|m| m.sent.is_none())
            .map(|m| {
                m.sent = Some(now);
                m.clone()
            })
            .collect())
    })
}

/// Marca as mensagens `ns` como lidas (`error` vazio) ou como as que não chegaram.
pub fn mark_told(task: &Path, ns: &[u32], now: i64, error: Option<&str>) -> Res<()> {
    with_told(task, |list| {
        for m in list.iter_mut().filter(|m| ns.contains(&m.n)) {
            match error {
                None => m.read = Some(now),
                Some(e) => m.error = Some(e.into()),
            }
        }
        Ok(())
    })
}

/// A entrega no meio de um turno em stream-json, a uma pesquisa (`worker::run`) ou a uma sessão na
/// pasta (`sessions.rs`): na pausa, o que espera na fila vai ao stdin com um uuid, e o eco dele
/// (`--replay-user-messages`) prova que o modelo leu. Quando mandar (a pausa, o turno que acabou com
/// mensagem por ler) é de quem roda.
#[derive(Default)]
pub struct Delivery {
    /// O uuid de cada mensagem mandada e os números da fila que ela leva.
    sent: Vec<(String, Vec<u32>)>,
    polled: Option<std::time::Instant>,
}

impl Delivery {
    /// Manda o que espera na fila de `task`, perguntando a ela no máximo a cada 300 ms. Devolve se
    /// mandou.
    pub fn send(&mut self, task: &Path, stdin: &mut impl Write) -> bool {
        if self
            .polled
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300))
        {
            return false;
        }
        self.polled = Some(std::time::Instant::now());
        let list = take_told(task, time::now_ms()).unwrap_or_default();
        if list.is_empty() {
            return false;
        }
        let uuid = format!(
            "{:08x}-0000-4000-8000-{:012x}",
            std::process::id(),
            time::now_ms()
        );
        let msg = json!({"type": "user", "uuid": uuid,
            "message": {"role": "user", "content": told_prompt(&list)}});
        let _ = writeln!(stdin, "{msg}").and_then(|()| stdin.flush());
        self.sent.push((uuid, list.iter().map(|m| m.n).collect()));
        true
    }

    /// O eco `v` (um `user` com `isReplay`) é de uma mensagem mandada: ela fica lida. Devolve se era.
    pub fn echoed(&mut self, task: &Path, v: &serde_json::Value) -> bool {
        let Some(i) = self.sent.iter().position(|(u, _)| v["uuid"] == u.as_str()) else {
            return false;
        };
        let (_, ns) = self.sent.remove(i);
        let _ = mark_told(task, &ns, time::now_ms(), None);
        true
    }

    /// Mandou, e o eco ainda não voltou.
    pub fn pending(&self) -> bool {
        !self.sent.is_empty()
    }

    /// A próxima `send` pergunta à fila na hora.
    pub fn poll_now(&mut self) {
        self.polled = None;
    }
}

/// O texto que leva as mensagens a quem roda: o que o operador disse, como ele disse.
pub fn told_prompt(list: &[Told]) -> String {
    let said: Vec<&str> = list.iter().map(|m| m.text.as_str()).collect();
    format!(
        "O operador diz, no meio do trabalho: {}\n\n(Siga com isso de onde parou, sem refazer o que \
         já está feito. Se você já tinha terminado, escreva o resultado inteiro de novo, com isso.)",
        said.join("\n\n")
    )
}

/// O processo `pid` está vivo (não zumbi) e tem `word` na linha de comando: o id da tarefa, para um
/// pid reaproveitado não valer.
pub fn alive(pid: u32, word: &str) -> bool {
    crate::platform::process_alive(pid, word)
}

/// A tarefa que diz rodar ainda roda: o processo dela está vivo. A pesquisa que ainda não gravou o
/// pid teve 30 s para começar; a ação aprovada vive com o núcleo que a roda; o trabalho diz o próprio
/// estado pelo CLI.
pub fn running(s: &Saved, now: i64) -> bool {
    match (s.pid, s.nucleo) {
        // Quem fecha a caixa da análise é o núcleo, com a resposta dela (`sessions::ended`).
        _ if s.espera.is_some() => true,
        (Some(pid), _) => alive(pid, &s.task.id),
        _ if s.task.kind == "pesquisa" => now - s.task.started_at < 30_000,
        (None, Some(core)) if ACTIONS.contains(&s.task.kind.as_str()) => alive(core, "leme"),
        _ if s.task.kind == "analise" => false,
        _ => true,
    }
}

/// Um id curto e único para a tarefa nova: o tipo e o instante em base 36 (`pesquisa:mj9x2k1f`).
pub fn new_id(kind: &str, now: i64) -> String {
    let mut n = now.max(0) as u64;
    let mut digits = Vec::new();
    while n > 0 {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize] as char);
        n /= 36;
    }
    digits.reverse();
    format!("{kind}:{}", digits.into_iter().collect::<String>())
}

/// O resultado em até duas frases, sem outra chamada de modelo: as duas primeiras da «Resposta
/// direta», se o texto tem uma; senão, as do primeiro parágrafo. Pula os avisos entre colchetes do
/// começo e as marcas do markdown. Uma pesquisa que não concluiu começa pelo «Não deu para concluir»,
/// ainda que ele não venha na primeira frase.
pub fn summary(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines
        .iter()
        .position(|l| l.to_lowercase().contains("resposta direta"))
        .map_or(0, |i| i + 1);
    let mut para = String::new();
    for l in &lines[from..] {
        let l = l
            .trim()
            .trim_start_matches(['#', '>', '*', '-', ' '])
            .trim();
        if l.is_empty() || (para.is_empty() && l.starts_with('[')) {
            if para.is_empty() {
                continue;
            }
            break;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(&l.replace("**", ""));
    }
    if let Some(i) = para.find(INCONCLUSIVE) {
        para.drain(..i);
    }
    let mut out = String::new();
    let mut ends = 0;
    let mut chars = para.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|n| n.is_whitespace()) {
            ends += 1;
            if ends == 2 {
                break;
            }
        }
    }
    crate::context::cut(out.trim(), 280)
}

/// O que quem roda escreve entre um passo e outro muda o plano: «Plano:» seguido dos passos em
/// linhas «- …» (só o primeiro vale: um plano não recomeça no meio), «Passo N: …» marca o passo de
/// agora e os de antes como feitos, «Desvio: …» anota no passo de agora o caminho que mudou, e «Sem
/// saída: …» marca a parede nele e passa ao seguinte. Devolve a última frase do que sobra, sem as
/// marcas: a linha ao vivo.
pub fn narrate(plan: &mut Vec<Step>, text: &str) -> String {
    let mut said: Vec<String> = Vec::new();
    let mut listing = false;
    let now = |plan: &Vec<Step>| plan.iter().position(|s| s.state == "agora");
    for raw in text.lines() {
        let l = raw.replace("**", "");
        let l = l.trim().trim_start_matches('#').trim();
        let low = l.to_lowercase();
        if listing {
            if let Some(item) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                if plan.len() < MAX_STEPS {
                    let state = if plan.is_empty() { "agora" } else { "depois" };
                    plan.push(Step {
                        label: crate::context::cut(item.trim().trim_end_matches('.'), 80),
                        state: state.into(),
                        note: None,
                    });
                }
                continue;
            }
            listing = false;
        }
        let rest = |n: usize| l[n..].trim_start_matches([':', ' ', '—', '-']).trim();
        if low.starts_with("plano") && plan.is_empty() {
            listing = true;
        } else if low.starts_with("passo ")
            && let Some((n, tail)) = l[6..].split_once(':')
            && let Ok(n) = n.trim().parse::<usize>()
        {
            for (i, s) in plan.iter_mut().enumerate() {
                if s.state != "falhou" {
                    s.state = match (i + 1).cmp(&n) {
                        std::cmp::Ordering::Less => "feito",
                        std::cmp::Ordering::Equal => "agora",
                        // Voltou a um passo: o que já estava feito continua feito.
                        std::cmp::Ordering::Greater if s.state == "feito" => "feito",
                        std::cmp::Ordering::Greater => "depois",
                    }
                    .into();
                }
            }
            said.push(tail.trim().into());
        } else if low.starts_with("desvio") {
            let why = rest(6);
            if let Some(i) = now(plan) {
                plan[i].note = Some(crate::context::cut(why, 120));
            }
            said.push(why.into());
        } else if low.starts_with("sem saída") {
            let why = rest("sem saída".len());
            if let Some(i) = now(plan) {
                plan[i].state = "falhou".into();
                plan[i].note = Some(crate::context::cut(why, 120));
                if let Some(next) = plan.get_mut(i + 1) {
                    next.state = "agora".into();
                }
            }
            said.push(why.into());
        } else if !l.is_empty() {
            said.push(l.into());
        }
    }
    crate::worker::last_sentence(&said.join(" "))
}

/// O plano de quem terminou. Pronto, o que não falhou ficou feito; sem conclusão, parado ou com
/// falha, o passo onde parou fica falho e os de depois ficam como estavam: nada fica «agora».
pub fn finish(plan: &mut [Step], ready: bool) {
    for s in plan.iter_mut() {
        match s.state.as_str() {
            "falhou" => {}
            "agora" if !ready => s.state = "falhou".into(),
            _ if ready => s.state = "feito".into(),
            _ => {}
        }
    }
}

/// A fonte que uma leitura trouxe, como chip: o arquivo, o PR, o trecho do histórico ou a página. A
/// busca (Grep, Glob) não é fonte: ela acha onde ler. `dirs` são as pastas de quem leu, para o
/// arquivo aparecer pelo caminho dentro do repositório.
pub fn source_of(tool: &str, input: &serde_json::Value, dirs: &[PathBuf]) -> Option<Source> {
    let src = |label: String, kind: &str, note: Option<String>| Source {
        label: crate::context::cut(&label, 60),
        kind: kind.into(),
        note,
    };
    // Fora das pastas conhecidas, as duas últimas partes do caminho: nunca o caminho da máquina.
    let inside = |p: &str| {
        dirs.iter()
            .find_map(|d| Path::new(p).strip_prefix(d).ok())
            .map_or_else(
                || {
                    let parts: Vec<&str> = p.rsplit(['/', '\\']).take(2).collect();
                    parts.into_iter().rev().collect::<Vec<_>>().join("/")
                },
                |r| r.to_string_lossy().replace('\\', "/"),
            )
    };
    let (tool, norm_input) = crate::agy::normalize_tool(tool, input);
    match tool.as_str() {
        "Read" => Some(src(
            inside(norm_input["file_path"].as_str().filter(|s| !s.is_empty())?),
            "arquivo",
            None,
        )),
        "WebFetch" => {
            let url = norm_input["url"].as_str().filter(|s| !s.is_empty())?;
            let host = url.split("://").nth(1)?.split('/').next()?;
            Some(src(host.into(), "web", Some(url.into())))
        }
        "WebSearch" => Some(src(
            format!(
                "busca: {}",
                norm_input["query"].as_str().filter(|s| !s.is_empty())?
            ),
            "web",
            None,
        )),
        "Bash" => {
            let w = crate::history::words(norm_input["command"].as_str()?).ok()?;
            let arg = |flag: &str| {
                w.iter()
                    .position(|x| x == flag)
                    .and_then(|i| w.get(i + 1))
                    .cloned()
            };
            let plain: Vec<&str> = w.iter().skip(2).map(String::as_str).collect();
            match (w.first()?.as_str(), w.get(1).map(String::as_str)) {
                ("gh", Some("pr" | "issue")) => {
                    let repo = arg("-R").or(arg("--repo"))?;
                    let sub = w.get(2)?.as_str();
                    let n = w.get(3).filter(|x| x.parse::<u64>().is_ok());
                    let kind = if w[1] == "issue" { "issue" } else { "pr" };
                    Some(match (sub, n) {
                        (_, Some(n)) => src(
                            format!("{repo}#{n}"),
                            kind,
                            match sub {
                                "diff" => Some("o diff".into()),
                                "checks" => Some("o CI".into()),
                                _ => None,
                            },
                        ),
                        _ => src(format!("PRs de {repo}"), "historico", None),
                    })
                }
                ("gh", Some("run")) => Some(src(
                    format!("CI de {}", arg("-R").or(arg("--repo"))?),
                    "historico",
                    None,
                )),
                ("gh", Some("api")) => {
                    let path = plain.iter().find(|x| x.starts_with("repos/"))?;
                    let parts: Vec<&str> = path.split('/').collect();
                    let repo = format!("{}/{}", parts.get(1)?, parts.get(2)?);
                    let what = parts.get(3).copied().unwrap_or_default();
                    let tail = parts.get(4..).unwrap_or_default().join("/");
                    let tail = tail.split('?').next().unwrap_or_default().to_string();
                    Some(match what {
                        "contents" => src(tail, "arquivo", Some(format!("no GitHub, {repo}"))),
                        "compare" => src(tail, "historico", Some(format!("comparação em {repo}"))),
                        "commits" => src(
                            format!("commit {}", tail.chars().take(7).collect::<String>()),
                            "historico",
                            Some(repo),
                        ),
                        _ => src(repo, "historico", None),
                    })
                }
                ("git", Some("-C")) => {
                    let dir = w.get(2)?;
                    let repo = Path::new(dir)
                        .file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    let sub = w.get(3)?.as_str();
                    let refs: Vec<&str> = w
                        .iter()
                        .skip(4)
                        .map(String::as_str)
                        .filter(|x| !x.starts_with('-'))
                        .collect();
                    match sub {
                        "log" => Some(src(
                            refs.first().map_or("histórico".into(), |r| r.to_string()),
                            "historico",
                            Some(format!("histórico de {repo}")),
                        )),
                        "show" => {
                            let r = refs.first()?;
                            Some(match r.split_once(':') {
                                Some((rev, file)) => {
                                    src(file.into(), "arquivo", Some(format!("na versão {rev}")))
                                }
                                None => src(
                                    format!("commit {}", &r[..r.len().min(7)]),
                                    "historico",
                                    Some(repo),
                                ),
                            })
                        }
                        "diff" | "merge-base" => Some(src(
                            refs.join(" "),
                            "historico",
                            Some(format!("comparação em {repo}")),
                        )),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Acrescenta a fonte, sem repetir o rótulo e até o teto.
pub fn add_source(list: &mut Vec<Source>, s: Source) {
    if list.len() < MAX_LIST && !list.iter().any(|x| x.label == s.label) {
        list.push(s);
    }
}

/// Grava o evento `tarefa` de uma tarefa que acabou, uma vez só (`once`). O evento leva a linha da
/// conversa, o resumo e se usou a web; o log é a verdade.
pub fn record_end(cfg: &Config, c: &Connection, s: &Saved) -> Res<bool> {
    let t = &s.task;
    let verb = match t.state.as_str() {
        "falhou" => "falhou",
        "parado" => "parou",
        OPEN if t.kind == "trabalho" => "terminou em parte",
        OPEN => "terminou sem conclusão",
        _ => "terminou",
    };
    // A ação que deu certo diz o que foi conferido («card criado e conferido: …»).
    let line = match (&t.summary, t.state.as_str()) {
        (Some(s), "pronto") if ACTIONS.contains(&t.kind.as_str()) => s.clone(),
        (_, "pronto") if t.agenda.is_some() => format!("a ordem «{}» achou novidade", t.title),
        // A ordem cortada no limite de gasto diz a causa (`agenda::found_task`).
        (_, OPEN) if t.agenda.is_some() => t.detail.last().cloned().unwrap_or_default(),
        _ if t.kind == "analise" => format!("análise {verb}: {}", t.title),
        // A frase já diz o que houve com a versão e o que dá para fazer.
        (Some(s), _) if t.kind == crate::release::TASK => s.clone(),
        _ => format!("{} {verb}: {}", t.kind, t.title),
    };
    let at = t.ended_at.unwrap_or_else(time::now_ms);
    let payload = json!({"linha": line, "estado": t.state, "resumo": t.summary, "web": s.web,
        "limpa": s.limpa});
    once(cfg, c, "tarefa", &end_ref(s), t.ws.clone(), at, payload)
}

/// A referência do fim: o id da tarefa e, no trabalho que voltou depois de acabar, a volta
/// (`trabalho:x#1`), para o fim seguinte também se gravar. `task_of` tira o id dela.
pub fn end_ref(s: &Saved) -> String {
    match s.voltas {
        0 => s.task.id.clone(),
        n => format!("{}#{n}", s.task.id),
    }
}

/// O id da tarefa na referência de um evento de fim (`end_ref`).
pub fn task_of(reference: &str) -> &str {
    reference.split('#').next().unwrap_or(reference)
}

/// Grava o evento do começo de uma tarefa (o tipo dela, `pesquisa`), uma vez: a conversa põe o
/// bloco vivo dela nesse lugar.
pub fn record_start(cfg: &Config, c: &Connection, s: &Saved, verb: &str) -> Res<bool> {
    let t = &s.task;
    crate::requests::link(c, t.from.as_deref(), &t.id, "trabalho", "");
    let payload = json!({"linha": format!("{verb} «{}»", t.title)});
    once(cfg, c, &t.kind, &t.id, t.ws.clone(), t.started_at, payload)
}

/// Grava o evento `pergunta` do trabalho que parou esperando o operador, uma vez por pergunta (a
/// referência leva quantas respostas ele já teve): a linha da conversa diz o que ele perguntou, e o
/// «abrir» leva à conversa da tarefa, onde se responde.
pub fn record_question(cfg: &Config, c: &Connection, s: &Saved) -> Res<bool> {
    let t = &s.task;
    let question = t
        .summary
        .as_deref()
        .unwrap_or("parou sem dizer o que falta; dá para tentar de novo ou cancelar");
    let payload = json!({"linha": format!("«{}» precisa de você: {question}", t.title),
        "tarefa": t.id});
    let reference = format!("{}#{}", t.id, s.respostas);
    once(
        cfg,
        c,
        "pergunta",
        &reference,
        t.ws.clone(),
        time::now_ms(),
        payload,
    )
}

/// Grava o evento se ainda não há um do mesmo tipo e referência, ainda que dois núcleos (o app e a
/// TUI) o vejam ao mesmo tempo: a conferência e a gravação vão numa transação que pega a escrita no
/// começo.
pub(crate) fn once(
    cfg: &Config,
    c: &Connection,
    kind: &str,
    reference: &str,
    ws: Option<String>,
    at: i64,
    payload: serde_json::Value,
) -> Res<bool> {
    let tx = db::write(c)?;
    let seen: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM event WHERE kind = ?1 AND ref = ?2)",
        params![kind, reference],
        |r| r.get(0),
    )?;
    if seen {
        return Ok(false);
    }
    let e = db::Event {
        id: db::next_id(&tx, "event")?,
        ws,
        at,
        kind: kind.into(),
        ref_: reference.into(),
        payload,
    };
    let mut log = db::Log::new(cfg.data_dir.join("log"));
    log.append(e.at, &e.to_log())?;
    log.sync()?;
    db::insert_event(&tx, &e)?;
    tx.commit()?;
    Ok(true)
}

/// Para uma tarefa pelo id (o botão «parar», o `/parar <id>`, a ferramenta do cérebro): a pesquisa
/// recebe o pedido de parar (`<id>.parar`) e devolve o que tinha; o trabalho para pelo CLI. A ação
/// aprovada não se para no meio.
pub fn stop(cfg: &Config, id: &str) -> Res<String> {
    let missing = || format!("não há a tarefa «{id}»");
    if id.is_empty() || id.contains(['/', '.']) {
        return Err(missing().into());
    }
    let path = path(cfg, id);
    let s = load(&path).map_err(|_| missing())?;
    let t = &s.task;
    if ENDED.contains(&t.state.as_str()) {
        return Ok(format!("«{}» já tinha acabado: {}", t.title, t.state));
    }
    match t.kind.as_str() {
        "pesquisa" => {
            std::fs::write(path.with_extension("parar"), "")?;
            Ok(format!(
                "pedi para a pesquisa «{}» parar: ela devolve o que tinha",
                t.title
            ))
        }
        "trabalho" => crate::agents::stop(cfg, &path),
        // Só este pedido da análise: a conversa dela fica para retomar.
        "analise" => {
            std::fs::write(path.with_extension("parar"), "")?;
            Ok(format!("pedi para a análise «{}» parar", t.title))
        }
        _ => Err(format!("«{}» já está rodando e não se para no meio", t.title).into()),
    }
}

/// O cabeçalho do painel: só o que está rodando ou precisa do operador.
pub fn head<'a>(tasks: impl Iterator<Item = &'a Task>) -> String {
    let (mut run, mut ask) = (0, 0);
    for t in tasks {
        run += usize::from(t.state == "rodando");
        ask += usize::from(t.state == ASKS);
    }
    let parts: Vec<String> = [(run, "rodando"), (ask, ASKS)]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, s)| format!("{n} {s}"))
        .collect();
    if parts.is_empty() {
        "nada rodando".into()
    } else {
        parts.join(" · ")
    }
}

/// Os trabalhos em curso, para o cérebro: a correção de um deles vai a ele, e não a um trabalho novo.
pub fn jobs_line(cfg: &Config) -> String {
    let list: Vec<String> = all(cfg)
        .iter()
        .map(|s| &s.task)
        // O que acabou sem o passo de depois ter vez também: é por aqui que ele sabe que o passo espera.
        .filter(|t| t.kind == "trabalho" && (t.ended_at.is_none() || t.depois.is_some()))
        .map(|t| {
            let later = (t.depois.as_deref())
                .map(|w| format!(", e depois dele, por conta do leme: «{w}»"))
                .unwrap_or_default();
            format!(
                "«{}» ({}, {}{later}) id {}",
                t.title, t.place, t.state, t.id
            )
        })
        .collect();
    match list.is_empty() {
        true => String::new(),
        false => format!(
            "\n[leme · trabalhos em curso: {}. O que o operador corrigir ou acrescentar num deles vai a \
             ele com dizer_ao_trabalho, nunca a um trabalho novo. O passo de depois que ele já fez ou não quer mais sai \
             com dizer_ao_trabalho e depois vazio]",
            list.join("; ")
        ),
    }
}

/// Os outros trabalhos que a mesma mensagem abriu.
pub fn siblings(cfg: &Config, t: &Task) -> Vec<Saved> {
    let mut all = all(cfg);
    all.retain(|o| {
        o.task.kind == "trabalho" && o.task.id != t.id && t.from.is_some() && o.task.from == t.from
    });
    all
}

/// O passo de depois de um trabalho, posto, trocado ou (vazio) tirado pela conversa (`dizer_ao_trabalho`).
/// Só com as palavras do operador; tirar não precisa delas, que nada passa a acontecer.
pub fn later(cfg: &Config, turn: &serde_json::Value, id: &str, words: &str) -> Res<String> {
    let (path, _) = by_id(cfg, id)?;
    let said = crate::actions::messages(turn);
    if !words.is_empty() && !said.iter().any(|m| crate::actions::asked(m, words)) {
        return Err(
            "o passo de depois é do operador: passe em depois as palavras dele, literais".into(),
        );
    }
    let task = load(&path)?.task;
    if task.kind != "trabalho" {
        return Err("só um trabalho tem passo de depois".into());
    }
    // Pronto e ainda com o passo, ele espera os outros da mesma mensagem, e dá para trocar.
    if !words.is_empty() && task.state == "pronto" && task.depois.is_none() {
        return Err("esse trabalho já acabou: faça o passo agora".into());
    }
    let words = crate::actions::plain_text(words)?;
    // O passo é um só para os trabalhos da mesma mensagem: nos outros ele sai.
    for o in siblings(cfg, &task) {
        edit(&self::path(cfg, &o.task.id), |s| {
            s.task.depois = None;
            Ok(())
        })?;
    }
    edit(&path, |s| {
        s.task.depois = Some(words.to_string()).filter(|w| !w.is_empty());
        s.idas_depois = 0;
        s.refazer = false;
        Ok(())
    })?;
    const ONLY: &str =
        "Nada foi ao trabalho: se a mensagem também o corrige, chame de novo sem depois.";
    Ok(match words.is_empty() {
        true => format!("O passo de depois saiu: nada volta sozinho. {ONLY}"),
        false => format!("Guardado: quando ele terminar, o leme volta a isso. {ONLY}"),
    })
}

/// Os detalhes de uma tarefa como a tela os diz: o esforço com o nome das Configurações.
pub fn told_detail(t: &Task) -> Vec<String> {
    t.detail.iter().map(|d| crate::rules::told(d)).collect()
}

/// O que o leme ainda vai começar depois deste trabalho, para quem lê a lista.
fn next_stages(cfg: &Config, t: &Task) -> String {
    let later = crate::contract::load(&path(cfg, &t.id)).map(|c| c.later());
    let names: Vec<String> = later.into_iter().flatten().map(|w| w.label).collect();
    match names.is_empty() {
        true => String::new(),
        false => format!(" · depois: {}", names.join("; ")),
    }
}

/// O que o resultado de um trabalho mostra na lista e no botão, para quem não o vê: o terminal e o chat.
pub fn left(cfg: &Config, s: &Saved) -> Vec<String> {
    let later = next_stages(cfg, &s.task);
    let later = (!later.is_empty()).then(|| later.trim_start_matches(" · ").to_string());
    let missing = (s.task.wanted.iter())
        .filter(|w| w.state == "falhou")
        .map(|w| format!("falta: {}", w.label));
    later
        .into_iter()
        .chain(missing)
        .chain(stage_note(cfg, s))
        .collect()
}

/// As tarefas do `/tarefas` e do `leme tarefas`, como o painel as mostra: as que não acabaram e as
/// que acabaram nas últimas 24 h, na ordem dele, com o cabeçalho. Com `pick` (o id, ou parte do
/// título), o detalhe e o texto de uma.
pub fn lines(cfg: &Config, pick: &str, now: i64) -> Vec<String> {
    let mut list: Vec<Task> = all(cfg)
        .into_iter()
        .map(|s| s.task)
        .filter(|t| t.ended_at.is_none_or(|e| now - e <= SHOWN_MS))
        .collect();
    list.sort_by_key(|t| {
        (
            STATES.iter().position(|s| *s == t.state),
            std::cmp::Reverse(t.started_at),
        )
    });
    if pick.is_empty() {
        let mut out = vec![format!("tarefas do leme · {}", head(list.iter()))];
        out.extend(list.iter().map(|t| {
            format!(
                "{} · {} · {} · {} · {}{}",
                t.state,
                t.title,
                t.place,
                crate::fronts::ago(now - t.started_at),
                t.id,
                next_stages(cfg, t)
            )
        }));
        return out;
    }
    let p = pick.to_lowercase();
    let Some(t) = list
        .iter()
        .find(|t| t.id == pick)
        .or_else(|| list.iter().find(|t| t.title.to_lowercase().contains(&p)))
    else {
        return vec![format!("nenhuma tarefa «{pick}»; /tarefas lista")];
    };
    let mut out = vec![format!(
        "{} · {} · {} · {}",
        t.state, t.title, t.place, t.id
    )];
    out.extend(told_detail(t));
    if let Ok(s) = load(&path(cfg, &t.id)) {
        out.extend(left(cfg, &s));
    }
    out.extend(t.summary.iter().cloned());
    out.push(t.text.clone().unwrap_or_else(|| "sem texto ainda".into()));
    out
}

/// O que uma fonte já mandou ao painel.
#[derive(Default)]
pub struct Seen(HashMap<String, Task>);

impl Seen {
    /// As tarefas novas ou mudadas desde a leitura anterior, e os ids das que sumiram.
    pub fn diff(&mut self, now: Vec<Task>) -> (Vec<Task>, Vec<String>) {
        let ids: std::collections::HashSet<&str> = now.iter().map(|t| t.id.as_str()).collect();
        let mut gone: Vec<String> = self
            .0
            .keys()
            .filter(|k| !ids.contains(k.as_str()))
            .cloned()
            .collect();
        gone.sort();
        for id in &gone {
            self.0.remove(id);
        }
        let mut changed = Vec::new();
        for t in now {
            if self.0.get(&t.id) != Some(&t) {
                self.0.insert(t.id.clone(), t.clone());
                changed.push(t);
            }
        }
        (changed, gone)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn task(id: &str, state: &str) -> Task {
        Task {
            id: id.into(),
            kind: "trabalho".into(),
            title: id.into(),
            state: state.into(),
            place: "loja".into(),
            since: "agora".into(),
            ..Task::default()
        }
    }

    /// A cópia do arquivo é a que um processo recém-aberto herda até o exec.
    #[test]
    fn a_dropped_lock_is_free_even_with_a_copy_of_its_file_open() {
        let cfg = crate::fronts::tests::config("trava-copiada");
        let path = path(&cfg, "trabalho:t");
        let held = try_lock(&path, "vez").unwrap().unwrap();
        let _copy = held.0.try_clone().unwrap();
        drop(held);
        assert!(try_lock(&path, "vez").unwrap().is_some());
    }

    /// O acompanhamento, a resposta do operador e a tela gravam a mesma tarefa ao mesmo tempo: nenhuma
    /// gravação falha (o «No such file or directory» da segunda mensagem) e nenhuma apaga a outra. Os
    /// 8 gravadores são 8 threads com arquivos abertos à parte, como processos diferentes.
    #[test]
    fn many_writers_of_one_task_lose_nothing() {
        let cfg = crate::fronts::tests::config("gravadores");
        let path = path(&cfg, "trabalho:g");
        save(&path, &research("trabalho:g", "pedidos")).unwrap();
        let failed: Vec<String> = std::thread::scope(|sc| {
            let hands: Vec<_> = (0..8)
                .map(|w| {
                    let path = &path;
                    sc.spawn(move || {
                        (0..25)
                            .flat_map(|i| {
                                let job = edit(path, |s| {
                                    s.respostas += 1;
                                    s.task.detail.push(format!("{w}.{i}"));
                                    Ok(())
                                });
                                let said = heard(
                                    path,
                                    &[Told {
                                        at: i,
                                        from: Some(format!("{w}.{i}")),
                                        ..Told::default()
                                    }],
                                );
                                [job.err(), said.err()]
                            })
                            .flatten()
                            .map(|e| e.to_string())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        let end = load(&path).unwrap();
        let talk = told(&path);
        let ns: std::collections::HashSet<u32> = talk.iter().map(|m| m.n).collect();
        assert_eq!(
            (
                failed.len(),
                end.respostas,
                end.task.detail.len(),
                talk.len(),
                ns.len()
            ),
            (0, 200, 200, 200, 200),
            "{:?}",
            failed.first()
        );
        assert!(talk.is_sorted_by_key(|m| m.at), "na ordem em que foi dito");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Só o que mudou vai ao painel; o que sumiu da fonte sai dele.
    #[test]
    fn sends_only_what_changed_and_what_went_away() {
        let mut seen = Seen::default();
        let (new, gone) = seen.diff(vec![task("a", "rodando"), task("b", "pronto")]);
        assert_eq!((new.len(), gone.len()), (2, 0));
        let (new, gone) = seen.diff(vec![task("a", "rodando"), task("b", "pronto")]);
        assert!(new.is_empty() && gone.is_empty());
        let (new, gone) = seen.diff(vec![task("a", ASKS), task("c", "rodando")]);
        assert_eq!(
            new.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(gone, ["b"]);
        let (new, gone) = seen.diff(vec![]);
        assert!(new.is_empty());
        assert_eq!(gone, ["a", "c"]);
    }

    /// Uma pesquisa como o `aprofundar` a grava.
    pub fn research(id: &str, ws: &str) -> Saved {
        Saved {
            task: Task {
                kind: "pesquisa".into(),
                ws: Some(ws.into()),
                ..task(id, "rodando")
            },
            pergunta: Some("por que duplica?".into()),
            ..Saved::default()
        }
    }

    /// Um arquivo gravado antes (o painel de sessões, o agente) se lê com os nomes de agora.
    #[test]
    fn old_files_load_with_the_new_names() {
        let cfg = crate::fronts::tests::config("tarefas-antigas");
        let path = path(&cfg, "agente:1a2b3c4d");
        for (old, new) in [
            ("atenção", ASKS),
            ("esperando", "rodando"),
            ("feito", "pronto"),
            ("cancelado", "parado"),
            ("inativo", "parado"),
            ("falhou", "falhou"),
        ] {
            let s = Saved {
                task: Task {
                    kind: "agente".into(),
                    title: "leme · listar".into(),
                    ..task("agente:1a2b3c4d", old)
                },
                ..Saved::default()
            };
            save(&path, &s).unwrap();
            let back = load(&path).unwrap();
            assert_eq!(back.task.state, new, "{old}");
            assert_eq!(
                (back.task.kind.as_str(), back.task.title.as_str()),
                ("trabalho", "listar")
            );
            assert_eq!(back.cli.as_deref(), Some("1a2b3c4d"));
            assert!(STATES.contains(&back.task.state.as_str()));
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O resumo sai do próprio texto: as duas primeiras frases da «Resposta direta», sem avisos.
    #[test]
    fn summary_takes_two_sentences_of_the_direct_answer() {
        let text = "[opus · 47,6 s · US$ 0,41]\n[passou do teto]\n\n## Resposta direta\n\n\
                    A importação **grava** antes de conferir. A dedup só cobre o webhook. Outra.\n\n\
                    ## O que encontrei\n\nsrc/a.rs:1";
        assert_eq!(
            summary(text),
            "A importação grava antes de conferir. A dedup só cobre o webhook."
        );
        // Sem o título, o primeiro parágrafo; a versão 1.2 não corta a frase.
        assert_eq!(
            summary("[x]\n\nUsa a versão 1.2 do cliente. Nada mais.\n\nDetalhe."),
            "Usa a versão 1.2 do cliente. Nada mais."
        );
        // A que não concluiu diz isso no resumo, com o que faltou e o próximo passo, ainda que a
        // frase venha depois de outra.
        let open = "**Resposta direta**\nO bot lê a release. Não deu para concluir: o merge não está na \
                    cópia local. Próximo passo: ler o PR no GitHub. Certeza média.";
        assert_eq!(
            summary(open),
            "Não deu para concluir: o merge não está na cópia local. Próximo passo: ler o PR no GitHub."
        );
    }

    /// A tarefa fica inteira no arquivo (0600, segredo redigido); o andamento ao lado não é tarefa;
    /// o fim vira um evento só, ainda que lido duas vezes.
    /// O plano nasce da linha «Plano:», o passo de agora anda com «Passo N:», o desvio fica no passo
    /// de agora e o «Sem saída» o marca falho e passa ao seguinte; a linha ao vivo é o resto.
    #[test]
    fn the_plan_follows_the_narration() {
        let mut plan = Vec::new();
        let now = narrate(
            &mut plan,
            "**Plano:**\n- Ler a importação em lote\n- Conferir o PR acme/loja#58\n- Ver o log de \
             ontem\n\nComeço pela importação.",
        );
        assert_eq!(now, "Começo pela importação");
        let states = |p: &[Step]| p.iter().map(|s| s.state.clone()).collect::<Vec<_>>();
        assert_eq!(states(&plan), ["agora", "depois", "depois"]);
        assert_eq!(plan[0].label, "Ler a importação em lote");

        // Um segundo «Plano:» não troca o que o operador já viu.
        narrate(&mut plan, "Plano:\n- outra coisa");
        assert_eq!(plan.len(), 3);

        let now = narrate(&mut plan, "Passo 2: abrindo o acme/loja#58.");
        assert_eq!(now, "abrindo o acme/loja#58");
        assert_eq!(states(&plan), ["feito", "agora", "depois"]);
        narrate(&mut plan, "Desvio: o diff não abriu · leio os commits");
        assert_eq!(
            plan[1].note.as_deref(),
            Some("o diff não abriu · leio os commits")
        );
        narrate(&mut plan, "Sem saída: o PR foi apagado");
        assert_eq!(states(&plan), ["feito", "falhou", "agora"]);

        let mut open = plan.clone();
        finish(&mut plan, true);
        assert_eq!(
            states(&plan),
            ["feito", "falhou", "feito"],
            "o falho fica falho"
        );
        open.push(Step {
            label: "conferir".into(),
            state: "depois".into(),
            note: None,
        });
        finish(&mut open, false);
        assert_eq!(
            states(&open),
            ["feito", "falhou", "falhou", "depois"],
            "sem conclusão: onde parou falha, o resto não foi feito"
        );
        let mut long = Vec::new();
        let items: String = (0..20).map(|i| format!("- passo {i}\n")).collect();
        narrate(&mut long, &format!("Plano:\n{items}"));
        assert_eq!(long.len(), MAX_STEPS, "o plano tem teto");
    }

    /// Cada leitura vira uma fonte com o nome que o operador reconhece; a busca não é fonte, e a
    /// lista não repete nem cresce sem fim.
    #[test]
    fn sources_come_from_what_was_read() {
        let dirs = [PathBuf::from("/src/loja")];
        let of = |tool: &str, input: serde_json::Value| {
            source_of(tool, &input, &dirs).map(|s| (s.label, s.kind))
        };
        let pair = |l: &str, k: &str| Some((l.to_string(), k.to_string()));
        assert_eq!(
            of(
                "Read",
                serde_json::json!({"file_path": "/src/loja/src/importacao.rs"})
            ),
            pair("src/importacao.rs", "arquivo")
        );
        assert_eq!(
            of(
                "Read",
                serde_json::json!({"file_path": "/home/x/outra/docs/a.md"})
            ),
            pair("docs/a.md", "arquivo"),
            "fora das pastas, nunca o caminho da máquina"
        );
        let bash = |c: &str| of("Bash", serde_json::json!({"command": c}));
        assert_eq!(
            bash("gh pr view 58 -R acme/loja --json state"),
            pair("acme/loja#58", "pr")
        );
        assert_eq!(
            bash("gh pr diff 58 -R acme/loja"),
            pair("acme/loja#58", "pr")
        );
        assert_eq!(
            bash("gh run list -R acme/loja"),
            pair("CI de acme/loja", "historico")
        );
        assert_eq!(
            bash("gh api repos/acme/loja/contents/src/frete.rs"),
            pair("src/frete.rs", "arquivo")
        );
        assert_eq!(
            bash("git -C /src/loja show HEAD~1:src/frete.rs"),
            pair("src/frete.rs", "arquivo")
        );
        assert_eq!(
            bash("git -C /src/loja log --oneline -5"),
            pair("histórico", "historico")
        );
        assert_eq!(
            bash("ls; rm -rf x"),
            None,
            "o que o portão recusaria não é fonte"
        );
        assert_eq!(of("Grep", serde_json::json!({"pattern": "frete"})), None);
        assert_eq!(
            of(
                "WebFetch",
                serde_json::json!({"url": "https://docs.exemplo.dev/frete"})
            ),
            pair("docs.exemplo.dev", "web")
        );

        let mut list = Vec::new();
        for i in 0..(MAX_LIST + 5) {
            add_source(
                &mut list,
                source_of(
                    "Read",
                    &serde_json::json!({"file_path": format!("/src/loja/f{i}.rs")}),
                    &dirs,
                )
                .unwrap(),
            );
            add_source(
                &mut list,
                source_of(
                    "Read",
                    &serde_json::json!({"file_path": "/src/loja/f0.rs"}),
                    &dirs,
                )
                .unwrap(),
            );
        }
        assert_eq!(list.len(), MAX_LIST);
        assert_eq!(list.iter().filter(|s| s.label == "f0.rs").count(), 1);
    }

    #[test]
    fn saved_tasks_load_back_and_end_once() {
        let cfg = crate::fronts::tests::config("tarefas");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let id = new_id("pesquisa", 1_765_800_000_000);
        assert!(id.starts_with("pesquisa:") && id.len() > 12, "{id}");
        let mut s = research(&id, "pedidos");
        s.pergunta = Some("o token ghp_abcdefghijklmnopqrstuvwxyz0123456789 vale?".into());
        let path = path(&cfg, &id);
        save(&path, &s).unwrap();
        std::fs::write(path.with_extension("andamento.json"), "{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let back = all(&cfg);
        assert_eq!(back.len(), 1, "o andamento não é tarefa");
        assert!(!back[0].pergunta.as_deref().unwrap().contains("ghp_"));

        s.task.state = "pronto".into();
        s.task.ended_at = Some(time::now_ms());
        s.task.title = "por que duplica?".into();
        s.task.summary = Some("A importação grava antes.".into());
        s.web = true;
        assert!(record_end(&cfg, &c, &s).unwrap());
        assert!(
            !record_end(&cfg, &c, &s).unwrap(),
            "o fim se grava uma vez só"
        );
        let (ws, payload): (String, String) = c
            .query_row(
                "SELECT ws, payload FROM event WHERE kind = 'tarefa' AND ref = ?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(ws, "pedidos");
        let p: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(p["linha"], "pesquisa terminou: por que duplica?");
        assert_eq!(p["resumo"], "A importação grava antes.");
        assert_eq!(p["web"], true);

        // A ação que deu certo diz o que foi conferido; a que falhou, o que era.
        let line = |kind: &str, state: &str| {
            let mut a = research(&format!("{kind}:{state}"), "pedidos");
            a.task.kind = kind.into();
            a.task.state = state.into();
            a.task.title = "Dedup no lote".into();
            a.task.summary = Some("card criado e conferido: #42".into());
            record_end(&cfg, &c, &a).unwrap();
            let p: String = c
                .query_row(
                    "SELECT payload FROM event WHERE ref = ?1",
                    [&a.task.id],
                    |r| r.get(0),
                )
                .unwrap();
            serde_json::from_str::<serde_json::Value>(&p).unwrap()["linha"].clone()
        };
        assert_eq!(line("card", "pronto"), "card criado e conferido: #42");
        assert_eq!(line("card", "falhou"), "card falhou: Dedup no lote");
        assert_eq!(line("trabalho", "parado"), "trabalho parou: Dedup no lote");

        // A pergunta do trabalho: uma vez por pergunta, e de novo depois de uma resposta.
        let mut q = research("trabalho:q", "pedidos");
        q.task.title = "listar".into();
        q.task.summary = Some("Qual pasta eu listo?".into());
        assert!(record_question(&cfg, &c, &q).unwrap());
        assert!(!record_question(&cfg, &c, &q).unwrap());
        q.respostas = 1;
        assert!(record_question(&cfg, &c, &q).unwrap());
        let p: String = c
            .query_row(
                "SELECT payload FROM event WHERE kind = 'pergunta' AND ref = 'trabalho:q#1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let p: serde_json::Value = serde_json::from_str(&p).unwrap();
        assert_eq!(p["linha"], "«listar» precisa de você: Qual pasta eu listo?");
        assert_eq!(p["tarefa"], "trabalho:q");

        // Rodando: vale o processo; sem pid, a pesquisa tem 30 s para começar; a ação vive com o
        // núcleo que a roda; o trabalho diz o estado pelo CLI.
        let now = time::now_ms();
        let mut r = research("pesquisa:x", "pedidos");
        r.task.started_at = now;
        assert!(running(&r, now));
        assert!(!running(&r, now + 31_000));
        r.pid = Some(std::process::id());
        assert!(!running(&r, now), "o pid não roda esta tarefa");
        // A caixa da análise roda enquanto a resposta dela é esperada, sem processo nenhum por ela: quem a
        // fecha é o núcleo.
        r.task.kind = "analise".into();
        r.pid = None;
        assert!(!running(&r, now));
        r.espera = Some(Awaited::default());
        assert!(running(&r, now + 31_000));
        r.espera = None;
        r.task.kind = "trabalho".into();
        r.pid = None;
        assert!(running(&r, now + 31_000));
        r.task.kind = "card".into();
        r.nucleo = Some(std::process::id());
        assert!(
            running(&r, now + 31_000),
            "o núcleo deste teste roda a ação"
        );
        r.nucleo = Some(u32::MAX);
        assert!(!running(&r, now), "o núcleo da ação fechou");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
