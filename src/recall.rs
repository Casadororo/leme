//! `recall` (texto livre, BM25 que esfria com o tempo) e `entity` (chave exata, sem recência).

use crate::config::Config;
use crate::time::{self, DAY_MS};
use crate::{Res, check, db};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashSet;

pub struct Hit {
    pub n: i64,
    /// O id da rodada, que não muda num `rebuild` (o `n` muda): é por ele que a tela marca o trecho.
    pub id: String,
    pub at: i64,
    pub origin: String,
    pub project: String,
    pub src: String,
    pub snippet: String,
    pub score: f64,
    pub entities: Vec<String>,
    pub seals: Vec<(String, String)>,
}

const STOP: &[&str] = &[
    "a", "o", "as", "os", "um", "uma", "uns", "umas", "de", "do", "da", "dos", "das", "em", "no",
    "na", "nos", "nas", "por", "pelo", "pela", "para", "pra", "com", "sem", "que", "qual", "quais",
    "quando", "onde", "como", "quem", "porque", "se", "e", "ou", "mas", "foi", "era", "ser", "ter",
    "tem", "tinha", "isso", "isto", "aquilo", "aquele", "aquela", "esse", "essa", "este", "esta",
    "eu", "voce", "gente", "nao", "sim", "ja", "mais", "the", "an", "of", "to", "in", "on", "for",
    "is", "was", "and", "or", "what", "which", "how", "why", "where", "who", "it", "this", "that",
];

/// O texto livre vira uma consulta FTS5: as palavras que contam, entre aspas, unidas por OR.
pub(crate) fn unaccent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        c => c,
    }
}

/// As palavras que contam na pergunta, em minúsculas, sem repetir.
pub(crate) fn terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for w in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        let w = w.to_lowercase();
        // O FTS ignora acento: «quê» casa com «que», então a stopword também ignora.
        let bare: String = w.chars().map(unaccent).collect();
        if w.chars().count() >= 2 && !STOP.contains(&bare.as_str()) && !terms.contains(&w) {
            terms.push(w);
        }
    }
    terms
}

