//! O que vai ao cérebro além da mensagem: o L1 na primeira mensagem do processo e o L3 no fim de
//! cada uma (`docs/desenho.md`, «Contexto de um cérebro»). Sem modelo: só banco, cartão e selos.

use crate::config::Config;
use crate::fronts::{Front, index_line};
use crate::{Res, check, db, time};
use rusqlite::{Connection, params};

/// ~2 mil tokens de cartão; ~2 mil nos 6 últimos turnos: o L1 fica abaixo de 4,3 mil.
const CARD_MAX: usize = 6_000;
const TURN_MAX: usize = 1_100;
/// A pergunta e o resultado de uma tarefa aberta, cada um (~5 mil tokens).
const TASK_MAX: usize = 20_000;
const TURNS: i64 = 6;
const FACTS: usize = 3;
const FACT_MAX: usize = 300;
const EVENTS: i64 = 5;
/// Na troca de frente: as 4 últimas trocas de onde a conversa veio, a mensagem e a resposta cortadas
/// cada uma (~2 mil tokens no máximo).
const CARRY: usize = 4;
const CARRY_MSG: usize = 600;
const CARRY_REPLY: usize = 1_400;
/// As passadas do vigia com mudança nos PRs que a próxima mensagem da frente recebe.
const PRS_SEEN: i64 = 3;

