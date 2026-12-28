//! A memória à vista: a tela «Memória» do app (as frentes com o cartão, os fatos com o selo, as
//! entidades e a busca), o «não vale mais» e as lembranças que pesaram em cada resposta (o «lembrou
//! N» do pensamento). Sem modelo: o banco, os cartões e os selos de `check`.

use crate::config::Config;
use crate::fronts::{self, slug};
use crate::time::{self, DAY_MS};
use crate::{Res, actions, check, db, recall};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

/// No máximo tantos fatos e entidades por lista; o resto se acha pela busca.
const LIST: usize = 50;
/// Os trechos que a busca traz.
const EXCERPTS: usize = 10;
/// As lembranças guardadas por turno: três consultas cheias à memória e os fatos do fim da mensagem.
const USED_MAX: usize = 40;
/// Um selo guardado vale um dia (`docs/desenho.md`, «Conferir antes de afirmar»).
const SEAL_TTL: i64 = DAY_MS;
/// Os fatos conferidos de uma vez, a cada vez que a tela abre: cada conferência é um `gh`.
const SEAL_BATCH: usize = 16;
/// O cartão maior que isso não se grava: o cérebro lê só os primeiros ~6 mil caracteres.
const CARD_MAX: usize = 20_000;

/// Uma lembrança: um fato (pelo id) ou um trecho (a rodada, pelo id dela).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Memo {
    /// `fato` ou `trecho`.
    pub kind: String,
    pub id: String,
}

/// O que a tela de memória mostra (`Out::Memory`). Estado, como as configurações: não se grava em
/// `tela.jsonl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Memory {
    /// A busca desta lista; vazia, as listas inteiras (até o teto).
    pub query: String,
    /// São as lembranças de uma resposta (o «lembrou N»), na ordem do turno.
    pub turn: bool,
    pub fronts: Vec<FrontCard>,
    pub facts: Vec<FactRow>,
    /// Quantos fatos a lista teria sem o teto.
    pub facts_total: u32,
    pub entities: Vec<EntityRow>,
    pub entities_total: u32,
    /// Os trechos de conversa e de trabalho que a busca achou.
    pub excerpts: Vec<Excerpt>,
    /// O aviso da última troca (o cartão que mudou fora da tela).
    pub note: Option<String>,
}

/// Uma frente e o cartão dela, para ler e editar.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct FrontCard {
    pub id: String,
    pub name: String,
    pub state: String,
    /// A última atividade: «há 2 d».
    pub ago: String,
    /// O cartão como está no arquivo agora; vazio, a frente ainda não tem.
    pub card: String,
}

/// Um fato, com a data, a fonte, o selo e se ainda vale.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct FactRow {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    pub kind: String,
    pub text: String,
    /// Desde quando vale (dd/mm/aaaa).
    pub date: String,
    /// De quem veio, em palavras: «GitHub», «você».
    pub origin: String,
    /// A fonte: o PR (`acme/loja#12`) ou a citação.
    pub source: Option<String>,
    /// O endereço da fonte, quando ela é um link.
    pub link: Option<String>,
    pub seal: Option<String>,
    /// Quando o selo foi conferido.
    pub checked: Option<String>,
    /// Desde quando não vale mais; sem data, vale.
    pub gone: Option<String>,
    /// Quem disse «não vale mais» foi o operador: dá para voltar.
    pub back: bool,
}

/// Uma entidade: a chave, quantas vezes apareceu, quando por último e quantos fatos ela tem.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct EntityRow {
    pub id: String,
    pub kind: String,
    pub uses: u32,
    pub last: String,
    pub facts: u32,
}

/// Um trecho lembrado: o pedido e a resposta de uma rodada, da conversa ou de um trabalho.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Excerpt {
    pub id: String,
    pub date: String,
    pub repo: String,
    pub origin: String,
    pub text: String,
    pub gone: Option<String>,
}

/// O que a tela pede: a busca (vazia, as listas) ou as lembranças de uma resposta.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ask {
    pub query: String,
    pub refs: Option<Vec<Memo>>,
}

/// `dd/mm/aaaa`, como a tela mostra as datas.
fn day(ms: i64, tz: i64) -> String {
    let d = time::date(ms, tz);
    format!("{}/{}/{}", &d[8..10], &d[5..7], &d[..4])
}

/// De quem veio, em palavras de quem lê (`docs/desenho.md`, «O operador vê só o leme»).
fn origin(o: &str) -> String {
    match o {
        "operador" => "você",
        "gh" => "GitHub",
        "git" => "histórico",
        "cards" => "card",
        "sessão" => "trabalho",
        "leme" => "conversa",
        o => o,
    }
    .into()
}

