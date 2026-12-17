//! Propostas e o que o núcleo garante nelas (`.claude/rules/seguranca.md`): nada fora de um pedido,
//! turno contaminado, cartão + Enter para o que atinge outras pessoas, pré-condições conferidas de
//! novo na hora de executar e o log de ações só de acréscimo.

use crate::config::Config;
use crate::{Res, db, time};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Um turno aberto há mais que isso é de um núcleo que caiu: não vale como pedido.
const TURN_MAX_MS: i64 = 15 * 60_000;

/// T0 (descobrir: memória, ler Slack) roda direto e não vira proposta.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Tier {
    T1,
    T2,
    T3,
}

/// O nível de cada tipo de proposta; um tipo desconhecido vale o mais alto.
pub fn tier(kind: &str) -> Tier {
    match kind {
        "trabalho" => Tier::T1,
        "envio" | "card" => Tier::T2,
        _ => Tier::T3,
    }
}

/// Precisa do Enter do operador? T2 e acima sempre; T1 também se o turno trouxe texto de terceiros
/// ou se a ideia foi do leme (o operador não pediu a ação com as palavras dele neste turno).
pub fn needs_enter(t: Tier, contaminated: bool, asked: bool) -> bool {
    t >= Tier::T2 || (t >= Tier::T1 && (contaminated || !asked))
}

/// O operador pediu a ação neste turno: as palavras que o cérebro cita (`ordem`) estão na mensagem
/// dele, sem contar maiúsculas, espaços e as aspas e a pontuação nas pontas. Uma citação curta demais
/// («sim», «ok») não conta: a ideia vira cartão e o Enter confirma.
pub fn asked(message: &str, quote: &str) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let quote = norm(quote.trim_matches(|c: char| !c.is_alphanumeric()));
    quote.chars().count() >= 8 && norm(message).contains(&quote)
}

/// As palavras de um «sim» do operador: a mensagem que só tem estas (até 4) aceita a oferta que o
/// leme fez no turno anterior.
const YES: &[&str] = &[
    "sim", "pode", "manda", "vai", "faz", "faça", "faca", "ok", "beleza", "bora", "ser", "ver",
    "fazer", "mandar", "isso", "lá", "la", "fechado", "claro", "por", "favor", "s",
];

/// O operador aceitou a oferta do leme: a mensagem dele, inteira, é um «sim» («pode», «manda», «sim,
/// pode»), e o cérebro a cita em `ordem`. Vale só para começar um trabalho (T1): o que atinge outras
/// pessoas continua com o Enter e o nome digitado.
pub fn agreed(message: &str, quote: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let said = words(message);
    (1..=4).contains(&said.len())
        && said.iter().all(|w| YES.contains(&w.as_str()))
        && words(quote) == said
}

/// O arquivo do turno aberto, como o `leme mcp` o acha: o núcleo põe o caminho em `LEME_TURNO` no
/// ambiente do cérebro (`turn_file`), e o `leme mcp` que o cérebro sobe o herda (o Claude Code passa
/// o ambiente aos servidores MCP). Sem a variável, um por processo. Um `leme mcp` de fora (o de uma
/// sessão do Claude Code) não acha turno nenhum.
pub fn turn_path(cfg: &Config) -> PathBuf {
    std::env::var_os("LEME_TURNO").map_or_else(
        || {
            cfg.data_dir
                .join("run")
                .join(format!("turno-{}.json", std::process::id()))
        },
        PathBuf::from,
    )
}

/// O turno de uma frente neste núcleo. Um por núcleo e frente: o app e a TUI abertos juntos sobem
/// dois núcleos, e cada núcleo roda turnos de frentes diferentes ao mesmo tempo; nenhum abre,
/// contamina nem fecha o turno de outro.
pub fn turn_file(cfg: &Config, ws: &str) -> PathBuf {
    cfg.data_dir
        .join("run")
        .join(format!("turno-{}-{ws}.json", std::process::id()))
}

