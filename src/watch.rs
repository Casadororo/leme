//! O vigia do `gh`: os PRs do operador que foram mergeados viram fatos `correção`, sem LLM
//! (`docs/desenho.md`, «Corrigido pela PR X»). `leme vigiar` roda uma passada; o chat roda a mesma
//! a cada 5 min.

use crate::Res;
use crate::config::Config;
use crate::db::{self, Event, Fact, Log};
use crate::redact::redact;
use crate::time::{self, DAY_MS, now_ms};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

/// Na primeira passada de um repositório, olha tantos dias para trás.
const FIRST_DAYS: i64 = 14;
/// O corpo do PR guardado no retrato, em bytes.
const MAX_BODY: usize = 4096;

pub struct Stats {
    pub repos: usize,
    /// O texto de cada fato novo.
    pub new: Vec<String>,
    pub failed: Vec<String>,
}

/// Uma passada: para cada repositório `dono/nome` do `repos.toml`, os PRs do operador mergeados
/// desde a passada anterior (na primeira, nos últimos 14 dias) que ainda não são fato viram um fato
/// `correção`, as chaves dele e um evento `merge` com o retrato do PR. `gh` roda o `gh` com os
/// argumentos dados e devolve a saída, ou `None` se falhar; os testes passam um falso.
pub fn pass(cfg: &Config, gh: impl Fn(&[&str]) -> Option<String>) -> Res<Stats> {
    cfg.ensure_data_dir()?;
    let mut conn = db::open(&cfg.db_path())?;
    let now = now_ms();
    let mut st = Stats {
        repos: 0,
        new: Vec::new(),
        failed: Vec::new(),
    };
    // A rede fica fora da transação: primeiro os retratos, depois a gravação.
    let mut found = Vec::new();
    let mut read = Vec::new(); // os repositórios lidos sem erro: o cursor deles avança
    for (repo, _) in cfg.repos.iter().filter(|(r, _)| r.contains('/')) {
        st.repos += 1;
        let key = format!("gh:{repo}");
        // Um dia de folga sobre a passada anterior cobre fuso e relógio; o que já é fato se pula.
        let since = match db::cursor(&conn, &key)?.0 {
            0 => now - FIRST_DAYS * DAY_MS,
            last => last as i64 - DAY_MS,
        };
        let search = format!("merged:>={}", time::date(since, 0));
        let list = gh(&[
            "pr",
            "list",
            "-R",
            repo,
            "--state",
            "merged",
            "--author",
            "@me",
            "--search",
            &search,
            "--json",
            "number,url,mergedAt",
            "--limit",
            "50",
        ]);
        let Some(Value::Array(prs)) = list.and_then(|s| serde_json::from_str(&s).ok()) else {
            st.failed.push(format!("{repo}: gh pr list falhou"));
            continue;
        };
        let mut ok = true;
        for pr in &prs {
            let (Some(url), Some(n)) = (pr["url"].as_str(), pr["number"].as_i64()) else {
                continue;
            };
            let merged = pr["mergedAt"].as_str().and_then(time::parse_iso_ms);
            if merged.is_none_or(|m| m < since) || known(&conn, url)? {
                continue;
            }
            let view = gh(&[
                "pr",
                "view",
                &n.to_string(),
                "-R",
                repo,
                "--json",
                "number,url,title,body,files,mergedAt,mergeCommit",
            ]);
            match view
                .and_then(|s| serde_json::from_str(&s).ok())
                .and_then(|v| snapshot(cfg, repo, &v, now))
            {
                Some(s) => found.push(s),
                None => {
                    st.failed.push(format!("{repo}#{n}: gh pr view falhou"));
                    ok = false;
                }
            }
        }
        if ok {
            read.push(key);
        }
    }

    // O log (a verdade) vai para o disco antes do banco. A transação pega a escrita logo, para duas
    // passadas ao mesmo tempo não gravarem o mesmo PR duas vezes.
    let mut log = Log::new(cfg.data_dir.join("log"));
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for (mut fact, ents, mut event) in found {
        if known(&tx, fact.source_ref.as_deref().unwrap_or_default())? {
            continue;
        }
        fact.id = db::next_id(&tx, "fact")?;
        event.id = db::next_id(&tx, "event")?;
        db::insert_fact(&tx, &fact, &ents, &cfg.extractor)?;
        db::insert_event(&tx, &event)?;
        log.append(fact.recorded_at, &fact.to_log(&ents))?;
        log.append(event.at, &event.to_log())?;
        st.new.push(fact.text);
    }
    for key in &read {
        db::set_cursor(&tx, key, now as u64, 0)?;
    }
    log.sync()?;
    tx.commit()?;
    Ok(st)
}