/// A lista que a tela pediu. Devolve também os fatos dela que pedem conferência (`seal`).
pub fn list(c: &Connection, cfg: &Config, ask: &Ask) -> Res<(Memory, Vec<i64>)> {
    let q = ask.query.trim();
    let mut m = Memory {
        query: q.into(),
        ..Memory::default()
    };
    if let Some(refs) = &ask.refs {
        m.turn = true;
        let ids = |kind: &str| -> String {
            Value::from(
                refs.iter()
                    .filter(|r| r.kind == kind)
                    .map(|r| r.id.clone())
                    .collect::<Vec<_>>(),
            )
            .to_string()
        };
        let (facts, n) = facts(
            c,
            cfg,
            "f.id IN (SELECT value FROM json_each(?1))",
            Some(&ids("fato")),
        )?;
        (m.facts, m.facts_total) = (facts, n);
        m.excerpts = excerpts(c, cfg, &ids("trecho"))?;
        // Na ordem em que o turno lembrou.
        let at = |kind: &str, id: &str| refs.iter().position(|r| r.kind == kind && r.id == id);
        m.facts.sort_by_key(|f| at("fato", &f.id.to_string()));
        m.excerpts.sort_by_key(|e| at("trecho", &e.id));
        return Ok(stale(m));
    }
    m.fronts = front_cards(c, cfg)?;
    if q.is_empty() {
        (m.facts, m.facts_total) = facts(c, cfg, "1", None)?;
        (m.entities, m.entities_total) = entities(c, cfg, "1", None)?;
        return Ok(stale(m));
    }
    let low = q.to_lowercase();
    m.fronts
        .retain(|f| f.name.to_lowercase().contains(&low) || f.card.to_lowercase().contains(&low));
    let key = q.split_once(':').is_some_and(|(k, v)| {
        !k.is_empty() && !v.is_empty() && k.chars().all(|c| c.is_ascii_lowercase())
    });
    if key && let Ok(found) = recall::resolve(c, q)? {
        (m.facts, m.facts_total) = facts(
            c,
            cfg,
            "f.id IN (SELECT fact FROM fact_entity WHERE entity = ?1)",
            Some(&found),
        )?;
        (m.entities, m.entities_total) = entities(c, cfg, "e.id = ?1", Some(&found))?;
        if let Ok((_, hits)) = recall::entity(c, cfg, &found, EXCERPTS, false)? {
            m.excerpts = hits.iter().map(|h| excerpt(cfg, h)).collect();
        }
        return Ok(stale(m));
    }
    let like = format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    (m.facts, m.facts_total) = facts(
        c,
        cfg,
        r"(f.text LIKE ?1 ESCAPE '\' OR f.source_ref LIKE ?1 ESCAPE '\')",
        Some(&like),
    )?;
    (m.entities, m.entities_total) = entities(c, cfg, r"e.id LIKE ?1 ESCAPE '\'", Some(&like))?;
    m.excerpts = recall::recall(c, cfg, q, EXCERPTS, cfg.rank, false)?
        .iter()
        .map(|h| excerpt(cfg, h))
        .collect();
    Ok(stale(m))
}

/// A lista e os fatos dela que valem, citam um PR e não têm selo de menos de um dia.
fn stale(m: Memory) -> (Memory, Vec<i64>) {
    let ids = m
        .facts
        .iter()
        .filter(|f| f.gone.is_none() && f.source.as_deref().is_some_and(|s| s.contains('#')))
        .filter(|f| f.checked.is_none())
        .map(|f| f.id)
        .take(SEAL_BATCH)
        .collect();
    (m, ids)
}