/// O andamento do trabalhador que está rodando no turno (`worker::run` o grava, a conversa o mostra
/// na linha dos passos): o modelo, desde quando e as ferramentas que ele já pediu.
pub fn progress_path(cfg: &Config) -> PathBuf {
    turn_path(cfg).with_extension("andamento.json")
}

/// O andamento do turno no arquivo `turn` (`turn_file`).
pub fn progress_at(turn: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(turn.with_extension("andamento.json")).ok()?).ok()
}

/// Abre o turno do processo (o dos testes que propõem sem cérebro).
#[cfg(test)]
pub fn open_turn(cfg: &Config, ws: &str, message: &str) -> Res<()> {
    open_at(&turn_path(cfg), ws, message)
}

/// O núcleo abre o turno da frente (`turn_file`) antes de mandar a mensagem do operador ao cérebro;
/// a mensagem fica no turno para o núcleo conferir se uma ação foi pedida por ela (`asked`).
pub fn open_at(path: &Path, ws: &str, message: &str) -> Res<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path.with_extension("andamento.json"));
    let _ = std::fs::remove_file(path.with_extension(READS));
    let t = json!({"ws": ws, "at": time::now_ms(), "contaminado": false, "pedido": message,
        "nucleo": std::process::id()});
    std::fs::write(path, t.to_string())?;
    Ok(())
}

/// O turno aberto e recente, se houver.
pub fn turn(cfg: &Config) -> Option<Value> {
    read_at(&turn_path(cfg))
}

/// O turno do arquivo dado, se estiver aberto e for recente.
pub fn read_at(path: &Path) -> Option<Value> {
    let t: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let at = t["at"].as_i64()?;
    (time::now_ms() - at < TURN_MAX_MS).then_some(t)
}

/// Nada fora de um pedido: o turno aberto pelo operador, ou a recusa.
pub fn require_turn(cfg: &Config) -> Res<Value> {
    turn(cfg).ok_or_else(|| "nada fora de um pedido: não há turno aberto pelo operador".into())
}

/// Fecha o turno do processo e devolve como ele terminou (com `contaminado`).
#[cfg(test)]
pub fn close_turn(cfg: &Config) -> Option<Value> {
    close_at(&turn_path(cfg))
}

/// Fecha o turno do arquivo dado (`turn_file`).
pub fn close_at(path: &Path) -> Option<Value> {
    let t = read_at(path);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("andamento.json"));
    let _ = std::fs::remove_file(path.with_extension(READS));
    t
}

/// Ao lado do turno, as leituras do cérebro nele (uma linha por ferramenta). Fica num arquivo à
/// parte, só de acréscimo, porque o núcleo grava enquanto o `leme mcp` pode estar gravando o turno.
const READS: &str = "leituras";

/// O cérebro pediu uma ferramenta de leitura do código (Read, Grep, Glob, Bash): o núcleo anota no
/// turno do arquivo `turn` (`turn_file`), para o `propor_card` saber se ele olhou antes.
pub fn note_read(turn: &Path, tool: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(turn.with_extension(READS))
    {
        let _ = writeln!(f, "{tool}");
    }
}

