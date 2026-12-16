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
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// O painel mostra as tarefas terminadas há menos que isso.
pub const SHOWN_MS: i64 = 24 * 60 * 60_000;
/// Como a pesquisa diz que não concluiu (`research::prompt`).
pub const INCONCLUSIVE: &str = "Não deu para concluir";
/// Os estados de quem acabou.
pub const ENDED: [&str; 3] = ["pronto", "falhou", "parado"];
/// O trabalho parou esperando o operador: uma pergunta, uma decisão ou um pedido de permissão.
pub const ASKS: &str = "precisa de você";

/// Os estados do painel, na ordem em que aparecem: o que pede o operador primeiro. São os que mudam
/// o que ele faz: responder, abrir o resultado, esperar, ver o erro, ou nada.
pub const STATES: [&str; 5] = [ASKS, "pronto", "rodando", "falhou", "parado"];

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
    /// `há 12 min`, desde o começo.
    pub since: String,
    /// A linha ao vivo de quem está rodando.
    pub progress: Option<String>,
    /// O resultado em até duas linhas, à vista sem abrir.
    pub summary: Option<String>,
    /// O que o clique mostra antes do texto: a pasta, o modelo, o custo.
    pub detail: Vec<String>,
    /// O texto longo que o clique mostra: a última mensagem, a resposta.
    pub text: Option<String>,
    /// A linha que «abrir» (ou «responder») manda ao núcleo, como se o operador a digitasse; sem
    /// ela, não há o botão.
    pub open: Option<String>,
    /// A linha que «parar» manda ao núcleo; sem ela, não há o botão.
    #[serde(default)]
    pub stop: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respondido: Option<i64>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub fn dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("tarefas")
}

/// O arquivo de uma tarefa: `tarefas/<id>.json`.
pub fn path(cfg: &Config, id: &str) -> PathBuf {
    dir(cfg).join(format!("{id}.json"))
}

/// Grava inteira, ao lado e renomeando, para quem lê nunca pegar meio arquivo; 0600 numa pasta 0700.
/// Pergunta, resumo e texto vão redigidos.
pub fn save(path: &Path, s: &Saved) -> Res<()> {
    if let Some(d) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d)?;
    }
    let mut s = s.clone();
    let red = |t: &mut Option<String>| {
        if let Some(x) = t.as_mut() {
            *x = redact::redact(x).into_owned();
        }
    };
    red(&mut s.pergunta);
    red(&mut s.task.summary);
    red(&mut s.task.text);
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(serde_json::to_string(&s)?.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Lê a tarefa, com os nomes de antes trocados pelos de agora: os estados do painel de sessões
/// (`atenção`, `esperando`, `feito`, `cancelado`, `inativo`) e o `agente`, que virou `trabalho`.
pub fn load(path: &Path) -> Res<Saved> {
    let mut s: Saved = serde_json::from_str(&std::fs::read_to_string(path)?)?;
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
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && !is_aside(p))
        .filter_map(|p| load(&p).ok())
        .collect()
}

/// O andamento ao lado da tarefa (`<id>.andamento.json`) não é tarefa.
fn is_aside(p: &Path) -> bool {
    p.file_stem()
        .and_then(|s| Path::new(s).extension())
        .is_some_and(|e| e == "andamento")
}

/// O processo `pid` está vivo (não zumbi) e tem `word` na linha de comando: o id da tarefa, para um
/// pid reaproveitado não valer.
pub fn alive(pid: u32, word: &str) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| !c.is_empty() && String::from_utf8_lossy(&c).contains(word))
}

/// A tarefa que diz rodar ainda roda: o processo dela está vivo. A pesquisa que ainda não gravou o
/// pid teve 30 s para começar; a ação aprovada vive com o núcleo que a roda; o trabalho diz o próprio
/// estado pelo CLI.
pub fn running(s: &Saved, now: i64) -> bool {
    match (s.pid, s.nucleo) {
        (Some(pid), _) => alive(pid, &s.task.id),
        _ if s.task.kind == "pesquisa" => now - s.task.started_at < 30_000,
        (None, Some(core)) if ACTIONS.contains(&s.task.kind.as_str()) => alive(core, "leme"),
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

/// Grava o evento `tarefa` de uma tarefa que acabou, uma vez só (`once`). O evento leva a linha da
/// conversa, o resumo e se usou a web; o log é a verdade.
pub fn record_end(cfg: &Config, c: &Connection, s: &Saved) -> Res<bool> {
    let t = &s.task;
    let verb = match t.state.as_str() {
        "falhou" => "falhou",
        "parado" => "parou",
        _ => "terminou",
    };
    // A ação que deu certo diz o que foi conferido («card criado e conferido: …»).
    let line = match (&t.summary, t.state.as_str()) {
        (Some(s), "pronto") if ACTIONS.contains(&t.kind.as_str()) => s.clone(),
        _ => format!("{} {verb}: {}", t.kind, t.title),
    };
    let at = t.ended_at.unwrap_or_else(time::now_ms);
    let payload = json!({"linha": line, "estado": t.state, "resumo": t.summary, "web": s.web});
    once(cfg, c, "tarefa", &t.id, t.ws.clone(), at, payload)
}

/// Grava o evento `pergunta` do trabalho que parou esperando o operador, uma vez por pergunta (a
/// referência leva quantas respostas ele já teve): a linha da conversa diz o que ele perguntou, e o
/// «abrir» leva à conversa da tarefa, onde se responde.
pub fn record_question(cfg: &Config, c: &Connection, s: &Saved) -> Res<bool> {
    let t = &s.task;
    let question = t.summary.as_deref().unwrap_or("quer saber como seguir");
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
fn once(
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
                "{} · {} · {} · {} · {}",
                t.state,
                t.title,
                t.place,
                crate::fronts::ago(now - t.started_at),
                t.id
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
    out.extend(t.detail.iter().cloned());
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
        let open = "**Resposta direta**\nO bot lê a rcb. Não deu para concluir: o merge não está na \
                    cópia local. Próximo passo: ler o PR no GitHub. Certeza média.";
        assert_eq!(
            summary(open),
            "Não deu para concluir: o merge não está na cópia local. Próximo passo: ler o PR no GitHub."
        );
    }

    /// A tarefa fica inteira no arquivo (0600, segredo redigido); o andamento ao lado não é tarefa;
    /// o fim vira um evento só, ainda que lido duas vezes.
    #[test]
    fn saved_tasks_load_back_and_end_once() {
        use std::os::unix::fs::PermissionsExt;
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
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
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
