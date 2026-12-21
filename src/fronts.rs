//! Frentes: um assunto por cartão, escrito à mão em `~/.local/share/leme/cards/<frente>.md`.
//!
//! O cartão é a fonte; `ws`, `ws_entity` e `ws_fts` são derivados dele e das rodadas da frente, e
//! se recalculam a cada `sync`. Nada aqui chama modelo.

use crate::config::Config;
use crate::time::{self, DAY_MS};
use crate::{Res, db};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::path::PathBuf;

pub const GERAL: &str = "geral";
const IDLE_DAYS: i64 = 7;
const ARCHIVE_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    Ativa,
    Ociosa,
    Arquivada,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Ativa => "ativa",
            State::Ociosa => "ociosa",
            State::Arquivada => "arquivada",
        }
    }

    pub fn of(last_active: i64, now: i64) -> State {
        match (now - last_active) / DAY_MS {
            d if d >= ARCHIVE_DAYS => State::Arquivada,
            d if d >= IDLE_DAYS => State::Ociosa,
            _ => State::Ativa,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Front {
    pub id: String,
    pub name: String,
    pub state: State,
    pub last_active: i64,
}

pub fn cards_dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("cards")
}

const TEMPLATE: &str = "# {nome}

## Objetivo

## Estado

(até 1.200 caracteres: onde a frente está agora)

## PRs e cards abertos

## Entidades

(as chaves desta frente, uma por linha, como tipo:valor; o que o texto citar também conta)

## Decisões

(as últimas 5, com a data)

## Ligações
";

/// Cria o cartão de uma frente nova a partir do modelo; devolve o caminho e se foi criado agora.
pub fn create(cfg: &Config, id: &str) -> Res<(PathBuf, bool)> {
    let id = slug(id);
    if id.is_empty() {
        return Err("nome de frente vazio".into());
    }
    let dir = cards_dir(cfg);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{id}.md"));
    if path.exists() {
        return Ok((path, false));
    }
    std::fs::write(&path, TEMPLATE.replace("{nome}", &id))?;
    Ok((path, true))
}

/// `Minha Frente!` → `minha-frente`.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// As frentes ligadas a `ws` pelo `links.toml`, com o porquê, sem repetir.
pub fn linked(cfg: &Config, ws: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in cfg
        .links
        .iter()
        .filter(|l| l.fronts.iter().any(|f| f == ws))
    {
        for f in l.fronts.iter().filter(|f| *f != ws) {
            if !out.iter().any(|(o, _)| o == f) {
                out.push((f.clone(), l.why.clone()));
            }
        }
    }
    out
}

/// `modelo: opus` numa linha do cartão escolhe o modelo da frente.
pub fn model_of(card: &str) -> Option<&str> {
    card.lines()
        .find_map(|l| {
            l.trim()
                .trim_start_matches(['-', '*'])
                .trim()
                .strip_prefix("modelo:")
        })
        .map(str::trim)
        .filter(|m| !m.is_empty())
}

/// As chaves de um cartão: as linhas `tipo:valor` e tudo o que os padrões de entidade acham.
pub fn card_entities(cfg: &Config, card: &str) -> Vec<String> {
    let mut ents = cfg.extractor.extract(card);
    for line in card.lines() {
        let l = line.trim().trim_start_matches(['-', '*']).trim();
        if let Some((kind, val)) = l.split_once(':')
            && !kind.is_empty()
            && kind != "modelo"
            && kind.chars().all(|c| c.is_ascii_lowercase())
            && !val.is_empty()
            && !val.contains(char::is_whitespace)
            && !val.starts_with("//")
        {
            ents.push(l.to_string());
        }
    }
    ents.sort();
    ents.dedup();
    ents
}

/// Um canal ou um fio é o lugar onde se falou, não o assunto: só ensina a frente depois de tantas
/// rodadas dela (ou escrito no cartão). Um ou dois turnos, talvez na frente errada, não bastam.
const PLACE_ROUNDS: i64 = 3;

/// Lê os cartões e recalcula `ws`, `ws_entity` (cartão com peso 1; cada rodada da frente nos
/// últimos 30 dias soma 0,5, até 2) e `ws_fts`. A frente «geral» existe sempre.
pub fn sync(c: &Connection, cfg: &Config) -> Res<Vec<Front>> {
    let now = time::now_ms();
    let mut cards: Vec<(String, String, i64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(cards_dir(cfg)) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "md")
                && let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().into_owned())
            {
                let mtime = e
                    .metadata()?
                    .modified()?
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_millis() as i64;
                cards.push((slug(&stem), std::fs::read_to_string(&p)?, mtime));
            }
        }
    }
    if !cards.iter().any(|(id, _, _)| id == GERAL) {
        cards.push((GERAL.into(), String::new(), now));
    }
    cards.sort();
    // Varrer as rodadas leva segundos num banco grande: fica fora da transação, que só apaga e
    // regrava. Uma varredura para todas as frentes, não uma por frente.
    let last_turn: HashMap<String, i64> = c
        .prepare("SELECT ws, max(at) FROM round WHERE ws IS NOT NULL GROUP BY ws")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut from_rounds: HashMap<String, Vec<(String, f64)>> = HashMap::new();
    let mut st = c.prepare(
        "SELECT r.ws, re.entity, min(0.5 * count(*), 2.0) FROM round r
         JOIN round_entity re ON re.round = r.n
         WHERE r.ws IS NOT NULL AND r.at > ?1 GROUP BY r.ws, re.entity
         HAVING count(*) >= iif(re.entity LIKE 'canal:%' OR re.entity LIKE 'fio:%', ?2, 1)",
    )?;
    for row in st.query_map(params![now - ARCHIVE_DAYS * DAY_MS, PLACE_ROUNDS], |r| {
        Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?))
    })? {
        let (ws, e, w) = row?;
        from_rounds.entry(ws).or_default().push((e, w));
    }
    drop(st);
    // Apaga e refaz numa transação que pega a escrita no começo: dois núcleos (o app e a TUI) que
    // sincronizam juntos esperam um pelo outro, em vez de intercalar e bater na chave única.
    let tx = db::write(c)?;
    let c: &Connection = &tx;
    c.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS ws_fts USING fts5(id UNINDEXED, card,
           tokenize=\"unicode61 remove_diacritics 2 tokenchars '_'\");
         DELETE FROM ws_fts; DELETE FROM ws_entity;",
    )?;
    let mut fronts = Vec::new();
    for (id, card, mtime) in cards {
        let last_active = last_turn.get(&id).copied().unwrap_or(mtime);
        let state = if id == GERAL {
            State::Ativa
        } else {
            State::of(last_active, now)
        };
        let name = card
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .map_or(id.clone(), |n| n.trim().to_string());
        c.execute(
            "INSERT INTO ws(id, name, state, last_active, card_md) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, state = excluded.state,
               last_active = excluded.last_active, card_md = excluded.card_md",
            params![id, name, state.as_str(), last_active, card],
        )?;
        c.execute(
            "INSERT INTO ws_fts(id, card) VALUES(?1, ?2)",
            params![id, card],
        )?;
        for e in card_entities(cfg, &card) {
            c.execute(
                "INSERT INTO ws_entity(ws, entity, weight) VALUES(?1, ?2, 1.0)",
                params![id, e],
            )?;
        }
        for (e, w) in from_rounds.get(&id).into_iter().flatten() {
            c.execute(
                "INSERT INTO ws_entity(ws, entity, weight) VALUES(?1, ?2, ?3)
                 ON CONFLICT(ws, entity) DO UPDATE SET weight = weight + excluded.weight",
                params![id, e, w],
            )?;
        }
        fronts.push(Front {
            id,
            name,
            state,
            last_active,
        });
    }
    tx.commit()?;
    Ok(fronts)
}