/// Quantas leituras de código o cérebro fez no turno aberto.
pub fn reads(cfg: &Config) -> usize {
    std::fs::read_to_string(turn_path(cfg).with_extension(READS))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

/// Entrou texto de terceiros no turno.
pub fn contaminate(cfg: &Config) -> Res<()> {
    contaminate_at(&turn_path(cfg))
}

/// Marca contaminado o turno do arquivo `path` (`turn_file`).
pub fn contaminate_at(path: &Path) -> Res<()> {
    if let Some(mut t) = read_at(path) {
        t["contaminado"] = true.into();
        std::fs::write(path, t.to_string())?;
    }
    Ok(())
}

/// O núcleo trocou o processo do cérebro para o modelo forte (`brain::Brain::turn`): o turno do
/// arquivo `path` ganha `forte` (`true`, ou o motivo da recusa do CLI), que a ferramenta
/// `pensar_fundo` espera para voltar ao modelo.
pub fn think_at(path: &Path, refused: Option<&str>) -> Res<()> {
    if let Some(mut t) = read_at(path) {
        t["forte"] = refused.map_or(json!(true), |e| json!(e));
        std::fs::write(path, t.to_string())?;
    }
    Ok(())
}

/// O passo de um trabalhador no turno (`aprofundar`): vai para o turno aberto, que a conversa lê ao
/// fechar, e para o log do mês, à parte do registro do turno.
pub fn record_step(cfg: &Config, step: &Value) -> Res<()> {
    push_turn(cfg, "passos", step)?;
    let mut log = db::Log::new(cfg.data_dir.join("log"));
    let at = step["at"].as_i64().unwrap_or_else(time::now_ms);
    log.append(at, &step.to_string())?;
    log.sync()
}

/// Acrescenta `v` à lista `key` do turno aberto (os `passos`, os `guardados`), que a conversa lê ao
/// fechar o turno. Sem turno aberto, nada.
pub fn push_turn(cfg: &Config, key: &str, v: &Value) -> Res<()> {
    push_at(&turn_path(cfg), key, v)
}

/// O mesmo, no turno do arquivo `path` (`turn_file`): o núcleo põe nele as imagens do operador antes
/// de mandar a mensagem ao cérebro.
pub fn push_at(path: &Path, key: &str, v: &Value) -> Res<()> {
    if let Some(mut t) = read_at(path) {
        match t[key].as_array_mut() {
            Some(a) => a.push(v.clone()),
            None => t[key] = json!([v]),
        }
        std::fs::write(path, t.to_string())?;
    }
    Ok(())
}

/// `log/acoes.jsonl`: o que foi proposto, decidido e feito; só acréscimo, 0600.
fn log_action(cfg: &Config, v: Value) -> Res<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(cfg.data_dir.join("log").join("acoes.jsonl"))?;
    writeln!(f, "{v}")?;
    f.sync_all()?;
    Ok(())
}

pub fn hash(args: &Value) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    args.to_string().hash(&mut h);
    format!("{:016x}", h.finish())
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: i64,
    /// A frente do turno em que ela nasceu.
    pub ws: String,
    pub kind: String,
    pub args: Value,
    pub args_hash: String,
    pub rationale: String,
    pub contaminated: bool,
    /// O operador pediu a ação com as palavras dele no turno em que ela nasceu.
    pub asked: bool,
    pub status: String,
}

/// Grava uma proposta pendente. Recusa se não há turno aberto pelo operador. `asked`: o operador pediu
/// a ação com as palavras dele neste turno.
pub fn propose(
    c: &Connection,
    cfg: &Config,
    kind: &str,
    args: &Value,
    rationale: &str,
    asked: bool,
) -> Res<i64> {
    let t = require_turn(cfg)?;
    let contaminated = t["contaminado"] == true;
    let ws = t["ws"].as_str().unwrap_or_default();
    let pre = json!({"contaminado": contaminated, "turno": t["at"], "pedido": asked});
    let tx = db::write(c)?;
    let id = db::next_id(&tx, "proposal")?;
    tx.execute(
        "INSERT INTO proposal(id, ws, kind, args, args_hash, rationale, preconditions) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![id, ws, kind, args.to_string(), hash(args), rationale, pre.to_string()],
    )?;
    tx.commit()?;
    log_action(
        cfg,
        json!({"t": "proposta", "id": id, "at": time::now_ms(), "ws": ws, "kind": kind,
        "args": args, "motivo": rationale, "contaminado": contaminated}),
    )?;
    Ok(id)
}