/// As frentes, a mais ativa primeiro e a «geral» por último, com o cartão lido do arquivo (a fonte).
fn front_cards(c: &Connection, cfg: &Config) -> Res<Vec<FrontCard>> {
    let now = time::now_ms();
    let mut st = c.prepare_cached(
        "SELECT id, name, state, coalesce(last_active, 0) FROM ws
         ORDER BY id = 'geral', last_active DESC",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok(FrontCard {
                id: r.get(0)?,
                name: r.get(1)?,
                state: r.get(2)?,
                ago: fronts::ago(now - r.get::<_, i64>(3)?),
                card: String::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let dir = fronts::cards_dir(cfg);
    Ok(rows
        .into_iter()
        .map(|mut f| {
            f.card = crate::platform::read(&dir.join(format!("{}.md", f.id))).unwrap_or_default();
            f
        })
        .collect())
}

/// Os fatos que casam com `cond` (com `?1` = `arg`), os mais recentes primeiro, até o teto, e
/// quantos são ao todo. Os que não valem mais vêm também, com a data: é o histórico.
fn facts(c: &Connection, cfg: &Config, cond: &str, arg: Option<&str>) -> Res<(Vec<FactRow>, u32)> {
    let args: Vec<&dyn rusqlite::ToSql> = arg.iter().map(|a| a as &dyn rusqlite::ToSql).collect();
    let total: u32 = c.query_row(
        &format!("SELECT count(*) FROM fact f WHERE {cond}"),
        &args[..],
        |r| r.get(0),
    )?;
    let mut st = c.prepare(&format!(
        "SELECT f.id, f.kind, f.text, coalesce(f.valid_from, f.recorded_at), f.origin, f.source_ref,
                f.verify_status, f.verified_at, f.valid_to, i.at IS NOT NULL
         FROM fact f LEFT JOIN invalid i ON i.kind = 'fato' AND i.id = CAST(f.id AS TEXT)
         WHERE {cond} ORDER BY 4 DESC, f.id DESC LIMIT {LIST}"
    ))?;
    let now = time::now_ms();
    let tz = cfg.tz_hours;
    let rows = st
        .query_map(&args[..], |r| {
            let source: Option<String> = r.get(5)?;
            let checked: Option<i64> = r.get(7)?;
            let until: Option<i64> = r.get(8)?;
            let pr = source.as_deref().and_then(|s| {
                cfg.extractor
                    .extract(s)
                    .into_iter()
                    .find_map(|e| e.strip_prefix("pr:").map(String::from))
            });
            Ok(FactRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
                date: day(r.get(3)?, tz),
                origin: origin(&r.get::<_, String>(4)?),
                link: source.clone().filter(|s| s.starts_with("https://")),
                source: pr.or(source),
                // O selo de mais de um dia não vale: a tela mostra «não conferido» até a próxima.
                seal: checked
                    .filter(|t| now - t < SEAL_TTL)
                    .and(r.get::<_, Option<String>>(6)?),
                checked: checked
                    .filter(|t| now - t < SEAL_TTL)
                    .map(|t| time::minute(t, tz)),
                gone: until.filter(|t| *t <= now).map(|t| day(t, tz)),
                back: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows, total))
}

/// As entidades que casam com `cond`, a mais recente primeiro, até o teto, e quantas são ao todo.
fn entities(
    c: &Connection,
    cfg: &Config,
    cond: &str,
    arg: Option<&str>,
) -> Res<(Vec<EntityRow>, u32)> {
    let args: Vec<&dyn rusqlite::ToSql> = arg.iter().map(|a| a as &dyn rusqlite::ToSql).collect();
    let total: u32 = c.query_row(
        &format!("SELECT count(*) FROM entity e WHERE {cond}"),
        &args[..],
        |r| r.get(0),
    )?;
    let mut st = c.prepare(&format!(
        "SELECT e.id, e.kind, e.uses, e.last_seen,
                (SELECT count(*) FROM fact_entity fe WHERE fe.entity = e.id)
         FROM entity e WHERE {cond} ORDER BY e.last_seen DESC LIMIT {LIST}"
    ))?;
    let rows = st
        .query_map(&args[..], |r| {
            Ok(EntityRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                uses: r.get(2)?,
                last: day(r.get(3)?, cfg.tz_hours),
                facts: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows, total))
}

fn excerpt(cfg: &Config, h: &recall::Hit) -> Excerpt {
    Excerpt {
        id: h.id.clone(),
        date: day(h.at, cfg.tz_hours),
        repo: cfg.project_name(&h.project),
        origin: origin(&h.origin),
        text: h.snippet.clone(),
        gone: None,
    }
}

/// Os trechos pelos ids (uma lista JSON), valendo ou não: o começo de cada um.
fn excerpts(c: &Connection, cfg: &Config, ids: &str) -> Res<Vec<Excerpt>> {
    let mut st = c.prepare_cached(
        "SELECT r.id, r.at, r.origin, coalesce(r.project, ''), substr(r.text, 1, 600), i.at
         FROM round r LEFT JOIN invalid i ON i.kind = 'trecho' AND i.id = r.id
         WHERE r.id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = st
        .query_map([ids], |r| {
            let text: String = r.get(4)?;
            Ok(Excerpt {
                id: r.get(0)?,
                date: day(r.get(1)?, cfg.tz_hours),
                origin: origin(&r.get::<_, String>(2)?),
                repo: cfg.project_name(&r.get::<_, String>(3)?),
                text: context_cut(&text),
                gone: r.get::<_, Option<i64>>(5)?.map(|t| day(t, cfg.tz_hours)),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// O começo de um trecho numa linha, com até 280 caracteres.
fn context_cut(text: &str) -> String {
    crate::context::cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), 280)
}

/// Confere na fonte os fatos dados (o PR de cada um, pelo `gh`) e guarda o selo e a hora no banco.
/// Devolve quantos ganharam selo. O selo é um cache: o `rebuild` o perde, e a tela confere de novo.
pub fn seal(c: &Connection, cfg: &Config, ids: &[i64]) -> Res<usize> {
    let mut prs: Vec<(i64, String)> = Vec::new();
    for id in ids {
        let src: Option<String> = c
            .query_row("SELECT source_ref FROM fact WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap_or(None);
        if let Some(pr) = src.and_then(|s| {
            cfg.extractor
                .extract(&s)
                .into_iter()
                .find(|e| e.starts_with("pr:"))
        }) {
            prs.push((*id, pr));
        }
    }
    let mut sealed: Vec<(String, String)> = Vec::new();
    for chunk in prs.chunks(check::MAX) {
        let keys: Vec<&str> = chunk.iter().map(|(_, p)| p.as_str()).collect();
        sealed.extend(check::seals(&keys, "", 0, cfg.tz_hours));
    }
    let now = time::now_ms();
    let tx = db::write(c)?;
    let mut n = 0;
    for (id, pr) in &prs {
        if let Some((_, s)) = sealed.iter().find(|(e, _)| e == pr) {
            n += tx.execute(
                "UPDATE fact SET verify_status = ?2, verified_at = ?3 WHERE id = ?1",
                params![id, s, now],
            )?;
        }
    }
    tx.commit()?;
    Ok(n)
}

/// «Não vale mais» (ou, com `back`, a volta): o log primeiro, que é a verdade, depois o banco.
/// Devolve se mudou alguma coisa; a lembrança que não existe é um erro.
pub fn invalid(c: &Connection, cfg: &Config, m: &Memo, back: bool) -> Res<bool> {
    let exists = match m.kind.as_str() {
        "fato" => c
            .prepare_cached("SELECT 1 FROM fact WHERE id = ?1")?
            .exists([m.id.parse::<i64>().map_err(|_| "fato sem número")?])?,
        "trecho" => c
            .prepare_cached("SELECT 1 FROM round WHERE id = ?1")?
            .exists([&m.id])?,
        k => return Err(format!("não sei invalidar «{k}»").into()),
    };
    if !exists {
        return Err("essa lembrança não está na memória".into());
    }
    let marked = c
        .prepare_cached("SELECT 1 FROM invalid WHERE kind = ?1 AND id = ?2")?
        .exists(params![m.kind, m.id])?;
    if marked != back {
        return Ok(false);
    }
    let at = time::now_ms();
    let mut log = db::Log::new(cfg.data_dir.join("log"));
    log.append(at, &db::invalid_log(&m.kind, &m.id, at, back))?;
    log.sync()?;
    let tx = db::write(c)?;
    let changed = db::invalidate(&tx, &m.kind, &m.id, at, back)?;
    tx.commit()?;
    Ok(changed)
}

/// Grava o cartão editado na tela, no arquivo da frente (a fonte), e refaz as frentes. `base` é o
/// cartão que a tela abriu: se o arquivo mudou desde então (num editor, na outra tela), nada se grava
/// e volta o aviso, para não perder a mudança de fora.
pub fn save_card(
    c: &Connection,
    cfg: &Config,
    ws: &str,
    text: &str,
    base: &str,
) -> Res<Option<String>> {
    let known = c
        .prepare_cached("SELECT 1 FROM ws WHERE id = ?1")?
        .exists([ws])?;
    if ws.is_empty() || slug(ws) != ws || !known {
        return Err(format!("não há a frente «{ws}»").into());
    }
    if text.chars().count() > CARD_MAX {
        return Err(format!("o cartão passa de {CARD_MAX} caracteres: nada foi gravado").into());
    }
    let dir = fronts::cards_dir(cfg);
    let path = dir.join(format!("{ws}.md"));
    if crate::platform::read(&path).unwrap_or_default() != base {
        return Ok(Some(
            "o cartão mudou fora desta tela: esta é a versão de agora, e o seu texto continua na caixa"
                .into(),
        ));
    }
    std::fs::create_dir_all(&dir)?;
    crate::platform::replace(&path, text, false)?;
    fronts::sync(c, cfg)?;
    Ok(None)
}

/// As lembranças que a ferramenta trouxe ao cérebro vão para o turno aberto, para o «lembrou N»
/// da resposta abrir o que pesou nela. Sem turno (um `leme mcp` de fora), nada.
pub fn used(cfg: &Config, items: &[Memo]) -> Res<()> {
    used_at(&actions::turn_path(cfg), items)
}

/// As lembranças no turno do arquivo dado, sem repetir e até o teto.
pub fn used_at(path: &Path, items: &[Memo]) -> Res<()> {
    actions::edit_turn(path, |t| {
        let mut list = of_turn(t);
        for m in items {
            if list.len() < USED_MAX && !list.contains(m) {
                list.push(m.clone());
            }
        }
        t["lembrou"] = json!(list);
    })
}

/// O que estas lembranças trazem de texto de outras pessoas. Limpo é só o que se sabe que é: a palavra do
/// operador (os pedidos do histórico, o fato que ele mandou guardar), o que o `gh` e o `git` confirmam e a
/// troca de uma conversa do leme sem marca. O resto conta como texto deles.
// ponytail: o trecho de uma sessão de trabalho marca sempre. Dá para ler no transcript que ferramentas ela
// usou, mas de 17 buscas reais em conversa limpa isso só livraria uma: quase toda sessão leu um PR, um conector
// ou a saída de um comando.
pub fn mark(c: &Connection, cfg: &Config, items: &[Memo]) -> Res<actions::Kept> {
    use actions::Kept::{Clean, Others};
    let run = cfg.data_dir.join("run");
    let mut most = Clean;
    for m in items {
        let sql = match m.kind.as_str() {
            "fato" => "SELECT origin, coalesce(source_ref, ''), '' FROM fact WHERE id = ?1",
            _ => "SELECT origin, src, coalesce(session, '') FROM round WHERE id = ?1",
        };
        let row = c
            .prepare_cached(sql)?
            .query_row([&m.id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .optional()?;
        // A que não existe não trouxe nada.
        let Some((origin, src, session)) = row else {
            continue;
        };
        most = most.max(match (m.kind.as_str(), origin.as_str()) {
            ("fato", "operador") if !src.starts_with(recall::FROM) => Clean,
            ("fato", "gh" | "git") => Clean,
            ("trecho", "operador") if src.starts_with("history.jsonl:") => Clean,
            ("trecho", "leme") => actions::kept(&run, &session),
            _ => Others,
        });
    }
    Ok(most)
}

/// As lembranças de um turno fechado.
pub fn of_turn(turn: &Value) -> Vec<Memo> {
    serde_json::from_value(turn["lembrou"].clone()).unwrap_or_default()
}

/// Os trechos de uma busca, como lembranças.
pub fn hits(hits: &[recall::Hit]) -> Vec<Memo> {
    hits.iter()
        .map(|h| Memo {
            kind: "trecho".into(),
            id: h.id.clone(),
        })
        .collect()
}

/// Os fatos, como lembranças.
pub fn facts_used<'a>(ids: impl IntoIterator<Item = &'a i64>) -> Vec<Memo> {
    ids.into_iter()
        .map(|id| Memo {
            kind: "fato".into(),
            id: id.to_string(),
        })
        .collect()
}

/// Para os testes que montam a memória à mão: um fato com a chave dada.
#[cfg(test)]
pub fn fact(c: &Connection, cfg: &Config, id: i64, text: &str, src: &str, key: &str) {
    let f = db::Fact {
        id,
        kind: "correção".into(),
        text: text.into(),
        valid_from: time::now_ms() - (10 - id) * DAY_MS,
        recorded_at: time::now_ms(),
        origin: "gh".into(),
        source_ref: Some(src.into()),
        source_hash: None,
    };
    db::insert_fact(c, &f, &[key.into()], &cfg.extractor).unwrap();
    let mut log = db::Log::new(cfg.data_dir.join("log"));
    log.append(f.recorded_at, &f.to_log(&[key.into()])).unwrap();
    log.sync().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    fn memo(kind: &str, id: &str) -> Memo {
        Memo {
            kind: kind.into(),
            id: id.into(),
        }
    }

    /// O «não vale mais» tira o fato do que vale e o trecho do `recall`, deixa os dois no histórico da
    /// tela, volta com o «vale de novo» e sobrevive ao `rebuild`, que refaz tudo do log.
    #[test]
    fn invalid_leaves_recall_stays_in_history_and_survives_rebuild() {
        let cfg = config("memoria-invalida");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let mut log = db::Log::new(cfg.data_dir.join("log"));
        for (id, text) in [
            ("r1", "a fila de e-mails usa o lote antigo de 500"),
            ("r2", "a fila de e-mails passou para o lote novo de 50"),
        ] {
            let r = db::Round {
                id: id.into(),
                at: time::now_ms(),
                ws: String::new(),
                origin: "sessão",
                session: "s".into(),
                project: "/src/loja".into(),
                src: format!("projects/s.jsonl:{id}"),
                text: text.into(),
            };
            db::insert(&c, &r, &[], &cfg.extractor).unwrap();
            log.append(r.at, &r.to_log()).unwrap();
        }
        log.sync().unwrap();
        fact(
            &c,
            &cfg,
            1,
            "PR acme/loja#12 mergeada",
            "https://github.com/acme/loja/pull/12",
            "pr:acme/loja#12",
        );
        fact(
            &c,
            &cfg,
            2,
            "PR acme/loja#13 mergeada",
            "https://github.com/acme/loja/pull/13",
            "pr:acme/loja#13",
        );
        let found = |c: &Connection| -> Vec<String> {
            recall::recall(c, &cfg, "fila lote", 5, cfg.rank, false)
                .unwrap()
                .into_iter()
                .map(|h| h.id)
                .collect()
        };
        assert_eq!(found(&c).len(), 2);

        assert!(invalid(&c, &cfg, &memo("trecho", "r1"), false).unwrap());
        assert!(invalid(&c, &cfg, &memo("fato", "1"), false).unwrap());
        assert!(
            !invalid(&c, &cfg, &memo("fato", "1"), false).unwrap(),
            "já não valia"
        );
        assert!(invalid(&c, &cfg, &memo("fato", "9"), false).is_err());
        assert!(invalid(&c, &cfg, &memo("apagar", "1"), false).is_err());
        assert_eq!(found(&c), ["r2"]);
        assert!(db::facts(&c, "pr:acme/loja#12", 5).unwrap().is_empty());
        assert_eq!(db::facts(&c, "pr:acme/loja#13", 5).unwrap().len(), 1);
        // A tela mostra o histórico: o fato que não vale mais vem com a data e o «vale de novo».
        let (m, _) = list(&c, &cfg, &Ask::default()).unwrap();
        let f1 = m.facts.iter().find(|f| f.id == 1).unwrap();
        assert!(f1.gone.is_some() && f1.back, "{f1:?}");
        assert_eq!(f1.source.as_deref(), Some("acme/loja#12"));
        assert_eq!(f1.origin, "GitHub");
        // O «lembrou N» abre o trecho marcado também, com a data da marca.
        let ask = Ask {
            query: String::new(),
            refs: Some(vec![
                memo("trecho", "r2"),
                memo("trecho", "r1"),
                memo("fato", "1"),
            ]),
        };
        let (m, _) = list(&c, &cfg, &ask).unwrap();
        assert!(m.turn);
        let ids: Vec<&str> = m.excerpts.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["r2", "r1"]);
        assert!(m.excerpts[1].gone.is_some() && m.facts[0].gone.is_some());

        // O rebuild refaz o banco do log: as marcas continuam.
        drop(c);
        db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        assert_eq!(found(&c), ["r2"]);
        assert!(db::facts(&c, "pr:acme/loja#12", 5).unwrap().is_empty());

        // E volta.
        assert!(invalid(&c, &cfg, &memo("fato", "1"), true).unwrap());
        assert!(invalid(&c, &cfg, &memo("trecho", "r1"), true).unwrap());
        assert_eq!(db::facts(&c, "pr:acme/loja#12", 5).unwrap().len(), 1);
        assert_eq!(found(&c).len(), 2);
        drop(c);
        db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        assert_eq!(db::facts(&c, "pr:acme/loja#12", 5).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A busca por chave traz os fatos dela, valendo ou não; por texto, os fatos e as entidades que
    /// casam e os trechos do `recall`.
    #[test]
    fn search_by_key_and_by_text() {
        let cfg = config("memoria-busca");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        fact(
            &c,
            &cfg,
            1,
            "PR acme/fretes#215 mergeada: tabela de CEP",
            "https://github.com/acme/fretes/pull/215",
            "pr:acme/fretes#215",
        );
        fact(
            &c,
            &cfg,
            2,
            "PR acme/loja#12 mergeada: dedup",
            "https://github.com/acme/loja/pull/12",
            "pr:acme/loja#12",
        );
        let ask = |q: &str| {
            list(
                &c,
                &cfg,
                &Ask {
                    query: q.into(),
                    refs: None,
                },
            )
            .unwrap()
            .0
        };
        let m = ask("pr:215");
        assert_eq!((m.facts.len(), m.entities.len()), (1, 1));
        assert_eq!(m.entities[0].id, "pr:acme/fretes#215");
        assert_eq!(m.entities[0].facts, 1);
        let m = ask("CEP");
        assert_eq!(m.facts.len(), 1);
        let m = ask("50%_");
        assert!(
            m.facts.is_empty(),
            "o % e o _ da busca são letras, não curingas"
        );
        let (all, stale) = list(&c, &cfg, &Ask::default()).unwrap();
        assert_eq!(
            (all.facts_total, all.facts[0].id),
            (2, 2),
            "o mais recente primeiro"
        );
        assert_eq!(stale.len(), 2, "sem selo, os dois pedem conferência");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão se grava no arquivo da frente e refaz as frentes; se o arquivo mudou desde que a tela
    /// o abriu, nada se grava e volta o aviso; uma frente que não existe é recusada.
    #[test]
    fn a_card_is_saved_unless_it_changed_outside() {
        let cfg = config("memoria-cartao");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let (path, _) = fronts::create(&cfg, "pedidos").unwrap();
        fronts::sync(&c, &cfg).unwrap();
        let base = std::fs::read_to_string(&path).unwrap();
        let note = save_card(
            &c,
            &cfg,
            "pedidos",
            "# Pedidos\n\nA tabela_pedidos.\n",
            &base,
        )
        .unwrap();
        assert!(note.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# Pedidos\n\nA tabela_pedidos.\n"
        );
        let card: String = c
            .query_row("SELECT card_md FROM ws WHERE id = 'pedidos'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(card.contains("tabela_pedidos"), "as frentes se refazem");
        // A tela tinha o texto de antes: o arquivo não muda.
        let note = save_card(&c, &cfg, "pedidos", "outro", &base).unwrap();
        assert!(note.is_some());
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("tabela_pedidos")
        );
        assert!(save_card(&c, &cfg, "../fora", "x", "").is_err());
        assert!(save_card(&c, &cfg, "nenhuma", "x", "").is_err());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que as ferramentas de memória trazem ao cérebro vai para o turno aberto: os trechos do
    /// `recall` e os fatos e trechos do `entity`.
    #[test]
    fn the_memory_tools_note_what_they_brought() {
        let cfg = config("memoria-mcp");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let r = db::Round {
            id: "r1".into(),
            at: time::now_ms(),
            ws: String::new(),
            origin: "sessão",
            session: "s".into(),
            project: "/src/loja".into(),
            src: "projects/s.jsonl:1".into(),
            text: "a tabela_pedidos duplicou no lote".into(),
        };
        db::insert(&c, &r, &cfg.extractor.extract(&r.text), &cfg.extractor).unwrap();
        // Uma chave de tabela: sem PR, nada vai ao `gh`.
        fact(
            &c,
            &cfg,
            1,
            "A dedup entrou.",
            "nota",
            "tabela:tabela_pedidos",
        );
        actions::open_turn(&cfg, "pedidos", "o que você lembra da tabela_pedidos?").unwrap();
        let call = |name: &str, args: Value| {
            crate::mcp::handle(
                &cfg,
                &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": args}}),
            )
            .unwrap()
        };
        call(
            "recall",
            serde_json::json!({"texto": "tabela_pedidos lote"}),
        );
        let text = call(
            "entity",
            serde_json::json!({"entidade": "tabela:tabela_pedidos"}),
        );
        // O fato vem com a data, para a resposta do «o que você lembra» trazer de quando é.
        let date = time::date(time::now_ms() - 9 * DAY_MS, 0);
        assert!(
            text.to_string()
                .contains(&format!("{date} · correção · gh · A dedup entrou.")),
            "{text}"
        );
        let got = of_turn(&actions::close_turn(&cfg).unwrap());
        assert_eq!(got, [memo("trecho", "r1"), memo("fato", "1")]);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que o operador mandou guardar (`guardar_na_memoria`, origem operador) também sai com «não
    /// vale mais»: a busca de texto livre do cérebro deixa de trazê-lo e o turno não o conta; «vale
    /// de novo» o devolve.
    #[test]
    fn a_kept_fact_leaves_the_free_text_search() {
        let cfg = config("memoria-guardado");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let f = db::Fact {
            id: 7,
            kind: "decisão".into(),
            text: "A consulta genérica da loja não usa UNION.".into(),
            valid_from: time::now_ms() - DAY_MS,
            recorded_at: time::now_ms() - DAY_MS,
            origin: "operador".into(),
            source_ref: Some("mensagem".into()),
            source_hash: None,
        };
        db::insert_fact(&c, &f, &[], &cfg.extractor).unwrap();
        let ask = || {
            actions::open_turn(&cfg, "bi", "a consulta genérica usa UNION?").unwrap();
            let r = crate::mcp::handle(
                &cfg,
                &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": "recall", "arguments": {"texto": "consulta genérica UNION"}}}),
            )
            .unwrap();
            (r.to_string(), of_turn(&actions::close_turn(&cfg).unwrap()))
        };
        let (text, got) = ask();
        assert!(text.contains("não usa UNION"), "{text}");
        assert_eq!(got, [memo("fato", "7")]);

        assert!(invalid(&c, &cfg, &memo("fato", "7"), false).unwrap());
        let (text, got) = ask();
        assert!(!text.contains("não usa UNION"), "{text}");
        assert!(got.is_empty());

        assert!(invalid(&c, &cfg, &memo("fato", "7"), true).unwrap());
        let (text, _) = ask();
        assert!(text.contains("não usa UNION"), "{text}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que a memória traz leva a marca de onde veio: a palavra do operador e a conversa limpa do leme não
    /// marcam a de agora; o trecho de uma sessão de trabalho, o de uma conversa marcada e o de que não se
    /// sabe marcam. Vale na busca, na ficha da entidade e ao abrir a lembrança.
    #[test]
    fn what_memory_brings_keeps_its_mark() {
        use actions::Kept::{Checks, Clean, Others};
        let cfg = config("memoria-marca");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let run = cfg.data_dir.join("run");
        for (session, kept) in [("limpa", Clean), ("conferiu", Checks), ("leu", Others)] {
            actions::keep(&run, session, kept).unwrap();
        }
        // A palavra só dela, a origem, a fonte, a conversa e a marca que ela traz.
        let rounds = [
            ("abacate", "operador", "history.jsonl:7", "s1", Clean),
            ("bergamota", "leme", "leme/geral#1", "limpa", Clean),
            ("caqui", "leme", "leme/geral#2", "conferiu", Checks),
            ("damasco", "leme", "leme/geral#3", "leu", Others),
            ("embaúba", "leme", "leme/geral#4", "de-antes", Others),
            ("figo", "leme", "leme/proposta#5", "", Others),
            ("goiaba", "operador", "leme/proposta#6", "", Others),
            ("hibisco", "sessão", "projects/a/s.jsonl:1-9", "s2", Others),
        ];
        for (i, (word, origin, src, session, _)) in rounds.iter().enumerate() {
            let r = db::Round {
                id: format!("r-{word}"),
                at: time::now_ms() - DAY_MS,
                ws: String::new(),
                origin,
                session: session.to_string(),
                project: "/src/loja".into(),
                src: src.to_string(),
                text: format!("{word} em https://github.com/acme/loja/pull/{}", i + 1),
            };
            let ents = cfg.extractor.extract(&r.text);
            db::insert(&c, &r, &ents, &cfg.extractor).unwrap();
        }
        let facts = [
            ("jabuticaba", "operador", "mensagem do operador", Clean),
            ("laranja", "operador", "a partir de um fio", Others),
            ("manga", "gh", "https://github.com/acme/loja/pull/91", Clean),
            ("nêspera", "cards", "quadro", Others),
        ];
        for (i, (word, origin, src, _)) in facts.iter().enumerate() {
            let f = db::Fact {
                id: i as i64 + 1,
                kind: "estado".into(),
                text: format!("A caixa de {word} fecha cedo."),
                valid_from: time::now_ms() - DAY_MS,
                recorded_at: time::now_ms(),
                origin: origin.to_string(),
                source_ref: Some(src.to_string()),
                source_hash: None,
            };
            let key = format!("pr:acme/loja#{}", i + 90);
            db::insert_fact(&c, &f, &[key], &cfg.extractor).unwrap();
        }
        // Cada chamada numa conversa nova e limpa: o que o turno e a conversa guardam depois dela.
        let mut n = 0;
        let mut after = |tool: &str, args: Value| {
            n += 1;
            let session = format!("agora-{n}");
            let path = actions::turn_path(&cfg);
            actions::keep(&run, &session, Clean).unwrap();
            actions::open_at(&path, "geral", "o que você lembra?", &session, Clean).unwrap();
            let r = crate::mcp::handle(
                &cfg,
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
            )
            .unwrap()
            .to_string();
            let turn = actions::close_at(&path).unwrap();
            let kept = actions::kept(&run, &session);
            assert_eq!(actions::Kept::in_turn(&turn), kept, "{r}");
            (r, kept)
        };
        for (i, (word, _, _, _, want)) in rounds.iter().enumerate() {
            let key = format!("pr:acme/loja#{}", i + 1);
            for (tool, args) in [
                ("recall", json!({"texto": word})),
                ("entity", json!({"entidade": key})),
                ("abrir_memoria", json!({"id": format!("r-{word}")})),
            ] {
                let (said, kept) = after(tool, args);
                assert!(said.contains(&format!("{word} em")), "{said}");
                assert_eq!(kept, *want, "{tool} {word}");
            }
        }
        for (i, (word, origin, _, want)) in facts.iter().enumerate() {
            let key = format!("pr:acme/loja#{}", i + 90);
            let (said, kept) = after("entity", json!({"entidade": key}));
            assert!(said.contains(word), "{said}");
            assert_eq!(kept, *want, "entity {word}");
            if *origin == "operador" {
                let (said, kept) = after("recall", json!({"texto": format!("caixa de {word}")}));
                assert!(said.contains(word), "{said}");
                assert_eq!(kept, *want, "recall {word}");
            }
        }
        // Uma só marcada entre as que voltaram já marca; nada achado não marca.
        assert_eq!(after("recall", json!({"texto": "abacate"})).1, Clean);
        assert_eq!(
            after("recall", json!({"texto": "abacate hibisco"})).1,
            Others
        );
        assert_eq!(after("recall", json!({"texto": "zinco"})).1, Clean);
        assert_eq!(after("abrir_memoria", json!({"id": "r-zinco"})).1, Clean);
        // A conversa inteira traz a marca dela; a de um trabalho e a lista não guardam nenhuma.
        for (id, want) in [
            ("r-bergamota", Clean),
            ("r-caqui", Checks),
            ("r-damasco", Others),
            ("r-hibisco", Others),
            ("", Others),
        ] {
            let kept = after("ler_conversa", json!({"conversa": id})).1;
            assert_eq!(kept, want, "ler_conversa {id}");
        }
        // Da que «não vale mais» só volta o aviso.
        db::invalidate(&c, "trecho", "r-hibisco", time::now_ms(), false).unwrap();
        let (said, kept) = after("abrir_memoria", json!({"id": "r-hibisco"}));
        assert!(!said.contains("hibisco em"), "{said}");
        assert_eq!(kept, Clean);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// As lembranças vão para o turno aberto sem repetir e até o teto, e saem dele no fim.
    #[test]
    fn used_memory_goes_to_the_open_turn() {
        let cfg = config("memoria-turno");
        let path = cfg.data_dir.join("run").join("turno-teste.json");
        used_at(&path, &[memo("fato", "1")]).unwrap();
        assert!(!path.exists(), "sem turno, nada");
        let clean = actions::Kept::Clean;
        actions::open_at(&path, "pedidos", "o que você lembra?", "", clean).unwrap();
        used_at(&path, &[memo("fato", "1"), memo("trecho", "r1")]).unwrap();
        used_at(&path, &[memo("fato", "1")]).unwrap();
        let many: Vec<Memo> = (0..60).map(|i| memo("trecho", &format!("x{i}"))).collect();
        used_at(&path, &many).unwrap();
        let t = actions::close_at(&path).unwrap();
        let got = of_turn(&t);
        assert_eq!(got.len(), USED_MAX);
        assert_eq!(got[..2], [memo("fato", "1"), memo("trecho", "r1")]);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
