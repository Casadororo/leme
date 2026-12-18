//! O que vai ao cérebro além da mensagem: o L1 na primeira mensagem do processo e o L3 no fim de
//! cada uma (`docs/desenho.md`, «Contexto de um cérebro»). Sem modelo: só banco, cartão e selos.

use crate::config::Config;
use crate::fronts::{Front, index_line};
use crate::{Res, check, db, time};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// ~2 mil tokens de cartão; ~2 mil nos 6 últimos turnos: o L1 fica abaixo de 4,3 mil.
const CARD_MAX: usize = 6_000;
const TURN_MAX: usize = 1_600;
/// O último turno, que é onde a conversa está, cabe mais.
const LAST_TURN_MAX: usize = 3_600;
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

/// Os identificadores do texto que um corte não pode perder: link, `#123`, número de 4 dígitos ou
/// mais, `snake_case` e `caminho/arquivo.ext`; sem repetir, até 8.
fn identifiers(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s.split(|c: char| c.is_whitespace() || "()[]«»\"',;".contains(c)) {
        let w = w.trim_matches(|c: char| ".:!?*`".contains(c));
        let digits = w.chars().filter(char::is_ascii_digit).count();
        let id = w.starts_with("http")
            || (w.starts_with('#') && digits >= 1)
            || digits >= 4
            || (w.contains('_') && w.len() >= 6)
            || (w.contains('/') && w.contains('.') && w.len() >= 6);
        if id && w.len() <= 120 && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// Um turno que cabe em `max` caracteres sem cortar a informação do meio sem avisar: o começo (a
/// pergunta) e o fim (a conclusão) ficam, o meio vira «[…]», e os identificadores do que saiu (um
/// número de card, um link, uma tabela) vão numa linha, para o fio não depender de uma palavra.
pub fn squeeze(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (head, tail) = (max * 55 / 100, max * 30 / 100);
    let at = |i: usize| -> usize {
        // Corta numa fronteira de palavra para não deixar meia palavra.
        (i.saturating_sub(12)..=(i + 12).min(n))
            .rev()
            .find(|&j| j == n || chars.get(j).is_some_and(|c| c.is_whitespace()))
            .unwrap_or(i)
    };
    let (h, t) = (at(head), at(n - tail));
    let middle: String = chars[h..t].iter().collect();
    let ids = identifiers(&middle);
    let mut out: String = chars[..h].iter().collect();
    out.push_str(" […");
    if !ids.is_empty() {
        out.push_str(&format!(" no trecho cortado: {}", ids.join(" · ")));
    }
    out.push_str(" …] ");
    out.extend(&chars[t..]);
    out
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
        let last = turns.len() - 1;
        for (i, (at, text)) in turns.into_iter().enumerate() {
            let max = if i == last { LAST_TURN_MAX } else { TURN_MAX };
            out += &format!(
                "- {} · {}\n",
                time::minute(at, tz),
                squeeze(text.trim(), max)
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
            squeeze(msg.trim(), CARRY_MSG),
            squeeze(reply.trim(), CARRY_REPLY)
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
        // O que o operador mandou guardar vale pela palavra dele.
        let seal = match f.origin.as_str() {
            "operador" => crate::recall::kept_origin(&f),
            _ => pr
                .and_then(|pr| check::seals(&[pr.as_str()], "", 0, tz).pop())
                .map_or("sem selo".to_string(), |(_, s)| s),
        };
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

/// O assunto da mensagem é código ou dado de um repositório (consulta, tabela, arquivo, erro, PR,
/// teste…), o único em que as regras dele valem. Achar um card, lembrar de uma conversa ou responder
/// uma pergunta de status não carregam ~17 mil caracteres de regras que nunca vão ser lidas.
pub fn code_topic(msg: &str, ents: &[String]) -> bool {
    const WORDS: &[&str] = &[
        "sql",
        "query",
        "queries",
        "select",
        "consulta",
        "consultas",
        "tabela",
        "tabelas",
        "coluna",
        "banco",
        "schema",
        "migration",
        "migracao",
        "código",
        "codigo",
        "função",
        "funcao",
        "método",
        "metodo",
        "classe",
        "arquivo",
        "arquivos",
        "bug",
        "erro",
        "erros",
        "exception",
        "stacktrace",
        "endpoint",
        "rota",
        "controller",
        "model",
        "teste",
        "testes",
        "commit",
        "branch",
        "pr",
        "merge",
        "refator",
        "refatora",
        "implementa",
        "implementar",
        "deploy",
        "script",
        "relatório",
        "relatorio",
        "índice",
        "indice",
        "lento",
        "performance",
    ];
    let lower = msg.to_lowercase();
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|w| WORDS.contains(&w))
        || msg.contains('`')
        || ents.iter().any(|e| {
            ["tabela:", "arquivo:", "pr:", "branch:", "commit:"]
                .iter()
                .any(|p| e.starts_with(p))
        })
}

/// O teto de um arquivo de regras, e o de todas as regras de um turno (~2 mil e ~6 mil tokens).
const RULE_MAX: usize = 8_000;
const RULES_MAX: usize = 24_000;
/// Quantos arquivos de `.claude/rules/` a lista mostra.
const RULES_LISTED: usize = 40;

/// As regras dos repositórios que a mensagem ou a frente citam, quando o assunto é código
/// (`code_topic`; senão, nada), como o Claude Code as carrega da
/// pasta dele: o `CLAUDE.md` e o `CLAUDE.local.md` inteiros (com teto) e a lista de `.claude/rules/`
/// com a primeira linha de cada arquivo, que o cérebro lê inteiro com o Read quando o assunto pede.
/// O cérebro sobe na `run/` e nunca as veria. Das pastas extras das configurações vai o índice
/// (`CLAUDE.md`, `CLAUDE.local.md`, `index.md` ou o `README.md`). Cada arquivo vai a um processo de
/// cérebro uma vez e de novo só quando muda (`sent`, pela hora de mudança). Um repositório é citado
/// pela entidade `repo:`, pelo nome curto como palavra da mensagem, ou é o de mais peso da frente.
pub fn rules(
    c: &Connection,
    cfg: &Config,
    ws: &str,
    msg: &str,
    sent: &mut HashMap<PathBuf, SystemTime>,
) -> String {
    let lower = msg.to_lowercase();
    let words: Vec<&str> = lower
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '-' || ch == '_'))
        .collect();
    let ents = cfg.extractor.extract(msg);
    if !code_topic(msg, &ents) {
        return String::new();
    }
    let front: Option<String> = c
        .query_row(
            "SELECT substr(entity, 6) FROM ws_entity WHERE ws = ?1 AND entity LIKE 'repo:%'
             ORDER BY weight DESC LIMIT 1",
            [ws],
            |r| r.get(0),
        )
        .ok();
    let mut dirs: Vec<(String, PathBuf, &[&str])> = Vec::new();
    for (key, dir) in &cfg.repos {
        let short = key.rsplit('/').next().unwrap_or(key).to_lowercase();
        let named = ents.contains(&format!("repo:{key}"))
            || lower.contains(&key.to_lowercase())
            || words.contains(&short.as_str())
            || front.as_deref() == Some(key.as_str());
        if named && dir.is_dir() && !dirs.iter().any(|(_, d, _)| d == dir) {
            dirs.push((
                format!("do repositório {key}"),
                dir.clone(),
                &["CLAUDE.md", "CLAUDE.local.md"],
            ));
        }
    }
    for dir in cfg.extra_dirs() {
        dirs.push((
            "da pasta extra".into(),
            dir,
            &["CLAUDE.md", "CLAUDE.local.md", "index.md", "README.md"],
        ));
    }
    let mut out = String::new();
    for (what, dir, names) in dirs {
        let mut part = String::new();
        let mut indexed = false;
        for name in names {
            // Das pastas extras, o README só quando não há outro índice.
            if *name == "README.md" && indexed {
                continue;
            }
            let p = dir.join(name);
            let (Ok(text), Ok(at)) = (
                std::fs::read_to_string(&p),
                std::fs::metadata(&p).and_then(|m| m.modified()),
            ) else {
                continue;
            };
            indexed = true;
            if fresh(sent, &p, at) && !text.trim().is_empty() {
                part += &format!("\n### {}\n{}\n", p.display(), cut(text.trim(), RULE_MAX));
            }
        }
        let rdir = dir.join(".claude/rules");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&rdir)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.retain(|p| p.extension().is_some_and(|e| e == "md"));
        files.sort();
        // A lista vale como um arquivo só: muda quando a pasta ou um arquivo dela muda.
        let at = files
            .iter()
            .chain([&rdir])
            .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
            .max();
        if let Some(at) = at.filter(|_| !files.is_empty())
            && fresh(sent, &rdir, at)
        {
            part += &format!(
                "\n### {}/ (leia o arquivo inteiro quando o assunto pedir)\n",
                rdir.display()
            );
            for p in files.iter().take(RULES_LISTED) {
                let first = std::fs::read_to_string(p).unwrap_or_default();
                let first = first
                    .lines()
                    .map(|l| l.trim().trim_start_matches('#').trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or_default();
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                part += &format!("- {name}: {}\n", cut(first, 160));
            }
        }
        if part.is_empty() {
            continue;
        }
        if out.chars().count() + part.chars().count() > RULES_MAX {
            // Passou do teto: o que ficou fora volta no próximo turno que citar a pasta.
            sent.retain(|p, _| !p.starts_with(&dir));
            out += &format!(
                "\n(as regras de {} não couberam: leia os arquivos)\n",
                dir.display()
            );
            continue;
        }
        out += &format!(
            "\n[leme · regras {what} ({}): valem para o que você produzir sobre ela]{part}",
            dir.display()
        );
    }
    crate::redact::redact(&out).into_owned()
}

/// O arquivo não foi a este cérebro, ou mudou desde então; anota que vai agora.
fn fresh(sent: &mut HashMap<PathBuf, SystemTime>, p: &Path, at: SystemTime) -> bool {
    sent.insert(p.to_path_buf(), at).is_none_or(|was| was != at)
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
                squeeze(text.trim(), TURN_MAX)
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

    /// As regras do repositório que a mensagem cita (pelo nome curto) ou que é o da frente: o
    /// CLAUDE.md, o CLAUDE.local.md e a lista de `.claude/rules/` com a primeira linha, uma vez por
    /// cérebro e de novo só o arquivo que mudou; o índice das pastas extras; os segredos redigidos.
    #[test]
    fn rules_go_once_and_again_when_they_change() {
        let mut cfg = config("regras");
        let loja = cfg.data_dir.join("loja");
        std::fs::create_dir_all(loja.join(".claude/rules")).unwrap();
        std::fs::write(loja.join("CLAUDE.md"), "Regras gerais da loja.").unwrap();
        let local = loja.join("CLAUDE.local.md");
        std::fs::write(&local, "## Consulta genérica\nSem UNION. senha=abc123").unwrap();
        std::fs::write(
            loja.join(".claude/rules/sql.md"),
            "\n# SQL: sem HAVING\nresto",
        )
        .unwrap();
        std::fs::write(loja.join(".claude/rules/nota.txt"), "não é regra").unwrap();
        cfg.repos = vec![("acme/loja".into(), loja.clone())];
        let notas = cfg.data_dir.join("notas");
        std::fs::create_dir_all(&notas).unwrap();
        std::fs::write(notas.join("index.md"), "Índice: consultas que funcionaram.").unwrap();
        std::fs::write(notas.join("README.md"), "não vai: já há índice").unwrap();
        let s = crate::settings::Settings {
            folders: vec![notas.display().to_string()],
            ..Default::default()
        };
        crate::settings::save(&cfg.conf_dir, s).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();

        let mut sent = HashMap::new();
        let out = rules(
            &c,
            &cfg,
            "bi",
            "gera uma consulta genérica da loja",
            &mut sent,
        );
        let l = loja.display();
        for part in [
            format!(
                "[leme · regras do repositório acme/loja ({l}): valem para o que você produzir sobre ela]"
            ),
            format!("### {l}/CLAUDE.md\nRegras gerais da loja."),
            format!("### {l}/CLAUDE.local.md\n## Consulta genérica\nSem UNION. senha=[redigido]"),
            format!(
                "### {l}/.claude/rules/ (leia o arquivo inteiro quando o assunto pedir)\n- sql.md: SQL: sem HAVING\n"
            ),
            format!(
                "### {}/index.md\nÍndice: consultas que funcionaram.",
                notas.display()
            ),
        ] {
            assert!(out.contains(&part), "faltou {part} em {out}");
        }
        assert!(
            !out.contains("nota.txt") && !out.contains("README"),
            "{out}"
        );
        // Já foi a este cérebro: nada de novo.
        assert_eq!(
            rules(&c, &cfg, "bi", "e a consulta da loja?", &mut sent),
            ""
        );
        // Mudou um arquivo: só ele volta.
        std::fs::write(&local, "## Consulta genérica\nSem UNION, sem HAVING.").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&local)
            .unwrap()
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(5))
            .unwrap();
        let out = rules(&c, &cfg, "bi", "e a consulta da loja?", &mut sent);
        assert!(
            out.contains("Sem UNION, sem HAVING.") && !out.contains("CLAUDE.md\n"),
            "{out}"
        );
        // Mensagem que não é de código (achar um card, lembrar, status): nenhuma regra entra, nem a
        // da loja citada.
        for msg in [
            "e o frete?",
            "acha o card da loja que fala do supertoken",
            "e a loja?",
        ] {
            assert_eq!(rules(&c, &cfg, "bi", msg, &mut HashMap::new()), "", "{msg}");
        }
        // Outro cérebro, assunto de código sem a loja: só o índice da pasta extra.
        let out = rules(&c, &cfg, "bi", "e a tabela do frete?", &mut HashMap::new());
        assert!(
            out.contains("index.md") && !out.contains("acme/loja"),
            "{out}"
        );
        // A frente cujo repositório é a loja leva as regras dela sem a mensagem citar.
        c.execute(
            "INSERT INTO ws_entity(ws, entity, weight) VALUES('pedidos', 'repo:acme/loja', 1.0)",
            [],
        )
        .unwrap();
        assert_eq!(
            rules(&c, &cfg, "pedidos", "e agora?", &mut HashMap::new()),
            ""
        );
        let out = rules(&c, &cfg, "pedidos", "e o erro agora?", &mut HashMap::new());
        assert!(out.contains("CLAUDE.local.md"), "{out}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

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

    /// O corte do fio não perde o meio sem avisar: começo e fim ficam, e o número do card que estava
    /// no meio vai numa linha. Doze turnos longos, o último com o dobro de espaço.
    #[test]
    fn a_long_conversation_keeps_the_thread_ids_after_the_cut() {
        let long = |n: usize| {
            format!(
                "olha a pergunta {n}. {} criei o card 18072 em https://boards.example/c/18072 e a tabela_pedidos {} fecho com a conclusão {n}.",
                "texto de enchimento ".repeat(60),
                "mais enchimento ".repeat(60)
            )
        };
        for n in 1..=12 {
            let t = squeeze(&long(n), TURN_MAX);
            assert!(
                t.chars().count() < TURN_MAX + 160,
                "{n}: {}",
                t.chars().count()
            );
            assert!(t.starts_with(&format!("olha a pergunta {n}.")), "{t}");
            assert!(t.ends_with(&format!("conclusão {n}.")), "{t}");
            assert!(
                t.contains("18072")
                    && t.contains("tabela_pedidos")
                    && t.contains("https://boards.example/c/18072"),
                "{t}"
            );
        }
        // Cabendo, não mexe.
        assert_eq!(squeeze("curto", 100), "curto");
    }
}