/// Se o PR já virou fato.
fn known(c: &Connection, url: &str) -> Res<bool> {
    Ok(
        c.prepare_cached("SELECT 1 FROM fact WHERE source_ref = ?1")?
            .exists([url])?,
    )
}

/// O fato, as chaves dele e o evento de um `gh pr view`; os ids ficam para a hora de gravar.
/// Título e corpo são redigidos antes de tudo.
fn snapshot(cfg: &Config, repo: &str, v: &Value, now: i64) -> Option<(Fact, Vec<String>, Event)> {
    let url = v["url"].as_str()?;
    let n = v["number"].as_i64()?;
    let merged_iso = v["mergedAt"].as_str()?;
    let merged = time::parse_iso_ms(merged_iso)?;
    let sha = v["mergeCommit"]["oid"].as_str()?;
    let title = redact(v["title"].as_str().unwrap_or_default()).into_owned();
    let body = redact(v["body"].as_str().unwrap_or_default()).into_owned();
    let files: Vec<&str> = v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["path"].as_str())
        .collect();
    // A URL dá a chave `pr:` (e `repo:`) na forma de sempre; o resto, os padrões da organização.
    let ents = cfg
        .extractor
        .extract(&format!("{url}\n{title}\n{body}\n{}", files.join("\n")));
    let fact = Fact {
        id: 0,
        kind: "correção".into(),
        text: format!(
            "PR {repo}#{n} «{title}» mergeada em {} ({})",
            time::date(merged, cfg.tz_hours),
            sha.get(..7).unwrap_or(sha)
        ),
        valid_from: merged,
        recorded_at: now,
        origin: "gh".into(),
        source_ref: Some(url.into()),
        source_hash: Some(sha.into()),
    };
    let event = Event {
        id: 0,
        ws: None,
        at: merged,
        kind: "merge".into(),
        ref_: url.into(),
        payload: json!({
            "number": n, "title": title, "body": &body[..body.floor_char_boundary(MAX_BODY)],
            "files": files, "mergedAt": merged_iso, "mergeCommit": sha,
        }),
    };
    Some((fact, ents, event))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::Extractor;
    use crate::recall;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_merge_becomes_one_fact_with_keys_and_event_and_survives_rebuild() {
        let root = std::env::temp_dir().join(format!("leme-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ents: toml::Table = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\"]"
            .parse()
            .unwrap();
        let repos = vec![("acme/loja".to_string(), PathBuf::from("/src/loja"))];
        let cfg = Config {
            claude_dir: root.join("claude"),
            conf_dir: root.join("config"),
            data_dir: root.join("data"),
            rank: recall::Rank {
                s_days: 14.0,
                floor: 0.0,
            },
            tz_hours: 0,
            extractor: Extractor::new(&ents, &repos, Path::new("/h")).unwrap(),
            repos,
            model: "sonnet".into(),
            effort: "low".into(),
            deep: Default::default(),
            tasks: crate::config::TASKS
                .iter()
                .map(|(k, m, e)| (k.to_string(), m.to_string(), e.to_string()))
                .collect(),
            cards: Default::default(),
            links: Vec::new(),
        };
        let now = now_ms();
        let noon = |ms: i64| format!("{}T12:00:00Z", time::date(ms, 0));
        let (fresh, old) = (noon(now - DAY_MS), noon(now - 30 * DAY_MS));
        let merged = time::parse_iso_ms(&fresh).unwrap();
        let url = "https://github.com/acme/loja/pull/12";
        let sha = format!("abc1234{}", "0".repeat(33));
        let token = format!("gh{}_{}", "p", "z".repeat(36));
        let calls = RefCell::new(Vec::new());
        let gh = |a: &[&str]| -> Option<String> {
            calls.borrow_mut().push(a.join(" "));
            match a[1] {
                "list" => Some(
                    json!([
                        {"number": 12, "url": url, "mergedAt": fresh},
                        {"number": 3, "url": "https://github.com/acme/loja/pull/3", "mergedAt": old},
                    ])
                    .to_string(),
                ),
                "view" if a[2] == "12" => Some(
                    json!({
                        "number": 12, "url": url,
                        "title": "Corrige a duplicação na tabela_pedidos",
                        "body": format!("A fila gravava duas vezes. Token colado: {token}\n{}", "x".repeat(5000)),
                        "files": [{"path": "vendor/pagamentos/app/models/pedido.rb"}, {"path": "db/schema.rb"}],
                        "mergedAt": fresh, "mergeCommit": {"oid": sha},
                    })
                    .to_string(),
                ),
                _ => None,
            }
        };

        // Primeira passada: só o PR dos últimos 14 dias vira fato, com chaves e evento.
        let st = pass(&cfg, gh).unwrap();
        assert!(st.failed.is_empty(), "{:?}", st.failed);
        let text = format!(
            "PR acme/loja#12 «Corrige a duplicação na tabela_pedidos» mergeada em {} (abc1234)",
            time::date(merged, 0)
        );
        assert_eq!(st.new, std::slice::from_ref(&text));
        assert!(calls.borrow()[0].contains(&format!(
            "--search merged:>={}",
            time::date(now - FIRST_DAYS * DAY_MS, 0)
        )));
        let c = db::open(&cfg.db_path()).unwrap();
        let facts = db::facts(&c, "tabela:tabela_pedidos", 5).unwrap();
        assert_eq!(facts.len(), 1);
        let f = &facts[0];
        assert_eq!(
            (f.kind.as_str(), f.origin.as_str(), f.text.as_str()),
            ("correção", "gh", text.as_str())
        );
        assert_eq!(f.valid_from, merged);
        assert_eq!(
            (f.source_ref.as_deref(), f.source_hash.as_deref()),
            (Some(url), Some(sha.as_str()))
        );
        let keys: Vec<String> = c
            .prepare("SELECT entity FROM fact_entity WHERE fact = ?1")
            .unwrap()
            .query_map([f.id], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for want in [
            "pr:acme/loja#12",
            "tabela:tabela_pedidos",
            "arquivo:vendor/pagamentos/app/models/pedido.rb",
            "arquivo:db/schema.rb",
        ] {
            assert!(keys.iter().any(|k| k == want), "faltou {want} em {keys:?}");
        }
        let (kind, reference, payload): (String, String, String) = c
            .query_row("SELECT kind, ref, payload FROM event", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!((kind.as_str(), reference.as_str()), ("merge", url));
        let p: Value = serde_json::from_str(&payload).unwrap();
        let body = p["body"].as_str().unwrap();
        assert!(body.len() <= MAX_BODY && body.contains("[redigido]") && !body.contains(&token));
        assert_eq!(p["files"][1], "db/schema.rb");
        assert_eq!(p["mergeCommit"], sha.as_str());
        // O fato vai no log do mês em que foi gravado; o evento, no mês do merge.
        let month = |ms: i64| {
            cfg.data_dir
                .join(format!("log/{}.jsonl", &time::date(ms, 0)[..7]))
        };
        let fact_log = std::fs::read_to_string(month(f.recorded_at)).unwrap();
        assert!(fact_log.contains("\"t\":\"fact\"") && !fact_log.contains(&token));
        assert!(
            std::fs::read_to_string(month(merged))
                .unwrap()
                .contains("\"t\":\"event\"")
        );
        // `leme entity` mostra o fato acima das rodadas.
        let found = recall::entity(&c, &cfg, "pr:12", 5, false).unwrap();
        let shown = recall::entity_text(&cfg, &found);
        assert!(shown.contains("fatos:") && shown.contains(&text), "{shown}");

        // Segunda passada: nada novo, nenhum `gh pr view`, e a janela parte da passada anterior.
        calls.borrow_mut().clear();
        assert!(pass(&cfg, gh).unwrap().new.is_empty());
        let second = calls.borrow().clone();
        assert_eq!(second.len(), 1, "{second:?}");
        assert!(second[0].contains(&format!(
            "--search merged:>={}",
            time::date(now - DAY_MS, 0)
        )));

        // O banco se refaz só a partir do log, com os mesmos ids, chaves, eventos e menções.
        let dump = |c: &Connection| -> Vec<String> {
            [
                "SELECT * FROM fact",
                "SELECT * FROM fact_entity ORDER BY fact, entity",
                "SELECT * FROM event",
                "SELECT * FROM entity ORDER BY id",
            ]
            .iter()
            .flat_map(|q| {
                let mut st = c.prepare(q).unwrap();
                let n = st.column_count();
                st.query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect::<Vec<_>>()
            })
            .collect()
        };
        let before = dump(&c);
        drop(c);
        assert_eq!(
            db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor).unwrap(),
            (0, 1, 1)
        );
        assert_eq!(dump(&db::open(&cfg.db_path()).unwrap()), before);
        assert!(pass(&cfg, gh).unwrap().new.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