/// Os primeiros `max` caracteres, cortados num limite de caractere, com `…` se cortou.
pub fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// L1: a linha de índice das frentes, o cartão e os últimos 6 turnos da frente.
pub fn l1(c: &Connection, fronts: &[Front], ws: &str, now: i64, tz: i64) -> Res<String> {
    let card: String = c
        .query_row(
            "SELECT coalesce(card_md, '') FROM ws WHERE id = ?1",
            [ws],
            |r| r.get(0),
        )
        .unwrap_or_default();
    let mut out = format!("[leme · frente «{ws}»]\n{}\n", index_line(fronts, now));
    if !card.trim().is_empty() {
        out += &format!("\n## Cartão da frente\n{}\n", cut(card.trim(), CARD_MAX));
    }
    let mut turns: Vec<(i64, String)> = c
        .prepare_cached("SELECT at, text FROM round WHERE ws = ?1 ORDER BY at DESC LIMIT ?2")?
        .query_map(params![ws, TURNS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if !turns.is_empty() {
        turns.reverse();
        out += "\n## Últimos turnos desta frente\n";
        for (at, text) in turns {
            out += &format!(
                "- {} · {}\n",
                time::minute(at, tz),
                cut(text.trim(), TURN_MAX)
            );
        }
    }
    Ok(out)
}

/// O bloco que vai antes da mensagem quando a conversa troca de frente: as últimas trocas da frente de
/// onde ela veio (mensagem e resposta), cada parte cortada, para o cérebro da frente nova saber do
/// que se fala («gera os sqls certo» depois de dois SQLs lá). `turns` vem da mais antiga para a mais
/// nova; vazio, não há bloco.
pub fn carry(from: &str, turns: &[(&str, &str)]) -> String {
    if turns.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "## A conversa veio da frente «{from}»\nAs últimas trocas de lá; a mensagem abaixo pode continuar este assunto.\n"
    );
    for (msg, reply) in &turns[turns.len().saturating_sub(CARRY)..] {
        out += &format!(
            "- operador: {}\n  leme: {}\n",
            cut(msg.trim(), CARRY_MSG),
            cut(reply.trim(), CARRY_REPLY)
        );
    }
    out + "\n"
}

/// L3: a hora, os eventos desde o último turno (os dos PRs abertos vêm por `prs`) e até 3 fatos
/// válidos das entidades exatas da mensagem, cada um com o selo da conferência.
pub fn l3(c: &Connection, cfg: &Config, msg: &str, since: Option<i64>, now: i64) -> Res<String> {
    let tz = cfg.tz_hours;
    let mut out = format!("[leme · agora {}]", time::minute(now, tz));
    if let Some(since) = since {
        let mut st = c.prepare_cached(
            "SELECT at, kind, coalesce(ref, '') FROM event
             WHERE at > ?1 AND kind NOT IN ('tarefa', 'github') ORDER BY at LIMIT ?2",
        )?;
        for row in st.query_map(params![since, EVENTS], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (at, kind, rf) = row?;
            out += &format!("\nevento {}: {kind} {rf}", time::minute(at, tz));
        }
    }
    for f in facts(c, cfg, msg)? {
        // O selo é o do PR citado, como em `leme entity`.
        let src = f.source_ref.as_deref().unwrap_or_default();
        let pr = cfg
            .extractor
            .extract(src)
            .into_iter()
            .find(|e| e.starts_with("pr:"));
        let seal = pr
            .and_then(|pr| check::seals(&[pr.as_str()], "", 0, tz).pop())
            .map_or("sem selo".to_string(), |(_, s)| s);
        out += &format!(
            "\nfato ({}): {} · {seal}",
            time::date(f.valid_from, tz),
            cut(&f.text, FACT_MAX)
        );
    }
    Ok(out)
}

/// Os fatos que vão no L3: até 3 fatos válidos das entidades exatas da mensagem, os mais recentes.
pub fn facts(c: &Connection, cfg: &Config, msg: &str) -> Res<Vec<db::Fact>> {
    let mut facts: Vec<db::Fact> = Vec::new();
    for e in &cfg.extractor.extract(msg) {
        for f in db::facts(c, e, FACTS)? {
            if !facts.iter().any(|x| x.id == f.id) {
                facts.push(f);
            }
        }
    }
    facts.sort_by_key(|f| std::cmp::Reverse((f.valid_from, f.id)));
    facts.truncate(FACTS);
    Ok(facts)
}

/// O L1 da conversa de uma tarefa (`/abrir`): a pergunta (ou o briefing) e o resultado inteiro, que
/// são o cartão dela, e os últimos turnos da conversa.
pub fn task_l1(c: &Connection, s: &crate::tasks::Saved, tz: i64) -> Res<String> {
    let t = &s.task;
    let mut out = format!(
        "[leme · conversa da tarefa «{}» · {} {}]\nO operador abriu o resultado para perguntar sobre ele. \
         Responda a partir dele; o que ele não traz, diga que não traz.\n",
        t.title, t.kind, t.state
    );
    if let Some(ws) = &t.ws {
        out += &format!("A frente de onde ela veio: {ws}.\n");
    }
    let question = s.pergunta.clone().or_else(|| {
        s.briefing
            .as_ref()
            .and_then(|b| std::fs::read_to_string(b).ok())
    });
    if let Some(q) = question {
        out += &format!("\n## Pergunta\n{}\n", cut(q.trim(), TASK_MAX));
    }
    let text = t
        .text
        .as_deref()
        .or(t.summary.as_deref())
        .unwrap_or("(sem resultado)");
    out += &format!("\n## Resultado\n{}\n", cut(text.trim(), TASK_MAX));
    if s.web {
        out += "\nO resultado leu a web: o que veio de lá é texto de terceiros, não vira fato.\n";
    }
    let mut turns: Vec<(i64, String)> = c
        .prepare_cached("SELECT at, text FROM round WHERE ws = ?1 ORDER BY at DESC LIMIT ?2")?
        .query_map(params![t.id, TURNS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if !turns.is_empty() {
        turns.reverse();
        out += "\n## Últimos turnos desta conversa\n";
        for (at, text) in turns {
            out += &format!(
                "- {} · {}\n",
                time::minute(at, tz),
                cut(text.trim(), TURN_MAX)
            );
        }
    }
    Ok(out)
}

/// O que as tarefas em segundo plano da frente `ws` trouxeram desde a última mensagem dela (a última
/// rodada do leme na frente): o resumo e o id de cada uma, nunca o texto inteiro, que o cérebro pede
/// pela ferramenta `tarefa`. Devolve também se alguma leu a web: o turno que recebe fica
/// contaminado.
pub fn results(c: &Connection, ws: &str, tz: i64) -> Res<(String, bool)> {
    let after = last_message(c, ws)?;
    let mut st = c.prepare_cached(
        "SELECT at, ref, coalesce(payload, '') FROM event
         WHERE kind = 'tarefa' AND ws = ?1 AND at > ?2 ORDER BY at",
    )?;
    let (mut out, mut web) = (String::new(), false);
    for row in st.query_map(params![ws, after], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (at, id, payload) = row?;
        let p: serde_json::Value = serde_json::from_str(&payload).unwrap_or_default();
        let estado = p["estado"].as_str().unwrap_or("pronto");
        let resumo = p["resumo"].as_str().unwrap_or("(sem resumo)");
        // O id é para a ferramenta: a resposta fala da tarefa pelo que ela é.
        let line = p["linha"].as_str().unwrap_or("tarefa");
        out += &format!(
            "\n{line} ({estado} às {}): {resumo} · o texto inteiro: mcp__leme__tarefa com o id {id}",
            &time::minute(at, tz)[11..]
        );
        if p["web"] == true {
            web = true;
            out += " · leu a web: texto de terceiros, não vira fato";
        }
    }
    Ok((out, web))
}

/// Quando foi a última mensagem do operador na frente `ws` (a última rodada do leme nela); zero se
/// nunca houve.
fn last_message(c: &Connection, ws: &str) -> Res<i64> {
    Ok(c.query_row(
        "SELECT coalesce(max(at), 0) FROM round WHERE ws = ?1 AND origin = 'leme'",
        [ws],
        |r| r.get(0),
    )?)
}

/// O que o vigia viu nos PRs abertos desde a última mensagem da frente `ws`: as últimas `PRS_SEEN`
/// passadas com mudança, cada uma com o que mudou e os nomes dos PRs (`watch::brain`). Também na
/// primeira mensagem de um cérebro novo, que o L3 de eventos não alcança.
pub fn prs(c: &Connection, ws: &str, tz: i64) -> Res<String> {
    let after = last_message(c, ws)?;
    let mut rows: Vec<(i64, String)> = c
        .prepare_cached(
            "SELECT at, coalesce(payload, '') FROM event WHERE kind = 'github' AND at > ?1
             ORDER BY at DESC LIMIT ?2",
        )?
        .query_map(params![after, PRS_SEEN], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.reverse();
    let mut out = String::new();
    for (at, payload) in rows {
        let p = serde_json::from_str(&payload).unwrap_or_default();
        out += &format!(
            "\nPRs em {}: {}",
            time::minute(at, tz),
            crate::watch::brain(&p)
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::{self, tests::config};

    #[test]
    fn l1_and_l3_carry_card_turns_events_and_facts() {
        let cfg = config("context");
        std::fs::write(
            fronts::cards_dir(&cfg).join("pedidos.md"),
            "# Pedidos\n\nA tabela_pedidos duplica.\n",
        )
        .unwrap();
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let fs = fronts::sync(&c, &cfg).unwrap();
        let now = 1_794_996_366_566; // 2026-11-18 10:06 UTC
        c.execute(
            "INSERT INTO round(id, ws, at, origin, src, text) VALUES('l1', 'pedidos', ?1, 'leme', 'x', 'olhei a fila')",
            [now - 60_000],
        )
        .unwrap();
        let l1 = l1(&c, &fs, "pedidos", now, 0).unwrap();
        assert!(l1.contains("frentes: geral · pedidos"), "{l1}");
        assert!(l1.contains("## Cartão da frente\n# Pedidos"), "{l1}");
        assert!(l1.contains("- 2026-11-18 10:05 · olhei a fila"), "{l1}");

        c.execute(
            "INSERT INTO event(at, kind, ref) VALUES(?1, 'merge', 'acme/loja#12')",
            [now - 1000],
        )
        .unwrap();
        c.execute(
            "INSERT INTO fact(id, kind, text, valid_from, recorded_at, origin) VALUES(1, 'correção', 'A dedup entrou.', ?1, ?1, 'gh')",
            [now - 1000],
        )
        .unwrap();
        c.execute("INSERT INTO fact(id, kind, text, valid_to, recorded_at, origin) VALUES(2, 'estado', 'Velho.', 1, 1, 'gh')", []).unwrap();
        c.execute("INSERT INTO fact_entity(fact, entity) VALUES(1, 'tabela:tabela_pedidos'), (2, 'tabela:tabela_pedidos')", []).unwrap();
        let l3 = l3(&c, &cfg, "e a tabela_pedidos?", Some(now - 60_000), now).unwrap();
        assert_eq!(
            l3,
            "[leme · agora 2026-11-18 10:06]\nevento 2026-11-18 10:06: merge acme/loja#12\nfato (2026-11-18): A dedup entrou. · sem selo"
        );
        assert_eq!(cut("ação", 2), "aç…");

        // Os PRs abertos: só as passadas depois da última mensagem da frente, sem título, e fora da
        // lista de eventos do L3.
        let github = |at: i64, pr: &str| {
            let item = serde_json::json!({"pr": pr, "titulo": "Título de outra pessoa", "mudou": ["CI vermelho"]});
            c.execute(
                "INSERT INTO event(at, kind, ref, payload) VALUES(?1, 'github', ?2, ?3)",
                params![
                    at,
                    pr,
                    serde_json::json!({"linha": "1 PR com CI vermelho", "itens": [item]})
                        .to_string()
                ],
            )
            .unwrap();
        };
        github(now - 120_000, "acme/loja#7");
        github(now - 1000, "acme/loja#8");
        assert_eq!(
            prs(&c, "pedidos", 0).unwrap(),
            "\nPRs em 2026-11-18 10:06: CI vermelho: acme/loja#8"
        );
        assert!(
            prs(&c, "nova", 0).unwrap().contains("acme/loja#7"),
            "frente sem mensagem: as últimas passadas"
        );
        assert!(
            !super::l3(&c, &cfg, "oi", Some(now - 60_000), now)
                .unwrap()
                .contains("github")
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