/// A linha de índice do L1: as frentes que não estão arquivadas, com o estado e a última atividade.
pub fn index_line(fronts: &[Front], now: i64) -> String {
    let parts: Vec<String> = fronts
        .iter()
        .filter(|f| f.state != State::Arquivada)
        .map(|f| {
            if f.id == GERAL {
                f.id.clone()
            } else {
                format!(
                    "{} ({}, {})",
                    f.id,
                    f.state.as_str(),
                    ago(now - f.last_active)
                )
            }
        })
        .collect();
    format!("frentes: {}", parts.join(" · "))
}

/// `há 5 min`, `há 3 h`, `há 2 d`.
pub fn ago(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => "agora".into(),
        m if m < 60 => format!("há {m} min"),
        m if m < 48 * 60 => format!("há {} h", m / 60),
        m => format!("há {} d", m / (24 * 60)),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::entities::Extractor;
    use crate::recall::Rank;

    pub fn config(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("leme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("cards")).unwrap();
        let ents: toml::Table = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27"
            .parse()
            .unwrap();
        Config {
            backend: crate::config::Backend::Claude,
            claude_dir: "/nada".into(),
            agy_dir: "/nada-agy".into(),
            agy_dir_set: false,
            conf_dir: dir.join("config"),
            data_dir: dir,
            rank: Rank {
                s_days: 14.0,
                floor: 0.9,
            },
            tz_hours: 0,
            repos: vec![],
            extractor: Extractor::new(&ents, &[], std::path::Path::new("/h")).unwrap(),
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
        }
    }

    /// As ligadas de uma frente: todas as outras das ligações em que ela está, sem repetir, com o
    /// porquê da primeira; uma frente sem ligação não tem chip.
    #[test]
    fn linked_fronts_come_from_every_link_of_the_front() {
        use crate::config::Link;
        let mut cfg = config("ligadas");
        let link = |fronts: &[&str], why: &str| Link {
            fronts: fronts.iter().map(|f| f.to_string()).collect(),
            why: why.into(),
        };
        cfg.links = vec![
            link(&["pedidos", "fretes"], "a cotação lê a tabela_pedidos"),
            link(&["pedidos", "estoque", "fretes"], "a baixa de estoque"),
        ];
        let names = |ws: &str| -> Vec<(String, String)> { linked(&cfg, ws) };
        assert_eq!(
            names("pedidos"),
            [
                (
                    "fretes".to_string(),
                    "a cotação lê a tabela_pedidos".to_string()
                ),
                ("estoque".to_string(), "a baixa de estoque".to_string())
            ]
        );
        assert_eq!(names("estoque").len(), 2);
        assert!(names("geral").is_empty());
    }

    #[test]
    fn cards_become_fronts_with_keys_and_states() {
        let cfg = config("fronts");
        let (path, created) = create(&cfg, "Loja Pedidos").unwrap();
        assert!(created && path.ends_with("cards/loja-pedidos.md"));
        std::fs::write(&path, "# Pedidos duplicados\n\nA tabela_pedidos duplica.\n\n## Entidades\n\n- modulo:pagamentos\n- url: https://x\n").unwrap();
        assert!(!create(&cfg, "loja-pedidos").unwrap().1, "não sobrescreve");
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let fronts = sync(&c, &cfg).unwrap();
        let ids: Vec<&str> = fronts.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["geral", "loja-pedidos"]);
        assert_eq!(fronts[1].name, "Pedidos duplicados");
        let keys: Vec<String> = c
            .prepare("SELECT entity FROM ws_entity WHERE ws = 'loja-pedidos' ORDER BY entity")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(keys, ["modulo:pagamentos", "tabela:tabela_pedidos"]);
        let now = time::now_ms();
        assert_eq!(State::of(now - 8 * DAY_MS, now), State::Ociosa);
        assert_eq!(State::of(now - 31 * DAY_MS, now), State::Arquivada);
        assert_eq!(
            index_line(&fronts, now),
            "frentes: geral · loja-pedidos (ativa, agora)"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