pub fn get(c: &Connection, id: i64) -> Res<Proposal> {
    c.query_row(
        "SELECT id, kind, args, args_hash, coalesce(rationale, ''), coalesce(preconditions, '{}'), status,
                coalesce(ws, '')
         FROM proposal WHERE id = ?1",
        [id],
        |r| {
            let pre: Value = serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default();
            Ok(Proposal {
                id: r.get(0)?,
                ws: r.get(7)?,
                kind: r.get(1)?,
                args: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                args_hash: r.get(3)?,
                rationale: r.get(4)?,
                contaminated: pre["contaminado"] == true,
                asked: pre["pedido"] != false,
                status: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| format!("não há a proposta {id}").into())
}

/// As propostas pendentes da frente com id maior que `after`: as do turno que acabou, sem as de um
/// turno de outra frente que rodou ao mesmo tempo.
pub fn pending_after(c: &Connection, after: i64, ws: &str) -> Res<Vec<i64>> {
    let ids = c
        .prepare(
            "SELECT id FROM proposal WHERE status = 'pendente' AND id > ?1 AND ws = ?2 ORDER BY id",
        )?
        .query_map(params![after, ws], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

pub fn last_id(c: &Connection) -> Res<i64> {
    Ok(
        c.query_row("SELECT coalesce(max(id), 0) FROM proposal", [], |r| {
            r.get(0)
        })?,
    )
}

/// `aprovada`, `recusada` ou `expirada`; só de uma pendente.
pub fn decide(c: &Connection, cfg: &Config, id: i64, status: &str) -> Res<()> {
    let n = c.execute(
        "UPDATE proposal SET status = ?2, decided_at = ?3 WHERE id = ?1 AND status = 'pendente'",
        params![id, status, time::now_ms()],
    )?;
    if n == 0 {
        return Err(format!("a proposta {id} não está pendente").into());
    }
    log_action(
        cfg,
        json!({"t": "decisao", "id": id, "at": time::now_ms(), "status": status}),
    )
}

/// O nome que o operador digita para aprovar um T3 (`alvo`); `None` abaixo de T3.
pub fn confirm(p: &Proposal) -> Option<&str> {
    (tier(&p.kind) == Tier::T3).then(|| p.args["alvo"].as_str().unwrap_or("?"))
}

/// Aprova: um T3 só com o nome do alvo digitado, igual (`.claude/rules/seguranca.md`).
pub fn approve(c: &Connection, cfg: &Config, id: i64, typed: Option<&str>) -> Res<()> {
    let p = get(c, id)?;
    if let Some(name) = confirm(&p)
        && typed.map(str::trim) != Some(name)
    {
        return Err(format!("para aprovar, digite o nome do alvo: {name}").into());
    }
    decide(c, cfg, id, "aprovada")
}

/// O operador editou o texto: a proposta continua pendente e pede o Enter de novo. Um T3 não se
/// edita: o texto dele é só a descrição do alvo.
pub fn edit_text(c: &Connection, cfg: &Config, id: i64, text: &str) -> Res<()> {
    edit(c, cfg, id, |a| a["texto"] = text.into())
}

/// Troca os argumentos de uma pendente (o texto, o quadro de um card): ela continua pendente e pede
/// o Enter de novo, e a troca vai para o log de ações.
pub fn edit(c: &Connection, cfg: &Config, id: i64, change: impl FnOnce(&mut Value)) -> Res<()> {
    let mut p = get(c, id)?;
    if confirm(&p).is_some() {
        return Err("um T3 não se edita: recuse e peça outro".into());
    }
    change(&mut p.args);
    c.execute(
        "UPDATE proposal SET args = ?2, args_hash = ?3 WHERE id = ?1 AND status = 'pendente'",
        params![id, p.args.to_string(), hash(&p.args)],
    )?;
    log_action(
        cfg,
        json!({"t": "edicao", "id": id, "at": time::now_ms(), "args": p.args}),
    )
}

/// Executa uma aprovada: confere de novo as pré-condições (aprovada e com os argumentos que o
/// operador viu) e grava `feita` ou `falhou` com o resultado.
pub fn execute(
    c: &Connection,
    cfg: &Config,
    id: i64,
    run: impl FnOnce(&Proposal) -> Res<String>,
) -> Res<String> {
    let p = get(c, id)?;
    if p.status != "aprovada" {
        return Err(format!("a proposta {id} está {}, não aprovada", p.status).into());
    }
    if hash(&p.args) != p.args_hash {
        return Err(format!("os argumentos da proposta {id} mudaram depois da aprovação").into());
    }
    let (status, result) = match run(&p) {
        Ok(r) => ("feita", r),
        Err(e) => ("falhou", e.to_string()),
    };
    c.execute(
        "UPDATE proposal SET status = ?2, result = ?3 WHERE id = ?1",
        params![id, status, result],
    )?;
    log_action(
        cfg,
        json!({"t": "resultado", "id": id, "at": time::now_ms(), "status": status, "resultado": result}),
    )?;
    if status == "feita" {
        Ok(result)
    } else {
        Err(result.into())
    }
}

/// O nome do tipo de proposta, para pessoas.
pub fn title(kind: &str) -> &str {
    match kind {
        "envio" => "envio no Slack",
        "trabalho" => "trabalho num repositório",
        "card" => "card novo",
        "merge" => "merge de PR",
        k => k,
    }
}

/// O destino: o canal e, se for resposta, o fio; o nome e o repositório do trabalho.
pub fn target(p: &Proposal) -> String {
    if p.kind == "trabalho" {
        let s = |k: &str| p.args[k].as_str().unwrap_or("?");
        return format!("{} · {}", s("nome"), s("repo"));
    }
    if p.kind == "card" {
        return p.args["destino"].as_str().unwrap_or("?").to_string();
    }
    if p.kind == "merge" {
        let sha = p.args["sha"].as_str().unwrap_or("?");
        return format!(
            "{} · head {}",
            confirm(p).unwrap_or("?"),
            &sha[..sha.len().min(7)]
        );
    }
    crate::slack::place(&p.args)
}

/// O que o cartão só mostra se pedirem: os ids do canal e do fio que o nome tirou da linha.
pub fn detail(p: &Proposal) -> Option<String> {
    (p.kind == "envio")
        .then(|| crate::slack::ids(&p.args))
        .flatten()
}

/// O cartão da proposta, como a REPL mostra.
pub fn card_lines(p: &Proposal) -> Vec<String> {
    let t = tier(&p.kind);
    let mut out = vec![
        format!("proposta {} · {} · {t:?}", p.id, title(&p.kind)),
        format!("  para: {}", target(p)),
    ];
    for l in p.args["texto"].as_str().unwrap_or_default().lines() {
        out.push(format!("  │ {l}"));
    }
    if !p.rationale.is_empty() {
        out.push(format!("  por quê: {}", p.rationale));
    }
    if p.contaminated {
        out.push("  ⚠ turno contaminado: entrou texto de terceiros neste turno".into());
    }
    out.push(if !needs_enter(t, p.contaminated, p.asked) {
        "roda direto".into()
    } else if p.kind == "trabalho" {
        "Enter começa · x recusa · e edita".into()
    } else if let Some(name) = confirm(p) {
        format!("digite {name} e Enter para aprovar · x recusa")
    } else if p.kind == "card" {
        "Enter cria · x recusa · e edita · q <quadro> troca o quadro".into()
    } else {
        "Enter envia · x recusa · e edita".into()
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    /// As palavras que o cérebro cita como ordem têm de estar na mensagem do operador.
    #[test]
    fn asked_needs_the_operators_own_words() {
        let msg = "Sobe um agente   na loja pra corrigir a dedup, por favor";
        assert!(asked(msg, "sobe um agente na loja"));
        assert!(asked(msg, "«Sobe um agente na loja pra corrigir a dedup»"));
        assert!(asked(msg, "corrigir a dedup."));
        assert!(
            !asked(msg, "sobe um agente no fretes"),
            "não está na mensagem"
        );
        assert!(!asked(msg, "sobe"), "curta demais");
        assert!(!asked("sim", "sim"), "curta demais");
        assert!(!asked(msg, ""));
    }

    #[test]
    fn proposals_need_a_turn_and_keep_what_was_approved() {
        let cfg = config("actions");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let args = json!({"canal": "C1", "texto": "bom dia"});
        let err = propose(&c, &cfg, "envio", &args, "x", true)
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("nada fora de um pedido"), "{err}");

        open_turn(&cfg, "pedidos", "avisa o time").unwrap();
        contaminate(&cfg).unwrap();
        let id = propose(&c, &cfg, "envio", &args, "avisar o time", true).unwrap();
        assert_eq!(close_turn(&cfg).unwrap()["contaminado"], true);
        assert!(turn(&cfg).is_none());
        let p = get(&c, id).unwrap();
        assert!(p.contaminated && p.status == "pendente");
        let card = card_lines(&p);
        assert_eq!(card[0], "proposta 1 · envio no Slack · T2");
        assert!(card.contains(&"  │ bom dia".to_string()));
        assert!(card.iter().any(|l| l.contains("turno contaminado")));
        assert_eq!(card.last().unwrap(), "Enter envia · x recusa · e edita");

        // Editou: pede de novo; aprovada, executa com o texto editado.
        edit_text(&c, &cfg, id, "bom dia, time").unwrap();
        decide(&c, &cfg, id, "aprovada").unwrap();
        let sent = execute(&c, &cfg, id, |p| {
            Ok(p.args["texto"].as_str().unwrap().to_string())
        })
        .unwrap();
        assert_eq!(sent, "bom dia, time");
        assert!(
            execute(&c, &cfg, id, |_| Ok(String::new())).is_err(),
            "feita não roda de novo"
        );

        // Argumentos trocados depois da aprovação não rodam.
        open_turn(&cfg, "pedidos", "avisa o time").unwrap();
        let id = propose(&c, &cfg, "envio", &args, "", true).unwrap();
        decide(&c, &cfg, id, "aprovada").unwrap();
        c.execute(
            "UPDATE proposal SET args = '{\"canal\":\"C9\",\"texto\":\"outro\"}' WHERE id = ?1",
            [id],
        )
        .unwrap();
        let err = execute(&c, &cfg, id, |_| Ok(String::new()))
            .unwrap_err()
            .to_string();
        assert!(err.contains("mudaram"), "{err}");

        // T1 roda direto só pedido pelo operador e com o turno limpo; T2 pede o Enter sempre.
        assert!(
            needs_enter(Tier::T1, true, true)
                && !needs_enter(Tier::T1, false, true)
                && needs_enter(Tier::T1, false, false)
                && needs_enter(Tier::T2, false, true)
        );
        assert_eq!(tier("trabalho"), Tier::T1);
        assert_eq!(tier("desconhecida"), Tier::T3);
        // O «sim» à oferta do turno anterior: a mensagem inteira, citada; nada além dele.
        assert!(agreed("pode", "pode") && agreed("Sim, pode!", "sim pode"));
        assert!(agreed("manda ver", "manda ver"));
        assert!(!agreed("pode", "") && !agreed("não pode", "pode"));
        assert!(!agreed("pode tirar o card da fila", "pode"));
        assert!(!agreed("sim", "pode") && !asked("pode", "pode"));
        let log = std::fs::read_to_string(cfg.data_dir.join("log/acoes.jsonl")).unwrap();
        let kinds: Vec<String> = log
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).unwrap()["t"]
                    .as_str()
                    .unwrap()
                    .into()
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "proposta",
                "edicao",
                "decisao",
                "resultado",
                "proposta",
                "decisao"
            ]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
