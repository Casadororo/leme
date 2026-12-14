//! `leme eval`: recall@5 nas perguntas reais de `~/.local/share/leme/eval/perguntas.jsonl`
//! (fora do repositório) e a latência de `recall` e `entity`.

use crate::config::Config;
use crate::recall;
use crate::{Res, time};
use rusqlite::Connection;
use serde_json::Value;
use std::time::Instant;

/// `history.jsonl:12` cai em `history.jsonl:12`; `a.jsonl:7` cai em `a.jsonl:5-9`.
pub fn covers(src: &str, fonte: &str) -> bool {
    let (Some((sf, range)), Some((ff, line))) = (src.rsplit_once(':'), fonte.rsplit_once(':'))
    else {
        return false;
    };
    let Ok(line) = line.parse::<u64>() else {
        return false;
    };
    let (a, b) = range.split_once('-').unwrap_or((range, range));
    sf == ff
        && matches!((a.parse::<u64>(), b.parse::<u64>()), (Ok(a), Ok(b)) if a <= line && line <= b)
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "–".into()
    } else {
        format!("{}/{} ({:.0}%)", n, d, 100.0 * n as f64 / d as f64)
    }
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(((v.len() as f64 - 1.0) * q).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

pub fn run(c: &Connection, cfg: &Config, rank: recall::Rank, k: usize) -> Res<String> {
    let path = cfg.data_dir.join("eval/perguntas.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let qs: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let strs = |q: &Value, key: &str| -> Vec<String> {
        q[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_lowercase))
            .collect()
    };
    let mut lat = Vec::new();
    let (mut hit, mut old_hit, mut old_n) = (0, 0, 0);
    let mut misses = Vec::new();
    for q in &qs {
        let t = Instant::now();
        let hits = recall::recall(
            c,
            cfg,
            q["pergunta"].as_str().unwrap_or_default(),
            k,
            rank,
            false,
        )?;
        lat.push(t.elapsed().as_secs_f64() * 1000.0);
        let (fontes, esperado) = (strs(q, "fontes"), strs(q, "esperado"));
        let mut ok = false;
        for h in &hits {
            let body: String =
                c.query_row("SELECT lower(text) FROM round WHERE n = ?1", [h.n], |r| {
                    r.get(0)
                })?;
            if fontes.iter().any(|f| covers(&h.src.to_lowercase(), f))
                || esperado.iter().any(|e| body.contains(e.as_str()))
            {
                ok = true;
                break;
            }
        }
        let old = fontes.iter().any(|f| f.starts_with("history.jsonl"));
        old_n += usize::from(old);
        old_hit += usize::from(ok && old);
        hit += usize::from(ok);
        if !ok {
            misses.push(q["id"].as_str().unwrap_or("?").to_string());
        }
    }
    // Latência de `entity`: as 50 entidades mais citadas.
    let ids: Vec<String> = c
        .prepare("SELECT id FROM entity ORDER BY uses DESC LIMIT 50")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut ent_lat = Vec::new();
    for id in &ids {
        let t = Instant::now();
        let _ = recall::entity(c, cfg, id, 5, false)?;
        ent_lat.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let rounds: i64 = c.query_row("SELECT count(*) FROM round", [], |r| r.get(0))?;
    let s = if rank.s_days > 0.0 {
        format!("S = {} dias, piso {}", rank.s_days, rank.floor)
    } else {
        "sem recência".into()
    };
    Ok(format!(
        "recall@{k} ({s}): {}\n  só no history.jsonl (antigas): {}\n  dos transcripts (recentes): {}\n\
         latência recall: p50 {:.1} ms · p95 {:.1} ms ({} perguntas)\n\
         latência entity: p50 {:.1} ms · p95 {:.1} ms ({} entidades)\n\
         banco: {} rodadas · avaliado em {}\nerradas: {}\n",
        pct(hit, qs.len()),
        pct(old_hit, old_n),
        pct(hit - old_hit, qs.len() - old_n),
        quantile(&mut lat, 0.5),
        quantile(&mut lat, 0.95),
        qs.len(),
        quantile(&mut ent_lat, 0.5),
        quantile(&mut ent_lat, 0.95),
        ids.len(),
        rounds,
        time::date(time::now_ms(), cfg.tz_hours),
        if misses.is_empty() {
            "nenhuma".into()
        } else {
            misses.join(" ")
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::covers;

    #[test]
    fn citation_covers_line() {
        assert!(covers("projects/a/s.jsonl:5-9", "projects/a/s.jsonl:7"));
        assert!(covers("history.jsonl:12", "history.jsonl:12"));
        assert!(!covers("projects/a/s.jsonl:5-9", "projects/a/s.jsonl:10"));
        assert!(!covers("projects/a/t.jsonl:5-9", "projects/a/s.jsonl:7"));
    }
}