pub fn fts_query(text: &str) -> Option<String> {
    let terms = terms(text);
    (!terms.is_empty()).then(|| {
        terms
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}

fn entities_of(c: &Connection, n: i64) -> Res<Vec<String>> {
    let mut st = c.prepare_cached(
        "SELECT re.entity FROM round_entity re JOIN entity e ON e.id = re.entity
         WHERE re.round = ?1 ORDER BY e.stability DESC, e.uses DESC LIMIT 12",
    )?;
    let v = st.query_map([n], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(v)
}

fn add_seals(cfg: &Config, hits: &mut [Hit]) {
    std::thread::scope(|s| {
        for h in hits.iter_mut() {
            s.spawn(move || {
                let ents: Vec<&str> = h.entities.iter().map(String::as_str).collect();
                h.seals = check::seals(&ents, &h.project, h.at, cfg.tz_hours);
            });
        }
    });
}

/// Como o texto livre esfria: `score = bm25 × (piso + (1 − piso) × exp(−Δt / S))`, com Δt desde a
/// rodada. `piso = 0` é a fórmula de `docs/desenho.md`; `s_days <= 0` desliga a recência. Rodadas
/// que citam uma entidade exata da pergunta não esfriam.
#[derive(Clone, Copy)]
pub struct Rank {
    pub s_days: f64,
    pub floor: f64,
}

pub fn recall(
    c: &Connection,
    cfg: &Config,
    text: &str,
    limit: usize,
    rank: Rank,
    seals: bool,
) -> Res<Vec<Hit>> {
    let Some(q) = fts_query(text) else {
        return Ok(Vec::new());
    };
    let tau = if rank.s_days > 0.0 {
        rank.s_days * DAY_MS as f64
    } else {
        f64::INFINITY
    };
    let ents = serde_json::to_string(&cfg.extractor.extract(text))?;
    // ponytail: a recência só reordena as `POOL` melhores pelo BM25 (o caminho rápido do FTS5).
    // Com piso p > 0 é exato enquanto a 200ª tiver BM25 < p × o da 5ª; com p = 0, aproximado. O
    // trecho que o operador marcou «não vale mais» sai depois, das 200: só com quase todas marcadas
    // a lista viria curta.
    const POOL: usize = 200;
    let mut st = c.prepare_cached(
        "SELECT t.n, t.b, r.at, r.origin, r.project, r.src,
                t.n IN (SELECT round FROM round_entity WHERE entity IN (SELECT value FROM json_each(?3))),
                r.id
         FROM (SELECT rowid AS n, bm25(round_fts) AS b FROM round_fts
               WHERE round_fts MATCH ?1 ORDER BY b LIMIT ?2) t
         JOIN round r ON r.n = t.n
         WHERE NOT EXISTS (SELECT 1 FROM invalid i WHERE i.kind = 'trecho' AND i.id = r.id)",
    )?;
    let now = time::now_ms();
    let mut hits = st
        .query_map(params![q, POOL.max(limit) as i64, ents], |r| {
            let (bm25, at, exact): (f64, i64, bool) = (r.get(1)?, r.get(2)?, r.get(6)?);
            let cool = (-((now - at).max(0) as f64) / tau).exp();
            Ok(Hit {
                n: r.get(0)?,
                id: r.get(7)?,
                at,
                origin: r.get(3)?,
                project: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                src: r.get(5)?,
                snippet: String::new(),
                score: -bm25
                    * if exact {
                        1.0
                    } else {
                        rank.floor + (1.0 - rank.floor) * cool
                    },
                entities: Vec::new(),
                seals: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    // O trecho fica em volta do termo mais longo da pergunta que aparece na rodada; o `snippet()`
    // do FTS5 relê as listas de todos os termos a cada linha e custava mais que a busca.
    let mut terms: Vec<&str> = q.split(" OR ").map(|t| t.trim_matches('"')).collect();
    terms.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
    let mut body = c.prepare_cached("SELECT text FROM round WHERE n = ?1")?;
    for h in &mut hits {
        let text: String = body.query_row([h.n], |r| r.get(0))?;
        let lower = text.to_lowercase();
        let term = terms
            .iter()
            .find(|t| lower.contains(*t))
            .copied()
            .unwrap_or("");
        h.snippet = window(&text, term, 200);
    }
    for h in &mut hits {
        h.entities = entities_of(c, h.n)?;
    }
    if seals {
        add_seals(cfg, &mut hits);
    }
    Ok(hits)
}

/// O quanto de uma rodada o `recall` e o `entity` do cérebro trazem: a rodada inteira até aqui, e
/// `abrir` traz o resto. Antes eram 200 caracteres em volta da palavra, e o número de um card que
/// estava longe dela nunca chegava ao modelo.
pub const WHOLE: usize = 6_000;

/// Troca o trecho de cada achado pela rodada inteira (até `WHOLE` caracteres; a rodada maior termina
/// com a indicação de abri-la pelo id).
pub fn widen(c: &Connection, hits: &mut [Hit]) -> Res<()> {
    let mut st = c.prepare_cached("SELECT text FROM round WHERE id = ?1")?;
    for h in hits {
        let text: String = st.query_row([&h.id], |r| r.get(0))?;
        h.snippet = match text.char_indices().nth(WHOLE) {
            Some((i, _)) => format!(
                "{}… (a rodada continua: abrir_memoria {})",
                &text[..i],
                h.id
            ),
            None => text,
        };
    }
    Ok(())
}

/// A rodada inteira pelo id (`abrir_memoria`): a data, o repositório, a origem, a fonte e o texto.
pub fn open(c: &Connection, cfg: &Config, id: &str) -> Res<Option<String>> {
    if marked(c)?.contains(id) {
        return Ok(Some(
            "o operador marcou que esta lembrança não vale mais: não a afirme nem use".into(),
        ));
    }
    let row = c.query_row(
        "SELECT at, origin, project, src, text FROM round WHERE id = ?1",
        [id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        },
    );
    match row {
        Ok((at, origin, project, src, text)) => Ok(Some(format!(
            "{} · {} · {} · {}\n{text}\n",
            time::date(at, cfg.tz_hours),
            cfg.project_name(&project),
            origin,
            src
        ))),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Os ids das rodadas que o operador marcou «não vale mais».
pub fn marked(c: &Connection) -> Res<HashSet<String>> {
    let mut st = c.prepare_cached("SELECT id FROM invalid WHERE kind = 'trecho'")?;
    let ids = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Os cartões das frentes que casam com a pergunta, no máximo dois: é o que o operador escreveu
/// sobre cada assunto, na tela de memória ou no arquivo.
pub fn cards_of(c: &Connection, text: &str) -> Res<String> {
    const CARD: usize = 1_500;
    let Some(q) = fts_query(text) else {
        return Ok(String::new());
    };
    // Sem a tabela (nenhum núcleo sincronizou os cartões neste banco), não há o que achar.
    let Ok(mut st) = c.prepare_cached(
        "SELECT id, card FROM ws_fts WHERE ws_fts MATCH ?1 ORDER BY bm25(ws_fts) LIMIT 2",
    ) else {
        return Ok(String::new());
    };
    let rows = st.query_map([q], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = String::new();
    for row in rows {
        let (id, card) = row?;
        out += &format!(
            "cartão da frente «{id}», escrito pelo operador:\n{}\n\n",
            crate::context::cut(card.trim(), CARD)
        );
    }
    Ok(out)
}

/// Um fato que o operador mandou guardar (`guardar_na_memoria`) e a frente onde ele o disse.
pub type Kept = (db::Fact, Option<String>);

/// Os fatos válidos que o operador mandou guardar e que casam com a pergunta, os que casam com mais
/// palavras primeiro, até `limit`. O `recall` os traz antes das rodadas: valem como fato conferido
/// por ele. Uma palavra casa inteira ou pelo começo («consultas» e «consulta»), sem acento; com duas
/// palavras ou mais na pergunta, o fato precisa de duas.
/// ponytail: varre os fatos do operador a cada recall; um índice FTS se um dia forem milhares.
pub fn kept(c: &Connection, text: &str, limit: usize) -> Res<Vec<Kept>> {
    let bare = |s: &str| -> String { s.to_lowercase().chars().map(unaccent).collect() };
    let want: Vec<String> = terms(text).iter().map(|t| bare(t)).collect();
    if want.is_empty() {
        return Ok(Vec::new());
    }
    let need = want.len().min(2);
    let mut st = c.prepare_cached(
        "SELECT id, kind, text, valid_from, recorded_at, origin, source_ref, source_hash, ws FROM fact
         WHERE origin = 'operador' AND invalidated_by IS NULL AND (valid_to IS NULL OR valid_to > ?1)",
    )?;
    let mut found: Vec<(usize, Kept)> = Vec::new();
    for row in st.query_map([time::now_ms()], |r| {
        Ok((
            db::Fact {
                id: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
                valid_from: r.get(3)?,
                recorded_at: r.get(4)?,
                origin: r.get(5)?,
                source_ref: r.get(6)?,
                source_hash: r.get(7)?,
            },
            r.get::<_, Option<String>>(8)?,
        ))
    })? {
        let (f, ws) = row?;
        let words: Vec<String> = bare(&f.text)
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect();
        let hit = |t: &String| {
            words.iter().any(|w| {
                let (short, long) = if w.len() < t.len() { (w, t) } else { (t, w) };
                w == t || (short.chars().count() >= 4 && long.starts_with(short.as_str()))
            })
        };
        let n = want.iter().filter(|t| hit(t)).count();
        if n >= need {
            found.push((n, (f, ws)));
        }
    }
    found.sort_by(|(a, (fa, _)), (b, (fb, _))| b.cmp(a).then(fb.valid_from.cmp(&fa.valid_from)));
    Ok(found.into_iter().take(limit).map(|(_, k)| k).collect())
}

/// De onde veio um fato guardado, como o `recall` e o contexto o mostram: «operador · fonte: …», ou
/// «operador, a partir de …» quando o turno que o guardou tinha texto de terceiros.
pub fn kept_origin(f: &db::Fact) -> String {
    match f.source_ref.as_deref() {
        Some(s) if s.starts_with("a partir de ") => format!("operador, {s}"),
        Some(s) => format!("operador · fonte: {s}"),
        None => "operador".into(),
    }
}

/// Os fatos guardados pelo operador, para o cérebro, antes das rodadas do `recall`.
pub fn kept_text(cfg: &Config, kept: &[Kept]) -> String {
    // O que foi anotado com texto de terceiros ao alcance volta, mas não como conferido por ele.
    let (second_hand, own): (Vec<&Kept>, Vec<&Kept>) = kept.iter().partition(|(f, _)| {
        f.source_ref
            .as_deref()
            .is_some_and(|s| s.starts_with("a partir de "))
    });
    block(
        cfg,
        "guardado pelo operador (vale como fato conferido por ele):",
        &own,
    ) + &block(
        cfg,
        "anotado a partir de texto de outras pessoas (confira antes de tratar como fato):",
        &second_hand,
    )
}

fn block(cfg: &Config, title: &str, facts: &[&Kept]) -> String {
    if facts.is_empty() {
        return String::new();
    }
    let mut out = format!("{title}\n");
    for (f, ws) in facts.iter().copied() {
        out.push_str(&format!(
            "- {} · {}{} · {}\n  {}\n",
            time::date(f.valid_from, cfg.tz_hours),
            f.kind,
            ws.as_deref()
                .map(|w| format!(" · frente {w}"))
                .unwrap_or_default(),
            kept_origin(f),
            f.text.split_whitespace().collect::<Vec<_>>().join(" ")
        ));
    }
    out
}

/// A entidade e as rodadas que a citam, ou as candidatas quando a chave é ambígua.
pub type Found = Result<(EntityInfo, Vec<Hit>), Vec<String>>;

pub struct EntityInfo {
    pub id: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub uses: i64,
    pub stability: f64,
    /// Os fatos válidos ligados à entidade, os mais recentes primeiro, com o selo do PR citado.
    pub facts: Vec<(db::Fact, Option<String>)>,
}

/// Chave exata `tipo:valor`; sem ela, a única entidade do tipo que termina em `valor`.
/// Devolve a entidade (ou as candidatas, se ambígua), com os fatos válidos, e as rodadas mais
/// recentes que a citam.
pub fn entity(c: &Connection, cfg: &Config, key: &str, limit: usize, seals: bool) -> Res<Found> {
    let id = match resolve(c, key)? {
        Ok(id) => id,
        Err(ids) => return Ok(Err(ids)),
    };
    let mut info = c.query_row(
        "SELECT id, first_seen, last_seen, uses, stability FROM entity WHERE id = ?1",
        [&id],
        |r| {
            Ok(EntityInfo {
                id: r.get(0)?,
                first_seen: r.get(1)?,
                last_seen: r.get(2)?,
                uses: r.get(3)?,
                stability: r.get(4)?,
                facts: Vec::new(),
            })
        },
    )?;
    let facts = db::facts(c, &info.id, limit)?;
    let prs: Vec<Option<String>> = facts
        .iter()
        .map(|f| {
            let src = f.source_ref.as_deref().unwrap_or_default();
            cfg.extractor
                .extract(src)
                .into_iter()
                .find(|e| e.starts_with("pr:"))
        })
        .collect();
    let sealed = if seals {
        let keys: Vec<&str> = prs.iter().flatten().map(String::as_str).collect();
        check::seals(&keys, "", 0, cfg.tz_hours)
    } else {
        Vec::new()
    };
    info.facts = facts
        .into_iter()
        .zip(prs)
        .map(|(f, pr)| {
            let seal = sealed.iter().find(|(e, _)| Some(e) == pr.as_ref());
            (f, seal.map(|(_, s)| s.clone()))
        })
        .collect();
    let needle = info
        .id
        .split_once(':')
        .map_or("", |x| x.1)
        .rsplit(['#', '/'])
        .next()
        .unwrap_or("")
        .to_string();
    let mut st = c.prepare_cached(
        "SELECT r.n, r.at, r.origin, r.project, r.src, r.text, r.id FROM round_entity re JOIN round r ON r.n = re.round
         WHERE re.entity = ?1
           AND NOT EXISTS (SELECT 1 FROM invalid i WHERE i.kind = 'trecho' AND i.id = r.id)
         ORDER BY r.at DESC LIMIT ?2",
    )?;
    let mut hits = st
        .query_map(params![info.id, limit as i64], |r| {
            let text: String = r.get(5)?;
            Ok(Hit {
                n: r.get(0)?,
                id: r.get(6)?,
                at: r.get(1)?,
                origin: r.get(2)?,
                project: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                src: r.get(4)?,
                snippet: window(&text, &needle, 160),
                score: 0.0,
                entities: Vec::new(),
                seals: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for h in &mut hits {
        h.entities = vec![info.id.clone()];
    }
    if seals && let Some(h) = hits.first_mut() {
        h.seals = check::seals(&[info.id.as_str()], &h.project, h.at, cfg.tz_hours);
    }
    Ok(Ok((info, hits)))
}

/// A entidade de uma chave: a exata `tipo:valor`, ou a única do tipo que termina em `valor`; senão,
/// as candidatas (nenhuma, se não há).
pub fn resolve(c: &Connection, key: &str) -> Res<Result<String, Vec<String>>> {
    let (kind, val) = key
        .split_once(':')
        .ok_or("use tipo:valor, por exemplo tabela:pedidos")?;
    let mut ids: Vec<String> = c
        .prepare_cached("SELECT id FROM entity WHERE id = ?1")?
        .query_map([key], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if ids.is_empty() {
        ids = c
            .prepare_cached(
                "SELECT id FROM entity WHERE kind = ?1
                   AND substr(id, -length(?2) - 1) IN ('/' || ?2, '#' || ?2, ':' || ?2)
                 ORDER BY uses DESC LIMIT 10",
            )?
            .query_map(params![kind, val], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
    }
    Ok(match ids.len() {
        1 => Ok(ids.remove(0)),
        _ => Err(ids),
    })
}

/// Um trecho de `text` em volta da primeira menção de `needle`, com no máximo `width` caracteres.
fn window(text: &str, needle: &str, width: usize) -> String {
    let lower = text.to_lowercase();
    let at = if needle.is_empty() {
        None
    } else {
        lower.find(&needle.to_lowercase())
    };
    let start_byte = at.unwrap_or(0);
    let chars: Vec<char> = text.chars().collect();
    let center = text
        .get(..start_byte.min(text.len()))
        .map_or(0, |s| s.chars().count());
    let from = center.saturating_sub(width / 3);
    let to = (from + width).min(chars.len());
    let mut s: String = chars[from..to].iter().collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{}{s}{}",
        if from > 0 { "…" } else { "" },
        if to < chars.len() { "…" } else { "" }
    )
}

fn hit_json(cfg: &Config, h: &Hit) -> Value {
    json!({
        "data": time::date(h.at, cfg.tz_hours), "at": h.at, "origem": h.origin,
        "repo": cfg.project_name(&h.project), "pasta": h.project, "citacao": h.src,
        "trecho": h.snippet, "score": h.score, "entidades": h.entities,
        "selos": h.seals.iter().map(|(e, s)| json!({"entidade": e, "selo": s})).collect::<Vec<_>>(),
    })
}

pub fn hits_json(cfg: &Config, hits: &[Hit]) -> Value {
    Value::Array(hits.iter().map(|h| hit_json(cfg, h)).collect())
}

pub fn hits_text(cfg: &Config, hits: &[Hit]) -> String {
    if hits.is_empty() {
        return "nada lembrado.\n".into();
    }
    let mut out = String::new();
    for (i, h) in hits.iter().enumerate() {
        out.push_str(&format!(
            "{}. {} · {} · {} · {}\n   {}\n",
            i + 1,
            time::date(h.at, cfg.tz_hours),
            cfg.project_name(&h.project),
            h.origin,
            h.src,
            h.snippet.split_whitespace().collect::<Vec<_>>().join(" ")
        ));
        out.push_str(&format!("   id: {}\n", h.id));
        let sealed: Vec<String> = h.seals.iter().map(|(e, s)| format!("{e} {s}")).collect();
        let rest: Vec<&str> = h
            .entities
            .iter()
            .filter(|e| !h.seals.iter().any(|(s, _)| s == *e))
            .take(6)
            .map(String::as_str)
            .collect();
        if !sealed.is_empty() {
            out.push_str(&format!("   conferido: {}\n", sealed.join(" · ")));
        }
        if !rest.is_empty() {
            out.push_str(&format!("   entidades: {}\n", rest.join(" · ")));
        }
    }
    out
}

pub fn entity_text(cfg: &Config, found: &Found) -> String {
    match found {
        Ok((e, hits)) => {
            let mut facts = String::new();
            if !e.facts.is_empty() {
                facts.push_str("fatos:\n");
                for (f, seal) in &e.facts {
                    facts.push_str(&format!(
                        "  {} · {} · {} · {}\n",
                        time::date(f.valid_from, cfg.tz_hours),
                        f.kind,
                        f.origin,
                        f.text
                    ));
                    if let Some(s) = seal {
                        facts.push_str(&format!("    conferido: {s}\n"));
                    }
                }
                facts.push_str("rodadas:\n");
            }
            format!(
                "{} · {} menções · de {} a {} · estabilidade {:.2}\n{facts}{}",
                e.id,
                e.uses,
                time::date(e.first_seen, cfg.tz_hours),
                time::date(e.last_seen, cfg.tz_hours),
                e.stability,
                hits_text(cfg, hits)
            )
        }
        Err(c) if c.is_empty() => "entidade desconhecida.\n".into(),
        Err(c) => format!("ambígua; use uma destas:\n  {}\n", c.join("\n  ")),
    }
}

pub fn entity_json(cfg: &Config, found: &Found) -> Value {
    match found {
        Ok((e, hits)) => json!({
            "entidade": e.id, "mencoes": e.uses, "primeira": time::date(e.first_seen, cfg.tz_hours),
            "ultima": time::date(e.last_seen, cfg.tz_hours), "estabilidade": e.stability,
            "fatos": e.facts.iter().map(|(f, seal)| json!({
                "id": f.id, "tipo": f.kind, "texto": f.text, "origem": f.origin,
                "desde": time::date(f.valid_from, cfg.tz_hours), "fonte": f.source_ref,
                "hash": f.source_hash, "selo": seal,
            })).collect::<Vec<_>>(),
            "rodadas": hits_json(cfg, hits),
        }),
        Err(c) => json!({"entidade": null, "candidatas": c}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_keeps_the_words_that_count() {
        assert_eq!(
            fts_query("Qual PR corrigiu a tabela_pedidos? E a tabela_pedidos de novo").unwrap(),
            r#""pr" OR "corrigiu" OR "tabela_pedidos" OR "novo""#
        );
        assert_eq!(fts_query("o que é isso?"), None);
        assert_eq!(
            fts_query("e por quê?"),
            None,
            "a stopword ignora acento, como o FTS"
        );
        assert_eq!(fts_query("ação \"x\" -y"), Some(r#""ação""#.into()));
    }

    #[test]
    fn recall_cools_down_but_entities_do_not() {
        use crate::db::{self, Round};
        use crate::entities::Extractor;
        let dir = std::env::temp_dir().join(format!("leme-recall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            backend: crate::config::Backend::Claude,
            claude_dir: "/nada".into(),
            agy_dir: "/nada-agy".into(),
            agy_dir_set: false,
            conf_dir: dir.join("config"),
            data_dir: dir.clone(),
            rank: Rank {
                s_days: 14.0,
                floor: 0.0,
            },
            tz_hours: 0,
            repos: vec![],
            extractor: Extractor::new(&toml::Table::new(), &[], std::path::Path::new("/h"))
                .unwrap(),
            model: "sonnet".into(),
            effort: "low".into(),
            deep: Default::default(),
            strong: Default::default(),
            tasks: crate::config::TASKS
                .iter()
                .map(|(k, m, e)| (k.to_string(), m.to_string(), e.to_string()))
                .collect(),
            cards: Default::default(),
            links: Vec::new(),
        };
        let c = db::open(&cfg.db_path()).unwrap();
        let now = time::now_ms();
        let round = |id: &str, days: i64, text: &str| Round {
            ws: String::new(),
            id: id.into(),
            at: now - days * DAY_MS,
            origin: "sessão",
            session: "s".into(),
            project: "/src/loja".into(),
            src: format!("projects/s.jsonl:{days}"),
            text: text.into(),
        };
        for r in [
            round(
                "velha",
                120,
                "a fila duplicava pedidos; corrigido em https://github.com/acme/loja/pull/7 fila fila",
            ),
            round("nova", 2, "a fila de e-mails atrasou hoje"),
        ] {
            db::insert(&c, &r, &cfg.extractor.extract(&r.text), &cfg.extractor).unwrap();
        }
        let ids = |q: &str, s: f64| -> Vec<String> {
            let rank = Rank {
                s_days: s,
                floor: 0.0,
            };
            recall(&c, &cfg, q, 5, rank, false)
                .unwrap()
                .iter()
                .map(|h| h.src.clone())
                .collect()
        };
        // Sem recência ganha o BM25 (a velha fala mais de fila); com S = 14 dias, a recente.
        assert_eq!(ids("fila duplicada", 0.0)[0], "projects/s.jsonl:120");
        assert_eq!(ids("fila duplicada", 14.0)[0], "projects/s.jsonl:2");
        // Citar a entidade exata desliga a recência para as rodadas que a têm.
        assert_eq!(
            ids("fila https://github.com/acme/loja/pull/7", 14.0)[0],
            "projects/s.jsonl:120"
        );
        // entity casa pelo final e ignora a recência.
        let (info, hits) = entity(&c, &cfg, "pr:7", 5, false).unwrap().unwrap();
        assert_eq!((info.id.as_str(), hits.len()), ("pr:acme/loja#7", 1));
        assert!(hits[0].snippet.contains("pull/7"), "{}", hits[0].snippet);
        assert!(entity(&c, &cfg, "pr:8", 5, false).unwrap().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_centers_on_the_mention() {
        let t = format!(
            "{} a tabela_pedidos duplicou {}",
            "x ".repeat(200),
            "y ".repeat(200)
        );
        let w = window(&t, "tabela_pedidos", 60);
        assert!(
            w.starts_with('…') && w.ends_with('…') && w.contains("tabela_pedidos"),
            "{w}"
        );
    }
    /// A rodada que o operador marcou «não vale mais» não abre, e o cartão que ele escreveu é achado.
    #[test]
    fn marked_rounds_stay_closed_and_front_cards_are_found() {
        let cfg = crate::fronts::tests::config("recall-marcada");
        cfg.ensure_data_dir().unwrap();
        let cards = crate::fronts::cards_dir(&cfg);
        std::fs::create_dir_all(&cards).unwrap();
        std::fs::write(
            cards.join("faturas.md"),
            "# Faturas\nO lote de faturas fecha na sexta.\n",
        )
        .unwrap();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        crate::fronts::sync(&c, &cfg).unwrap();
        let found = cards_of(&c, "quando fecha o lote de faturas?").unwrap();
        assert!(
            found.contains("frente «faturas»") && found.contains("na sexta"),
            "{found}"
        );
        assert!(cards_of(&c, "kubernetes").unwrap().is_empty());

        c.execute(
            "INSERT INTO round(id, session, at, ws, origin, src, text) VALUES('r1','s1',1,'geral','terminal','x','o prazo é quinta')",
            [],
        )
        .unwrap();
        assert!(open(&c, &cfg, "r1").unwrap().unwrap().contains("quinta"));
        crate::db::invalidate(&c, "trecho", "r1", 2, false).unwrap();
        let shut = open(&c, &cfg, "r1").unwrap().unwrap();
        assert!(
            shut.contains("não vale mais") && !shut.contains("quinta"),
            "{shut}"
        );
        assert!(marked(&c).unwrap().contains("r1"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
