//! O vigia do `gh`, uma busca GraphQL por passada: `leme vigiar` roda uma, o chat roda a mesma a
//! cada 5 min.
//!
//! - Os PRs do operador mergeados viram fatos `correção`, sem LLM (`docs/desenho.md`, «Corrigido pela
//!   PR X»).
//! - Nos PRs abertos dele (os que os trabalhos do leme abriram entre eles: o trabalho roda num
//!   repositório do `repos.toml` com o login do operador) e nos que pedem review a ele, o que mudou
//!   desde a passada anterior vira um evento `github`, uma linha agrupada só: o CI que ficou vermelho
//!   ou voltou ao verde, o review pedido ou recebido, o conflito com a base. Nada vira ação.
//! - Na primeira passada do dia depois de o leme ficar fechado (a anterior foi num dia antes e há
//!   mais de `QUIET`), um evento `resumo` diz numa linha o que essa passada achou desde a anterior:
//!   os merges e o que mudou nos PRs abertos. A conversa mostra só ele, no lugar dos eventos que ele
//!   cobre (`cobre`); os eventos continuam no banco, e o cérebro os recebe como sempre.
//! - A aprovação e o merge de um PR que nasceu de um trabalho do leme viram um evento `pr`, que a
//!   conversa mostra (`of_job`).
//! - Todos os PRs do operador, os que pedem a revisão dele e os que entraram hoje ficam na tabela
//!   `pull`, para o painel (`pulls`).

use crate::Res;
use crate::config::Config;
use crate::db::{self, Event, Fact, Log};
use crate::redact::redact;
use crate::settings;
use crate::tasks::{self, Saved};
use crate::time::{self, DAY_MS, now_ms};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Na primeira passada de um repositório, olha tantos dias para trás.
const FIRST_DAYS: i64 = 14;
/// O corpo do PR guardado no retrato, em bytes.
const MAX_BODY: usize = 4096;
/// Os merges vêm em páginas de 100; só a primeira passada (14 dias) costuma passar de uma.
const PAGES: usize = 5;
/// Quando a última passada leu os PRs abertos; zero, a passada só grava o estado, sem avisar.
pub(crate) const PRS: &str = "gh:prs";
/// A passada que vem tanto tempo depois da anterior, e num outro dia, é a da abertura do dia.
const QUIET: i64 = 60 * 60_000;
/// Os retratos de merge pedidos ao mesmo tempo.
const VIEWS: usize = 6;
/// O «ver» mostra até tantos PRs, e um «+N».
const DETAIL: usize = 6;
/// O cérebro recebe até tantos nomes por mudança, e um «+N».
const NAMES: usize = 8;

/// A passada inteira numa chamada: os PRs abertos do operador, os que pedem review a ele e os
/// merges dele desde `merged`. As páginas seguintes (`more`) só trazem os merges.
const QUERY: &str =
    "query($mine: String!, $asked: String!, $merged: String!, $after: String, $more: Boolean!) {
  viewer @skip(if: $more) { login }
  mine: search(query: $mine, type: ISSUE, first: 100) @skip(if: $more) { nodes { ...pr } }
  asked: search(query: $asked, type: ISSUE, first: 100) @skip(if: $more) { nodes { ...pr } }
  merged: search(query: $merged, type: ISSUE, first: 100, after: $after) {
    pageInfo { hasNextPage endCursor }
    nodes { ... on PullRequest {
      number url title createdAt mergedAt repository { nameWithOwner }
      latestReviews(first: 20) { nodes { author { login } state submittedAt } }
    } }
  }
}
fragment pr on PullRequest {
  number url title mergeable isDraft createdAt updatedAt repository { nameWithOwner }
  reviewRequests { totalCount }
  commits(last: 1) { nodes { commit { committedDate statusCheckRollup { state } } } }
  latestReviews(first: 20) { nodes { author { login } state submittedAt } }
}";
const MINE: &str = "is:pr is:open author:@me archived:false";
const ASKED: &str = "is:pr is:open review-requested:@me archived:false";

/// O que pode mudar num PR, na ordem da linha: o que pede o operador primeiro. Cada uma com a
/// palavra do «ver» e do cérebro, e a contagem no singular e no plural.
const KINDS: [(&str, &str, &str); 8] = [
    ("CI vermelho", "PR com CI vermelho", "PRs com CI vermelho"),
    ("com conflito", "PR com conflito", "PRs com conflito"),
    (
        "mudanças pedidas",
        "PR com mudanças pedidas",
        "PRs com mudanças pedidas",
    ),
    ("review pedido", "review pedido", "reviews pedidos"),
    ("aprovado", "PR aprovado", "PRs aprovados"),
    ("comentado", "PR comentado", "PRs comentados"),
    (
        "voltou ao verde",
        "PR voltou ao verde",
        "PRs voltaram ao verde",
    ),
    // Só no resumo do dia.
    ("mergeado", "PR mergeado", "PRs mergeados"),
];

/// Os motivos de um PR esperar o operador, do que mais trava ao que menos: o que a tela diz para
/// fazer. Um PR conta uma vez só, pelo primeiro que vale (o aprovado com CI vermelho é «CI vermelho»).
const WAITS: [&str; 5] = [
    "CI vermelho: ver o que quebrou",
    "conflito: atualizar com a base",
    "mudanças pedidas: responder ao review",
    "esperando o seu review",
    "pronto para o merge",
];

/// Um PR parado por causa do operador, para a conversa e o painel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Waiting {
    /// `dono/repositorio#número`.
    pub name: String,
    pub title: String,
    /// O que fazer, em palavras.
    pub what: String,
    pub url: String,
    /// `travada` (um PR seu parado por CI, conflito ou review), `pronta` (um PR seu pronto para o
    /// merge) ou `review` (o pedido é de outra pessoa).
    pub kind: String,
}

/// Um PR do painel: os abertos do operador, os que pedem a revisão dele e os que entraram hoje.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Pull {
    /// `dono/repositorio#número`.
    pub name: String,
    pub title: String,
    pub url: String,
    /// `vermelho` (o CI), `revisao`, `aberto`, `entrou` (hoje) ou `review` (o PR é de outra pessoa e
    /// pede a revisão do operador).
    pub state: String,
    /// O que fazer, ou o detalhe («rascunho»), em palavras; pode ser vazio.
    pub what: String,
    /// O trabalho do leme de que ele nasceu.
    pub task: Option<String>,
    /// A última mudança, em ms; no que entrou, a hora do merge.
    #[cfg_attr(test, ts(type = "number"))]
    pub at: i64,
}

/// Um item do resumo do dia: o PR e o que mudou nele («mergeado», «CI vermelho»).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct DayItem {
    pub name: String,
    pub title: String,
    pub url: String,
    pub what: Vec<String>,
    /// Quando entrou, o que foi mergeado.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub at: Option<i64>,
}

pub struct Stats {
    pub repos: usize,
    /// O texto de cada fato novo.
    pub new: Vec<String>,
    /// A linha do evento `github` desta passada, se algo mudou nos PRs abertos.
    pub prs: Option<String>,
    /// A linha do resumo do dia, na primeira passada depois de o leme ficar fechado.
    pub day: Option<String>,
    pub failed: Vec<String>,
}

/// Um PR como a busca o trouxe.
#[derive(Debug, Default)]
struct Open {
    url: String,
    name: String,
    title: String,
    /// `vermelho` ou `verde`; rodando, sem CI ou num PR alheio, `None`.
    ci: Option<&'static str>,
    /// `None` enquanto o GitHub ainda calcula, e num PR alheio.
    conflict: Option<bool>,
    /// Pede review ao operador.
    asked: bool,
    /// Os reviews de outras pessoas num PR do operador: quando, o estado e de quem.
    reviews: Vec<(i64, String, String)>,
    /// Alguém foi chamado a revisar.
    called: bool,
    /// Rascunho: um PR do operador em rascunho não espera ninguém.
    draft: bool,
    /// Quando o último commit foi feito, e quando o PR mudou pela última vez, em ms.
    pushed: Option<i64>,
    created: i64,
    updated: i64,
    /// Quando entrou; num aberto, `None`.
    merged: Option<i64>,
}

impl Open {
    /// Por que este PR espera o operador (o índice em `WAITS`), se espera. Decide pelo que se sabe
    /// (`kept`), e não só pela leitura de agora: o conflito que o GitHub volta a calcular e o CI que
    /// recomeça mantêm o que se sabia, então o PR não sai da lista e volta na passada seguinte.
    fn waits(&self, kept: &Kept) -> Option<usize> {
        if self.asked {
            // O review pedido conta mesmo num rascunho de outra pessoa.
            return Some(3);
        }
        if self.draft {
            return None;
        }
        let has = |s: &str| self.reviews.iter().any(|r| r.1 == s);
        // Mudanças pedidas só esperam o operador até ele subir um commit depois do review.
        let pending = self
            .reviews
            .iter()
            .any(|(at, s, _)| s == "CHANGES_REQUESTED" && self.pushed.is_none_or(|p| p <= *at));
        if kept.ci.as_deref() == Some("vermelho") {
            Some(0)
        } else if kept.conflict == Some(true) {
            Some(1)
        } else if pending {
            Some(2)
        } else if has("APPROVED") && self.ci == Some("verde") {
            // Pronto só com o CI verde de agora: com ele recomeçando, ainda não está.
            Some(4)
        } else {
            None
        }
    }
}

impl Open {
    /// O grupo do painel e o que se diz do PR (`Pull`).
    fn shown(&self, kept: &Kept) -> (&'static str, &'static str) {
        let state = if self.merged.is_some() {
            return ("entrou", "");
        } else if self.asked {
            "review"
        } else if kept.ci.as_deref() == Some("vermelho") {
            "vermelho"
        } else if self.called || !self.reviews.is_empty() {
            "revisao"
        } else {
            "aberto"
        };
        let what = match self.waits(kept) {
            Some(k) => WAITS[k],
            None if self.draft => "rascunho",
            None if self.reviews.iter().any(|r| r.1 == "APPROVED") => "aprovado",
            None => "",
        };
        (state, what)
    }
}

/// O que a tabela `pr` guarda de cada PR entre uma passada e a outra.
#[derive(Debug, Default, Clone, PartialEq)]
struct Kept {
    ci: Option<String>,
    /// `None` enquanto não se soube: o GitHub calcula o conflito só quando alguém pede, e a primeira
    /// leitura de um PR costuma vir «ainda calculando».
    conflict: Option<bool>,
    asked: bool,
    /// O review mais novo de outra pessoa já visto, em ms.
    review: i64,
}

/// Uma passada: uma busca GraphQL (`gh api graphql`), e nada mais se nenhum PR do operador foi
/// mergeado. Para cada repositório `dono/nome` do `repos.toml`, os PRs do operador mergeados desde a
/// passada anterior (na primeira, nos últimos 14 dias) que ainda não são fato viram um fato
/// `correção`, as chaves dele e um evento `merge` com o retrato do PR (`gh pr view`, um por merge
/// novo). Os PRs abertos dos mesmos repositórios viram, se algo mudou, um evento `github`. `gh` roda
/// o `gh` com os argumentos dados e devolve a saída, ou `None` se falhar; os testes passam um falso.
pub fn pass(cfg: &Config, gh: impl Fn(&[&str]) -> Option<String> + Sync) -> Res<Stats> {
    cfg.ensure_data_dir()?;
    let mut conn = db::open(&cfg.db_path())?;
    let now = now_ms();
    let repos: Vec<&str> = cfg
        .repos
        .iter()
        .map(|(r, _)| r.as_str())
        .filter(|r| r.contains('/'))
        .collect();
    let mut st = Stats {
        repos: repos.len(),
        new: Vec::new(),
        prs: None,
        day: None,
        failed: Vec::new(),
    };
    if repos.is_empty() {
        return Ok(st);
    }
    // Um dia de folga sobre a passada anterior cobre fuso e relógio; o que já é fato se pula. A busca
    // parte do repositório mais atrasado.
    let mut since = HashMap::new();
    for r in &repos {
        let from = match db::cursor(&conn, &format!("gh:{r}"))?.0 {
            0 => now - FIRST_DAYS * DAY_MS,
            last => last as i64 - DAY_MS,
        };
        since.insert(*r, from);
    }
    let oldest = since.values().copied().min().unwrap_or(now);
    let vars = [
        format!("query={QUERY}"),
        format!("mine={MINE}"),
        format!("asked={ASKED}"),
        format!(
            "merged=is:pr is:merged author:@me merged:>={}",
            time::date(oldest, 0)
        ),
    ];
    // A rede fica fora da transação: primeiro a busca e os retratos, depois a gravação.
    let (mut first, mut merged, mut after) = (Value::Null, Vec::new(), None::<String>);
    for page in 0..PAGES {
        let mut args = vec!["api", "graphql"];
        for v in &vars {
            args.extend(["-f", v.as_str()]);
        }
        let more = format!("more={}", page > 0);
        let cursor = after.as_ref().map(|a| format!("after={a}"));
        args.extend(["-F", more.as_str()]);
        if let Some(c) = &cursor {
            args.extend(["-f", c.as_str()]);
        }
        let Some(v) = gh(&args).and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
            st.failed.push("gh api graphql falhou".into());
            return Ok(st);
        };
        let d = &v["data"]["merged"];
        merged.extend(d["nodes"].as_array().into_iter().flatten().cloned());
        after = d["pageInfo"]["endCursor"].as_str().map(String::from);
        let next = d["pageInfo"]["hasNextPage"] == true && after.is_some();
        if page == 0 {
            first = v;
        }
        if !next {
            break;
        }
    }

    // Os merges novos, e o retrato de cada um, até `VIEWS` ao mesmo tempo: na abertura do dia são
    // dezenas, e o resumo espera por eles.
    let mut new = Vec::new();
    for pr in &merged {
        let (Some(url), Some(n), Some(repo)) = (
            pr["url"].as_str(),
            pr["number"].as_i64(),
            pr["repository"]["nameWithOwner"].as_str(),
        ) else {
            continue;
        };
        let Some(&from) = since.get(repo) else {
            continue;
        };
        let at = pr["mergedAt"].as_str().and_then(time::parse_iso_ms);
        if at.is_none_or(|m| m < from) || known(&conn, url)? {
            continue;
        }
        new.push((repo, n.to_string()));
    }
    let mut views = Vec::with_capacity(new.len());
    for batch in new.chunks(VIEWS) {
        let gh = &gh;
        std::thread::scope(|s| {
            let running: Vec<_> = batch
                .iter()
                .map(|(repo, n)| {
                    s.spawn(move || {
                        gh(&[
                            "pr",
                            "view",
                            n,
                            "-R",
                            repo,
                            "--json",
                            "number,url,title,body,files,mergedAt,mergeCommit",
                        ])
                    })
                })
                .collect();
            views.extend(running.into_iter().map(|h| h.join().ok().flatten()));
        });
    }
    let mut found = Vec::new();
    let mut broken = HashSet::new(); // os repositórios com um retrato que falhou: o cursor fica
    for ((repo, n), view) in new.iter().zip(views) {
        match view
            .and_then(|s| serde_json::from_str(&s).ok())
            .and_then(|v| snapshot(cfg, repo, &v, now))
        {
            Some(s) => found.push(s),
            None => {
                st.failed.push(format!("{repo}#{n}: gh pr view falhou"));
                broken.insert(repo.to_string());
            }
        }
    }
    let open = opened(&first["data"], &repos);
    let me = first["data"]["viewer"]["login"]
        .as_str()
        .unwrap_or_default();
    let merged: BTreeMap<String, Open> = (merged.iter())
        .filter_map(|n| read(n, me, &repos, false))
        .map(|pr| (pr.url.clone(), pr))
        .collect();
    let jobs = tasks::all(cfg);

    // O log (a verdade) vai para o disco antes do banco. A transação pega a escrita logo, para duas
    // passadas ao mesmo tempo não gravarem o mesmo PR, nem a mesma mudança, duas vezes.
    let mut log = Log::new(cfg.data_dir.join("log"));
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A passada anterior, lida dentro da transação: dois núcleos abertos não resumem duas vezes.
    let before = db::cursor(&tx, PRS)?.0 as i64;
    let morning =
        before > 0 && before < time::day_start(now, cfg.tz_hours) && now - before >= QUIET;
    // Os que nasceram de um trabalho do leme: a aprovação e o merge vão à conversa. Na primeira passada
    // de todas não há o que comparar.
    let mut told: Vec<&Open> = open.values().collect();
    let (mut covered, mut merges) = (Vec::new(), Vec::new());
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
        covered.push(event.id);
        told.extend(merged.get(&event.ref_));
        let n = event.payload["number"].as_i64().unwrap_or_default();
        let repo = event.ref_.split("/pull/").next().unwrap_or_default();
        merges.push(json!({
            "pr": format!("{}#{n}", repo.trim_start_matches("https://github.com/")),
            "url": event.ref_, "titulo": event.payload["title"], "mudou": [KINDS[7].0],
            "em": event.at,
        }));
    }
    for pr in told.iter().filter(|_| before > 0) {
        if let Some(mut event) = of_job(&tx, &jobs, pr, now)? {
            event.id = db::next_id(&tx, "event")?;
            db::insert_event(&tx, &event)?;
            log.append(event.at, &event.to_log())?;
            covered.push(event.id);
        }
    }
    for r in repos.iter().filter(|r| !broken.contains(**r)) {
        db::set_cursor(&tx, &format!("gh:{r}"), now as u64, 0)?;
    }
    let mut items = Vec::new();
    if let Some(mut event) = changed(&tx, &open, &merged, &jobs, now)? {
        event.id = db::next_id(&tx, "event")?;
        db::insert_event(&tx, &event)?;
        log.append(event.at, &event.to_log())?;
        st.prs = event.payload["linha"].as_str().map(String::from);
        covered.push(event.id);
        items = event.payload["itens"]
            .as_array()
            .cloned()
            .unwrap_or_default();
    }
    if morning && !covered.is_empty() && settings::load(&cfg.conf_dir).day_summary {
        items.extend(merges);
        let linha = format!(
            "desde {}: {}",
            when(before, now, cfg.tz_hours),
            line(&items)
        );
        let event = Event {
            id: db::next_id(&tx, "event")?,
            ws: None,
            at: now,
            kind: "resumo".into(),
            ref_: String::new(),
            payload: json!({"linha": linha, "desde": before, "itens": items, "cobre": covered}),
        };
        db::insert_event(&tx, &event)?;
        log.append(event.at, &event.to_log())?;
        st.day = Some(linha);
    }
    log.sync()?;
    tx.commit()?;
    Ok(st)
}

/// Um PR da busca, se é de um repositório do `repos.toml`. Com `asked`, é de outra pessoa e pede
/// review ao operador: dele só conta o pedido, e não o CI, o conflito nem os reviews.
fn read(n: &Value, me: &str, repos: &[&str], asked: bool) -> Option<Open> {
    let (url, num) = (n["url"].as_str()?, n["number"].as_i64()?);
    let repo = n["repository"]["nameWithOwner"].as_str()?;
    if !repos.contains(&repo) {
        return None;
    }
    let ms = |v: &Value| v.as_str().and_then(time::parse_iso_ms);
    let commit = &n["commits"]["nodes"][0]["commit"];
    let reviews = n["latestReviews"]["nodes"].as_array().into_iter().flatten();
    let reviews = reviews.filter_map(|r| {
        let who = r["author"]["login"].as_str().filter(|a| *a != me)?;
        Some((
            ms(&r["submittedAt"])?,
            r["state"].as_str()?.to_string(),
            who.to_string(),
        ))
    });
    Some(Open {
        url: url.into(),
        name: format!("{repo}#{num}"),
        title: redact(n["title"].as_str().unwrap_or_default()).into_owned(),
        ci: match commit["statusCheckRollup"]["state"].as_str() {
            Some("FAILURE" | "ERROR") if !asked => Some("vermelho"),
            Some("SUCCESS") if !asked => Some("verde"),
            _ => None,
        },
        conflict: match n["mergeable"].as_str() {
            Some("CONFLICTING") if !asked => Some(true),
            Some("MERGEABLE") if !asked => Some(false),
            _ => None,
        },
        asked,
        reviews: if asked { vec![] } else { reviews.collect() },
        called: n["reviewRequests"]["totalCount"].as_i64() > Some(0),
        draft: n["isDraft"] == true,
        pushed: ms(&commit["committedDate"]),
        created: ms(&n["createdAt"]).unwrap_or_default(),
        updated: ms(&n["updatedAt"]).unwrap_or_default(),
        merged: ms(&n["mergedAt"]),
    })
}

/// Os PRs abertos da busca, pelo link. O que pede review ao operador e é dele (o pedido foi ao time dele) vem
/// uma vez só, como dele.
fn opened(d: &Value, repos: &[&str]) -> BTreeMap<String, Open> {
    let me = d["viewer"]["login"].as_str().unwrap_or_default();
    let mut out: BTreeMap<String, Open> = BTreeMap::new();
    for (set, asked) in [("mine", false), ("asked", true)] {
        for n in d[set]["nodes"].as_array().into_iter().flatten() {
            let Some(pr) = read(n, me, repos, asked) else {
                continue;
            };
            out.entry(pr.url.clone()).or_insert(pr);
        }
    }
    out
}

/// O trabalho do leme de que o PR nasceu: o único que o tem entre os seus (`agents::linked`), se o PR
/// foi criado depois do começo dele. O que o pedido só cita é de antes; o que dois trabalhos citam não
/// se sabe de qual é, e fica sem dono.
fn born_of<'a>(jobs: &'a [Saved], pr: &Open) -> Option<&'a Saved> {
    let mut of = jobs.iter().filter(|s| {
        s.task.kind == "trabalho"
            && s.task.started_at <= pr.created
            && s.task.prs.iter().any(|p| p.name == pr.name)
    });
    of.next().filter(|_| of.next().is_none())
}

/// O evento `pr`, sem id: a aprovação nova e o merge de um PR que nasceu de um trabalho do leme, na
/// frente dele. Os dois na mesma passada são uma linha só. O merge que o próprio leme fez já se disse
/// no fim da ação. A hora é a da passada: com a da aprovação, uma mensagem do operador entre as duas
/// esconderia a linha do cérebro (`context::results`).
fn of_job(tx: &Connection, jobs: &[Saved], pr: &Open, now: i64) -> Res<Option<Event>> {
    let Some(job) = born_of(jobs, pr) else {
        return Ok(None);
    };
    let ours = jobs
        .iter()
        .any(|s| s.task.kind == "merge" && s.task.link.as_ref().is_some_and(|l| l.url == pr.url));
    if ours && pr.merged.is_some() {
        return Ok(None);
    }
    let seen: i64 = tx
        .prepare_cached("SELECT review FROM pr WHERE url = ?1")?
        .query_row([&pr.url], |r| r.get(0))
        .optional()?
        .unwrap_or_default();
    let who: Vec<&str> = (pr.reviews.iter())
        .filter(|(at, state, _)| state == "APPROVED" && *at > seen)
        .map(|r| r.2.as_str())
        .collect();
    let approved = match who.split_last() {
        None => None,
        Some((one, [])) => Some(format!("{one} aprovou")),
        Some((last, more)) => Some(format!("{} e {last} aprovaram", more.join(", "))),
    };
    let name = &pr.name;
    let line = match (pr.merged, approved) {
        (Some(_), Some(a)) => format!("{a}, e {name} entrou"),
        (Some(_), None) => format!("{name} entrou"),
        (None, Some(a)) => format!("{a} {name}"),
        (None, None) => return Ok(None),
    };
    Ok(Some(Event {
        id: 0,
        ws: job.task.ws.clone(),
        at: now,
        kind: "pr".into(),
        ref_: pr.url.clone(),
        payload: json!({"linha": line, "tarefa": job.task.id}),
    }))
}

/// O que mudou num PR desde a passada anterior (`KINDS`), e o que se guarda para a próxima. O CI
/// rodando e o conflito ainda em cálculo mantêm o que se sabia: só o vermelho novo, a volta ao verde,
/// o conflito onde se sabia que não havia, o review pedido novo e os reviews mais novos que o último
/// visto contam.
fn diff(old: &Kept, pr: &Open) -> (Vec<&'static str>, Kept) {
    let mut what = Vec::new();
    match pr.ci {
        Some("vermelho") if old.ci.as_deref() != Some("vermelho") => what.push(KINDS[0].0),
        Some("verde") if old.ci.as_deref() == Some("vermelho") => what.push(KINDS[6].0),
        _ => {}
    }
    let conflict = pr.conflict.or(old.conflict);
    if conflict == Some(true) && old.conflict == Some(false) {
        what.push(KINDS[1].0);
    }
    if pr.asked && !old.asked {
        what.push(KINDS[3].0);
    }
    for (at, state, _) in &pr.reviews {
        let kind = match state.as_str() {
            "CHANGES_REQUESTED" => KINDS[2].0,
            "APPROVED" => KINDS[4].0,
            "COMMENTED" => KINDS[5].0,
            _ => continue,
        };
        if *at > old.review && !what.contains(&kind) {
            what.push(kind);
        }
    }
    what.sort_by_key(|w| KINDS.iter().position(|k| k.0 == *w));
    let kept = Kept {
        ci: pr.ci.map(String::from).or_else(|| old.ci.clone()),
        conflict,
        asked: pr.asked,
        review: pr.reviews.iter().map(|r| r.0).fold(old.review, i64::max),
    };
    (what, kept)
}

/// Dentro da transação da passada: compara os PRs abertos com a tabela `pr`, grava o estado novo,
/// tira os PRs que saíram (fechados, review dado, mergeados há mais tempo do que `merged` cobre: até lá o
/// merge pode não ter sido dito ainda, e a aprovação já foi) e devolve o evento `github` sem id, se
/// algo mudou. Na primeira passada, só grava. O painel (`pull`) se refaz inteiro, com os `merged`.
fn changed(
    tx: &Connection,
    open: &BTreeMap<String, Open>,
    merged: &BTreeMap<String, Open>,
    jobs: &[Saved],
    now: i64,
) -> Res<Option<Event>> {
    let quiet = db::cursor(tx, PRS)?.0 == 0;
    tx.execute("DELETE FROM pull", [])?;
    let panel = |pr: &Open, kept: &Kept| -> Res<()> {
        let (state, what) = pr.shown(kept);
        tx.prepare_cached(
            "INSERT OR REPLACE INTO pull(url, name, title, state, what, task, at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?
        .execute(params![
            pr.url,
            pr.name,
            pr.title,
            state,
            what,
            born_of(jobs, pr).map(|s| &s.task.id),
            pr.merged.unwrap_or(pr.updated)
        ])?;
        Ok(())
    };
    for pr in merged.values() {
        panel(pr, &Kept::default())?;
    }
    let mut items = Vec::new();
    let mut waits = Vec::new();
    for pr in open.values() {
        let old = tx
            .prepare_cached("SELECT ci, conflict, asked, review FROM pr WHERE url = ?1")?
            .query_row([&pr.url], |r| {
                Ok(Kept {
                    ci: r.get(0)?,
                    conflict: r.get(1)?,
                    asked: r.get(2)?,
                    review: r.get(3)?,
                })
            })
            .optional()?
            .unwrap_or_default();
        let (what, kept) = diff(&old, pr);
        panel(pr, &kept)?;
        if let Some(k) = pr.waits(&kept) {
            waits.push((pr, k));
        }
        tx.prepare_cached(
            "INSERT OR REPLACE INTO pr(url, ci, conflict, asked, review) VALUES(?1,?2,?3,?4,?5)",
        )?
        .execute(params![
            pr.url,
            kept.ci,
            kept.conflict,
            kept.asked,
            kept.review
        ])?;
        if !quiet && !what.is_empty() {
            items.push(json!({"pr": pr.name, "url": pr.url, "titulo": pr.title, "mudou": what}));
        }
    }
    tx.execute("DELETE FROM waiting", [])?;
    for (pr, k) in waits {
        tx.execute(
            "INSERT INTO waiting(url, name, title, kind, at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![pr.url, pr.name, pr.title, k as i64, pr.updated],
        )?;
    }
    let gone: Vec<String> = tx
        .prepare("SELECT url FROM pr")?
        .query_map([], |r| r.get(0))?
        .filter_map(Result::ok)
        .filter(|u: &String| !open.contains_key(u) && !merged.contains_key(u))
        .collect();
    for u in gone {
        tx.execute("DELETE FROM pr WHERE url = ?1", [u])?;
    }
    db::set_cursor(tx, PRS, now as u64, 0)?;
    if items.is_empty() {
        return Ok(None);
    }
    // O que pede o operador primeiro.
    let rank = |i: &Value| {
        KINDS
            .iter()
            .position(|k| i["mudou"][0] == k.0)
            .unwrap_or(KINDS.len())
    };
    items.sort_by_key(rank);
    let reference = items
        .iter()
        .filter_map(|i| i["pr"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let payload = json!({"linha": line(&items), "itens": items});
    Ok(Some(Event {
        id: 0,
        ws: None,
        at: now,
        kind: "github".into(),
        ref_: reference,
        payload,
    }))
}

/// Os PRs que esperam o operador na última passada, o que mais trava primeiro. Vazio se nenhum, ou
/// se o vigia ainda não rodou.
pub fn waiting(c: &Connection) -> Res<Vec<Waiting>> {
    // Os PRs do operador primeiro (os travados, depois os prontos), e então os reviews pedidos, o
    // pedido mais novo primeiro (a última mudança do PR, que o pedido de review também é).
    let mut st = c.prepare_cached(
        "SELECT name, title, kind, url FROM waiting ORDER BY kind = 3, kind, at DESC, name",
    )?;
    let rows = st.query_map([], |r| {
        let kind = (r.get::<_, i64>(2)? as usize).min(WAITS.len() - 1);
        Ok(Waiting {
            name: r.get(0)?,
            title: r.get(1)?,
            what: WAITS[kind].into(),
            url: r.get(3)?,
            kind: match kind {
                3 => "review",
                4 => "pronta",
                _ => "travada",
            }
            .into(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// O painel dos PRs: os da última olhada que deu certo, o que mudou por último primeiro, e a hora dela
/// (`None` se nunca houve). O que entrou antes de `today` sai.
pub fn pulls(c: &Connection, today: i64) -> Res<(Vec<Pull>, Option<i64>)> {
    let mut st = c.prepare_cached(
        "SELECT name, title, url, state, what, task, at FROM pull
         WHERE state <> 'entrou' OR at >= ?1 ORDER BY at DESC, name",
    )?;
    let rows = st.query_map([today], |r| {
        Ok(Pull {
            name: r.get(0)?,
            title: r.get(1)?,
            url: r.get(2)?,
            state: r.get(3)?,
            what: r.get(4)?,
            task: r.get(5)?,
            at: r.get(6)?,
        })
    })?;
    let looked = db::cursor(c, PRS)?.0 as i64;
    Ok((
        rows.collect::<Result<_, _>>()?,
        (looked > 0).then_some(looked),
    ))
}

/// Os itens do resumo do dia, do evento dele.
pub fn day_items(payload: &Value) -> Vec<DayItem> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let items = payload["itens"].as_array().into_iter().flatten();
    items
        .map(|i| DayItem {
            name: text(&i["pr"]),
            title: text(&i["titulo"]),
            url: text(&i["url"]),
            what: i["mudou"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
            at: i["em"].as_i64(),
        })
        .collect()
}

/// «ontem às 19:07», ou «14/12 às 19:07» mais para trás.
pub fn when(at: i64, now: i64, tz: i64) -> String {
    let hhmm = &time::minute(at, tz)[11..];
    if time::day_start(now, tz) - time::day_start(at, tz) <= DAY_MS {
        return format!("ontem às {hhmm}");
    }
    let d = time::date(at, tz);
    format!("{}/{} às {hhmm}", &d[8..10], &d[5..7])
}

/// Os PRs de cada mudança, na ordem de `KINDS`.
fn by_kind(items: &[Value]) -> Vec<(usize, Vec<&str>)> {
    (0..KINDS.len())
        .map(|k| {
            let names = items
                .iter()
                .filter(|i| {
                    i["mudou"]
                        .as_array()
                        .is_some_and(|m| m.iter().any(|w| *w == KINDS[k].0))
                })
                .filter_map(|i| i["pr"].as_str())
                .collect();
            (k, names)
        })
        .filter(|(_, names): &(usize, Vec<&str>)| !names.is_empty())
        .collect()
}

/// A linha agrupada: «2 PRs com CI vermelho · 1 review pedido».
pub fn line(items: &[Value]) -> String {
    by_kind(items)
        .iter()
        .map(|(k, names)| {
            let (_, one, many) = KINDS[*k];
            format!(
                "{} {}",
                names.len(),
                if names.len() == 1 { one } else { many }
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// O «ver» de um evento `github`: um PR por linha, com o título e o que mudou, até `DETAIL` e um
/// «+N». Vazio nos outros eventos.
pub fn detail(payload: &Value) -> Vec<String> {
    let items = payload["itens"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut out: Vec<String> = items
        .iter()
        .take(DETAIL)
        .map(|i| {
            let what: Vec<&str> = i["mudou"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            format!(
                "{} «{}» · {}",
                i["pr"].as_str().unwrap_or_default(),
                i["titulo"].as_str().unwrap_or_default(),
                what.join(" · ")
            )
        })
        .collect();
    if items.len() > DETAIL {
        out.push(format!("+{} PRs", items.len() - DETAIL));
    }
    out
}

/// O que o cérebro recebe de um evento `github`: o que mudou e os nomes dos PRs, sem os títulos (o
/// de um PR alheio é texto de terceiros): «CI vermelho: acme/fretes#215, acme/fretes#217 · review
/// pedido: acme/loja#230».
pub fn brain(payload: &Value) -> String {
    let items = payload["itens"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    by_kind(items)
        .iter()
        .map(|(k, names)| {
            let mut s = names
                .iter()
                .take(NAMES)
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            if names.len() > NAMES {
                s += &format!(" e +{}", names.len() - NAMES);
            }
            format!("{}: {s}", KINDS[*k].0)
        })
        .collect::<Vec<_>>()
        .join(" · ")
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
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn config(name: &str) -> Config {
        let root = std::env::temp_dir().join(format!("leme-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ents: toml::Table = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\"]"
            .parse()
            .unwrap();
        let repos = vec![("acme/loja".to_string(), PathBuf::from("/src/loja"))];
        Config {
            backend: crate::config::Backend::Claude,
            claude_dir: root.join("claude"),
            agy_dir: root.join("agy"),
            agy_dir_set: false,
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
            strong: Default::default(),
            tasks: crate::config::TASKS
                .iter()
                .map(|(k, m, e)| (k.to_string(), m.to_string(), e.to_string()))
                .collect(),
            cards: Default::default(),
            links: Vec::new(),
        }
    }

    /// A resposta do `gh api graphql`: os PRs abertos, os que pedem review e os merges.
    fn answer(mine: Value, asked: Value, merged: Value, next: Option<&str>) -> String {
        json!({"data": {
            "viewer": {"login": "eu"},
            "mine": {"nodes": mine},
            "asked": {"nodes": asked},
            "merged": {"pageInfo": {"hasNextPage": next.is_some(), "endCursor": next}, "nodes": merged},
        }})
        .to_string()
    }

    #[test]
    fn a_merge_becomes_one_fact_with_keys_and_event_and_survives_rebuild() {
        let cfg = config("merge");
        let now = now_ms();
        let noon = |ms: i64| format!("{}T12:00:00Z", time::date(ms, 0));
        let (fresh, old) = (noon(now - DAY_MS), noon(now - 30 * DAY_MS));
        let merged = time::parse_iso_ms(&fresh).unwrap();
        let url = "https://github.com/acme/loja/pull/12";
        let sha = format!("abc1234{}", "0".repeat(33));
        let token = format!("gh{}_{}", "p", "z".repeat(36));
        let calls = Mutex::new(Vec::new());
        let node = |n: i64, at: &str, repo: &str| {
            json!({"number": n, "url": format!("https://github.com/{repo}/pull/{n}"),
                   "mergedAt": at, "repository": {"nameWithOwner": repo}})
        };
        let gh = |a: &[&str]| -> Option<String> {
            calls.lock().unwrap().push(a.join(" "));
            match (a[0], a[1]) {
                // Duas páginas de merges: a segunda só com os merges, a partir do cursor da primeira.
                ("api", "graphql") if a.contains(&"more=false") => Some(answer(
                    json!([]),
                    json!([]),
                    json!([node(12, &fresh, "acme/loja"), node(5, &fresh, "outro/repo")]),
                    Some("c1"),
                )),
                ("api", "graphql") if a.contains(&"after=c1") => Some(
                    json!({"data": {"merged": {"pageInfo": {"hasNextPage": false},
                        "nodes": [node(3, &old, "acme/loja")]}}})
                    .to_string(),
                ),
                ("pr", "view") if a[2] == "12" => Some(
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

        // Primeira passada: só o PR dos últimos 14 dias, de um repositório do `repos.toml`, vira fato,
        // com chaves e evento; a busca é uma (em duas páginas) e o retrato, um por merge novo.
        let st = pass(&cfg, gh).unwrap();
        assert!(st.failed.is_empty(), "{:?}", st.failed);
        let text = format!(
            "PR acme/loja#12 «Corrige a duplicação na tabela_pedidos» mergeada em {} (abc1234)",
            time::date(merged, 0)
        );
        assert_eq!(st.new, std::slice::from_ref(&text));
        assert_eq!(st.prs, None);
        let first = calls.lock().unwrap().clone();
        assert_eq!(first.len(), 3, "{first:?}");
        assert!(first[0].contains(&format!(
            "merged=is:pr is:merged author:@me merged:>={}",
            time::date(now - FIRST_DAYS * DAY_MS, 0)
        )));
        assert!(first[1].contains("more=true") && first[1].contains("after=c1"));
        assert!(first[2].starts_with("pr view 12 -R acme/loja"));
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
        calls.lock().unwrap().clear();
        assert!(pass(&cfg, gh).unwrap().new.is_empty());
        let second = calls.lock().unwrap().clone();
        assert!(
            second.iter().all(|c| c.starts_with("api graphql")),
            "{second:?}"
        );
        assert!(second[0].contains(&format!("merged:>={}", time::date(now - DAY_MS, 0))));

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
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// Um PR aberto na resposta da busca.
    fn open(n: i64, ci: &str, mergeable: &str, reviews: Value) -> Value {
        json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
               "title": format!("PR {n}"), "mergeable": mergeable,
               "repository": {"nameWithOwner": "acme/loja"},
               "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": ci}}}]},
               "latestReviews": {"nodes": reviews}})
    }

    #[test]
    fn open_prs_tell_only_what_changed_in_one_line() {
        let cfg = config("abertos");
        let world = Mutex::new((json!([]), json!([])));
        let calls = Mutex::new(0);
        let gh = |a: &[&str]| -> Option<String> {
            *calls.lock().unwrap() += 1;
            let (mine, asked) = world.lock().unwrap().clone();
            (a[0] == "api").then(|| answer(mine, asked, json!([]), None))
        };
        let set = |mine: Value, asked: Value| *world.lock().unwrap() = (mine, asked);
        let token = format!("gh{}_{}", "p", "z".repeat(36));
        let review = |who: &str, state: &str, day: u32| {
            json!({"author": {"login": who}, "state": state,
                   "submittedAt": format!("2026-12-{day:02}T10:00:00Z")})
        };
        let mut alien = open(9, "FAILURE", "MERGEABLE", json!([]));
        alien["repository"]["nameWithOwner"] = "outro/repo".into();

        // A primeira passada só grava o estado: o que já estava vermelho não vira aviso. O conflito
        // do 22 o GitHub ainda calcula.
        set(
            json!([
                open(20, "FAILURE", "MERGEABLE", json!([])),
                open(22, "SUCCESS", "UNKNOWN", json!([])),
                open(
                    21,
                    "SUCCESS",
                    "MERGEABLE",
                    json!([review("ana", "COMMENTED", 1)])
                ),
                alien,
            ]),
            json!([open(30, "SUCCESS", "MERGEABLE", json!([]))]),
        );
        let st = pass(&cfg, gh).unwrap();
        assert!(st.failed.is_empty() && st.prs.is_none(), "{:?}", st.failed);
        assert_eq!(
            *calls.lock().unwrap(),
            1,
            "uma busca por passada, nenhum outro gh"
        );
        let c = db::open(&cfg.db_path()).unwrap();
        let rows = |c: &Connection| -> i64 {
            c.query_row("SELECT count(*) FROM pr", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(rows(&c), 4, "o PR de fora do repos.toml fica de fora");
        assert!(
            pass(&cfg, gh).unwrap().prs.is_none(),
            "nada mudou, nada se diz"
        );

        // O 20 volta ao verde; o 21 fica vermelho, com conflito e aprovado (o review do próprio
        // operador não conta); o conflito do 22, que não se sabia, não é novidade; um review novo é
        // pedido ao operador, com um token no título, e do PR alheio o CI e o conflito não contam.
        let mut asked = open(31, "FAILURE", "CONFLICTING", json!([]));
        asked["title"] = format!("Ajusta o lote {token}").into();
        set(
            json!([
                open(
                    20,
                    "SUCCESS",
                    "MERGEABLE",
                    json!([review("eu", "COMMENTED", 9)])
                ),
                open(
                    21,
                    "FAILURE",
                    "CONFLICTING",
                    json!([review("ana", "APPROVED", 10)])
                ),
                open(22, "SUCCESS", "CONFLICTING", json!([])),
            ]),
            json!([open(30, "SUCCESS", "MERGEABLE", json!([])), asked]),
        );
        let st = pass(&cfg, gh).unwrap();
        assert_eq!(
            st.prs.as_deref(),
            Some(
                "1 PR com CI vermelho · 1 PR com conflito · 1 review pedido · 1 PR aprovado · 1 PR voltou ao verde"
            )
        );
        let (kind, reference, payload): (String, String, String) = c
            .query_row("SELECT kind, ref, payload FROM event", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(
            (kind.as_str(), reference.as_str()),
            ("github", "acme/loja#21 acme/loja#31 acme/loja#20")
        );
        let p: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            detail(&p),
            [
                "acme/loja#21 «PR 21» · CI vermelho · com conflito · aprovado",
                "acme/loja#31 «Ajusta o lote [redigido]» · review pedido",
                "acme/loja#20 «PR 20» · voltou ao verde",
            ]
        );
        assert_eq!(
            brain(&p),
            "CI vermelho: acme/loja#21 · com conflito: acme/loja#21 · review pedido: acme/loja#31 · \
             aprovado: acme/loja#21 · voltou ao verde: acme/loja#20"
        );
        assert!(
            !std::fs::read_to_string(
                cfg.data_dir
                    .join(format!("log/{}.jsonl", &time::date(now_ms(), 0)[..7]))
            )
            .unwrap()
            .contains(&token)
        );

        // O CI rodando de novo e o conflito em cálculo mantêm o que se sabia; o vermelho de novo
        // não é novidade. O 30 saiu da lista (o review foi dado) e sai da tabela.
        set(
            json!([
                open(20, "SUCCESS", "MERGEABLE", json!([])),
                open(
                    21,
                    "PENDING",
                    "UNKNOWN",
                    json!([review("ana", "APPROVED", 10)])
                ),
            ]),
            json!([open(31, "PENDING", "UNKNOWN", json!([]))]),
        );
        assert!(pass(&cfg, gh).unwrap().prs.is_none());
        set(
            json!([
                open(20, "SUCCESS", "MERGEABLE", json!([])),
                open(
                    21,
                    "FAILURE",
                    "CONFLICTING",
                    json!([review("ana", "CHANGES_REQUESTED", 11)])
                ),
            ]),
            json!([open(31, "PENDING", "UNKNOWN", json!([]))]),
        );
        assert_eq!(
            pass(&cfg, gh).unwrap().prs.as_deref(),
            Some("1 PR com mudanças pedidas")
        );
        assert_eq!(rows(&c), 3);

        // O gh que falha não grava nada e não avança nada.
        let st = pass(&cfg, |_: &[&str]| None).unwrap();
        assert_eq!(
            (st.failed.as_slice(), st.prs),
            (&["gh api graphql falhou".to_string()][..], None)
        );
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// Só o que trava por causa do operador entra na lista, cada PR uma vez, pelo que mais trava; o
    /// que se resolve sai na passada seguinte, e o PR dos outros só conta pelo review pedido.
    #[test]
    fn only_what_waits_for_the_operator_is_listed_once_and_leaves_when_solved() {
        let cfg = config("esperam");
        cfg.ensure_data_dir().unwrap();
        let world = Mutex::new((json!([]), json!([])));
        let gh = |a: &[&str]| -> Option<String> {
            let (mine, asked) = world.lock().unwrap().clone();
            (a[0] == "api").then(|| answer(mine, asked, json!([]), None))
        };
        let set = |mine: Value, asked: Value| *world.lock().unwrap() = (mine, asked);
        let review = |who: &str, state: &str| json!({"author": {"login": who}, "state": state, "submittedAt": "2026-12-10T10:00:00Z"});
        let c = db::open(&cfg.db_path()).unwrap();
        let list = |c: &Connection| -> Vec<(String, String)> {
            waiting(c)
                .unwrap()
                .into_iter()
                .map(|w| (w.name, w.what))
                .collect()
        };
        let ok = json!([review("ana", "APPROVED")]);
        set(
            json!([
                // Aprovado, mas com CI vermelho: conta uma vez, pelo CI.
                open(1, "FAILURE", "MERGEABLE", ok.clone()),
                open(2, "SUCCESS", "CONFLICTING", json!([])),
                open(
                    3,
                    "SUCCESS",
                    "MERGEABLE",
                    json!([review("ana", "CHANGES_REQUESTED")])
                ),
                open(4, "SUCCESS", "MERGEABLE", ok.clone()),
                // Aprovado com o CI ainda rodando, e sem review nenhum: não esperam o operador.
                open(5, "PENDING", "MERGEABLE", ok),
                open(6, "SUCCESS", "MERGEABLE", json!([])),
            ]),
            // O PR de outra pessoa com CI vermelho só conta pelo review pedido.
            json!([open(30, "FAILURE", "CONFLICTING", json!([]))]),
        );
        pass(&cfg, gh).unwrap();
        assert_eq!(
            list(&c),
            [
                ("acme/loja#1".to_string(), WAITS[0].to_string()),
                ("acme/loja#2".to_string(), WAITS[1].to_string()),
                ("acme/loja#3".to_string(), WAITS[2].to_string()),
                ("acme/loja#4".to_string(), WAITS[4].to_string()),
                ("acme/loja#30".to_string(), WAITS[3].to_string()),
            ]
        );
        assert!(
            waiting(&c)
                .unwrap()
                .iter()
                .all(|w| w.url.contains("/pull/") && !w.title.is_empty())
        );

        // O 1 volta ao verde (e o aprovado fica pronto), o 2 resolve o conflito, o 3 é mergeado, o
        // review foi dado no 30: sobram o 1 e o 4, prontos para o merge.
        set(
            json!([
                open(
                    1,
                    "SUCCESS",
                    "MERGEABLE",
                    json!([review("ana", "APPROVED")])
                ),
                open(2, "SUCCESS", "MERGEABLE", json!([])),
                open(
                    4,
                    "SUCCESS",
                    "MERGEABLE",
                    json!([review("ana", "APPROVED")])
                ),
            ]),
            json!([]),
        );
        pass(&cfg, gh).unwrap();
        assert_eq!(
            list(&c),
            [
                ("acme/loja#1".to_string(), WAITS[4].to_string()),
                ("acme/loja#4".to_string(), WAITS[4].to_string()),
            ]
        );

        // O gh que falha deixa a lista como estava; sem nenhum PR, ela esvazia.
        pass(&cfg, |_: &[&str]| None).unwrap();
        assert_eq!(list(&c).len(), 2);
        set(json!([]), json!([]));
        pass(&cfg, gh).unwrap();
        assert!(list(&c).is_empty());
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// A lista não pisca: o GitHub devolve o conflito como «ainda calculando» e o CI que recomeça
    /// como «rodando», e o PR que estava travado continua na lista até a leitura dizer que passou.
    #[test]
    fn the_list_keeps_what_was_known_while_github_recalculates() {
        let cfg = config("pisca");
        cfg.ensure_data_dir().unwrap();
        let world = Mutex::new(json!([]));
        let gh = |a: &[&str]| -> Option<String> {
            let mine = world.lock().unwrap().clone();
            (a[0] == "api").then(|| answer(mine, json!([]), json!([]), None))
        };
        let set = |ci: &str, mergeable: &str| {
            *world.lock().unwrap() = json!([open(1, ci, mergeable, json!([]))]);
        };
        let c = db::open(&cfg.db_path()).unwrap();
        let list = |c: &Connection| -> Vec<String> {
            waiting(c).unwrap().into_iter().map(|w| w.what).collect()
        };
        let (red, conflict) = (WAITS[0].to_string(), WAITS[1].to_string());

        // CI vermelho; o CI recomeça (rodando) e continua vermelho até acabar; volta ao verde e sai.
        set("FAILURE", "MERGEABLE");
        pass(&cfg, gh).unwrap();
        assert_eq!(list(&c), std::slice::from_ref(&red));
        set("PENDING", "MERGEABLE");
        pass(&cfg, gh).unwrap();
        assert_eq!(
            list(&c),
            std::slice::from_ref(&red),
            "rodando depois de vermelho fica vermelho"
        );
        set("SUCCESS", "MERGEABLE");
        pass(&cfg, gh).unwrap();
        assert!(list(&c).is_empty());

        // Conflito; a base anda e o GitHub volta a calcular (UNKNOWN): continua até ele dizer que
        // não há mais conflito.
        set("SUCCESS", "CONFLICTING");
        pass(&cfg, gh).unwrap();
        assert_eq!(list(&c), std::slice::from_ref(&conflict));
        set("SUCCESS", "UNKNOWN");
        pass(&cfg, gh).unwrap();
        assert_eq!(list(&c), std::slice::from_ref(&conflict));
        set("SUCCESS", "MERGEABLE");
        pass(&cfg, gh).unwrap();
        assert!(list(&c).is_empty());
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// Rascunho do operador não espera ninguém (aprovado, não está «pronto»), mas o review pedido a
    /// ele conta mesmo num rascunho; e mudança pedida que ele já respondeu com um commit mais novo
    /// espera quem revisa, não ele. Os do operador vêm antes dos reviews pedidos, estes pelo pedido
    /// mais novo, e cada um diz de que tipo é.
    #[test]
    fn drafts_and_answered_reviews_leave_and_own_prs_come_before_reviews() {
        let cfg = config("tipos");
        cfg.ensure_data_dir().unwrap();
        let review = |state: &str, at: &str| json!([{"author": {"login": "ana"}, "state": state, "submittedAt": at}]);
        let pushed = |mut pr: Value, at: &str| {
            pr["commits"]["nodes"][0]["commit"]["committedDate"] = at.into();
            pr
        };
        let draft = |mut pr: Value| {
            pr["isDraft"] = true.into();
            pr
        };
        let updated = |mut pr: Value, at: &str| {
            pr["updatedAt"] = at.into();
            pr
        };
        let mine = json!([
            // Rascunho aprovado e verde: nada a fazer.
            draft(open(
                1,
                "SUCCESS",
                "MERGEABLE",
                review("APPROVED", "2026-12-10T10:00:00Z")
            )),
            // Rascunho com CI vermelho: o operador ainda está escrevendo.
            draft(open(2, "FAILURE", "MERGEABLE", json!([]))),
            // Mudanças pedidas às 10h, commit às 9h: espera o operador.
            pushed(
                open(
                    3,
                    "SUCCESS",
                    "MERGEABLE",
                    review("CHANGES_REQUESTED", "2026-12-10T10:00:00Z")
                ),
                "2026-12-10T09:00:00Z",
            ),
            // Mudanças pedidas às 10h, commit às 11h: espera quem revisa.
            pushed(
                open(
                    4,
                    "SUCCESS",
                    "MERGEABLE",
                    review("CHANGES_REQUESTED", "2026-12-10T10:00:00Z")
                ),
                "2026-12-10T11:00:00Z",
            ),
            open(
                5,
                "SUCCESS",
                "MERGEABLE",
                review("APPROVED", "2026-12-10T10:00:00Z")
            ),
            open(6, "FAILURE", "MERGEABLE", json!([])),
        ]);
        let asked = json!([
            updated(
                open(30, "SUCCESS", "MERGEABLE", json!([])),
                "2026-12-01T10:00:00Z"
            ),
            updated(
                draft(open(31, "SUCCESS", "MERGEABLE", json!([]))),
                "2026-12-09T10:00:00Z"
            ),
            updated(
                open(32, "SUCCESS", "MERGEABLE", json!([])),
                "2026-12-05T10:00:00Z"
            ),
        ]);
        let gh = |a: &[&str]| -> Option<String> {
            (a[0] == "api").then(|| answer(mine.clone(), asked.clone(), json!([]), None))
        };
        pass(&cfg, gh).unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let got: Vec<(String, String)> = waiting(&c)
            .unwrap()
            .into_iter()
            .map(|w| (w.name, w.kind))
            .collect();
        let want = |n: u32, k: &str| (format!("acme/loja#{n}"), k.to_string());
        assert_eq!(
            got,
            [
                want(6, "travada"),
                want(3, "travada"),
                want(5, "pronta"),
                // Os reviews pedidos, o mais novo primeiro; o rascunho dele conta.
                want(31, "review"),
                want(32, "review"),
                want(30, "review"),
            ]
        );
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// O painel tem todos, cada um no seu grupo e com o trabalho de que nasceu; a conversa só ouve da
    /// aprovação e do merge do que nasceu de um trabalho, com certeza de qual.
    #[test]
    fn the_panel_has_every_pr_and_only_a_job_s_own_pr_speaks_in_the_conversation() {
        let cfg = config("painel");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(tasks::dir(&cfg)).unwrap();
        let (now, day) = (now_ms(), time::day_start(now_ms(), 0));
        let job = |id: &str, kind: &str, prs: &[i64]| {
            let mut s = Saved::default();
            (s.task.id, s.task.kind) = (id.into(), kind.into());
            (s.task.state, s.task.ws) = ("pronto".into(), Some("pedidos".into()));
            s.task.started_at = now - 60_000;
            let pr = |n: &i64| tasks::Pr {
                name: format!("acme/loja#{n}"),
                ..Default::default()
            };
            s.task.prs = prs.iter().map(pr).collect();
            if kind == "merge" {
                s.task.link = Some(crate::actions::Link {
                    url: "https://github.com/acme/loja/pull/65".into(),
                    label: "GitHub".into(),
                });
            }
            tasks::save(&tasks::path(&cfg, id), &s).unwrap();
        };
        // O 60 os dois trabalhos citam; o 64 é de antes do começo do trabalho; o 65 o leme mergeou.
        job("trabalho:a", "trabalho", &[60, 61, 62, 64, 65]);
        job("trabalho:b", "trabalho", &[60]);
        job("merge:m", "merge", &[]);
        let ok = |who: &str| json!([{"author": {"login": who}, "state": "APPROVED", "submittedAt": time::iso(now - 30_000)}]);
        let pr = |n: i64, ci: &str, reviews: Value| {
            let mut v = open(n, ci, "MERGEABLE", reviews);
            let created = if n == 64 { now - DAY_MS } else { now };
            v["createdAt"] = time::iso(created).into();
            v["updatedAt"] = time::iso(now - n).into();
            v
        };
        let entered = |n: i64, at: i64, reviews: Value| {
            let mut v = pr(n, "SUCCESS", reviews);
            v["mergedAt"] = time::iso(at).into();
            v
        };
        let world = Mutex::new((json!([]), json!([]), json!([])));
        let detail = AtomicBool::new(false);
        let gh = |a: &[&str]| -> Option<String> {
            let (mine, asked, merged) = world.lock().unwrap().clone();
            if a[0] == "api" {
                return Some(answer(mine, asked, merged, None));
            }
            let n: i64 = a[2].parse().unwrap();
            (n != 61 || detail.load(Ordering::SeqCst)).then_some(
                json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
                       "title": "x", "body": "", "files": [], "mergedAt": time::iso(now),
                       "mergeCommit": {"oid": "abc1234"}})
                .to_string(),
            )
        };
        let c = db::open(&cfg.db_path()).unwrap();
        assert_eq!(pulls(&c, day).unwrap(), (vec![], None), "nunca olhou");
        let quiet = || json!([]);
        *world.lock().unwrap() = (
            json!([pr(61, "SUCCESS", quiet()), pr(62, "SUCCESS", quiet())]),
            quiet(),
            json!([entered(59, now - 2 * DAY_MS, ok("ana"))]),
        );
        pass(&cfg, gh).unwrap();
        let (mut called, mut draft) = (pr(67, "SUCCESS", quiet()), pr(68, "PENDING", quiet()));
        called["reviewRequests"] = json!({"totalCount": 1});
        draft["isDraft"] = true.into();
        *world.lock().unwrap() = (
            json!([
                pr(60, "SUCCESS", ok("ana")),
                pr(61, "SUCCESS", ok("ana")),
                pr(64, "SUCCESS", ok("ana")),
                pr(66, "FAILURE", quiet()),
                called,
                draft
            ]),
            // O 66 é do operador, e o pedido de review foi ao time dele.
            json!([pr(70, "FAILURE", quiet()), pr(66, "FAILURE", quiet())]),
            json!([
                entered(62, now, ok("bia")),
                entered(63, now, ok("ana")),
                entered(65, now, ok("ana")),
                entered(59, now - 2 * DAY_MS, ok("ana"))
            ]),
        );
        pass(&cfg, gh).unwrap();
        let said = |c: &Connection| -> Vec<(String, Option<String>, String, Option<String>)> {
            crate::chat::events_after(&cfg, c, 0)
                .unwrap()
                .into_iter()
                .map(|o| match o {
                    crate::chat::Out::Event {
                        kind,
                        ws,
                        line,
                        link,
                        task,
                        ..
                    } if kind == "pr" => {
                        assert_eq!(task.as_deref(), Some("trabalho:a"));
                        let line = line.split_once(" · ").unwrap().1.to_string();
                        (kind, ws, line, link.map(|l| l.url))
                    }
                    o => panic!("{o:?}"),
                })
                .collect()
        };
        let line = |text: &str, n: i64| {
            (
                "pr".to_string(),
                Some("pedidos".to_string()),
                format!("pedidos · {text}"),
                Some(format!("https://github.com/acme/loja/pull/{n}")),
            )
        };
        let first = [
            line("ana aprovou acme/loja#61", 61),
            line("bia aprovou, e acme/loja#62 entrou", 62),
        ];
        assert_eq!(said(&c), first);
        let oldest: i64 = c
            .query_row("SELECT min(at) FROM event WHERE kind = 'pr'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(oldest >= now, "a hora da passada, e não a da aprovação");
        let (items, at) = pulls(&c, day).unwrap();
        assert!(at.unwrap() >= now);
        let mut got: Vec<(i64, &str, &str, bool)> = (items.iter())
            .map(|p| {
                let n = p.name.split('#').nth(1).unwrap().parse().unwrap();
                (n, p.state.as_str(), p.what.as_str(), p.task.is_some())
            })
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                (60, "revisao", WAITS[4], false),
                (61, "revisao", WAITS[4], true),
                (62, "entrou", "", true),
                (63, "entrou", "", false),
                (64, "revisao", WAITS[4], false),
                (65, "entrou", "", true),
                (66, "vermelho", WAITS[0], false),
                (67, "revisao", "", false),
                (68, "aberto", "rascunho", false),
                (70, "review", WAITS[3], false),
            ],
            "o que entrou anteontem fica de fora"
        );
        // Outra passada igual não repete nada; o merge do que já se disse aprovado diz só o merge.
        pass(&cfg, gh).unwrap();
        assert_eq!(said(&c), first);
        *world.lock().unwrap() = (quiet(), quiet(), json!([entered(61, now, ok("ana"))]));
        // O detalhe do merge falhou nesta passada: ele se diz na seguinte.
        pass(&cfg, gh).unwrap();
        assert_eq!(said(&c), first);
        detail.store(true, Ordering::SeqCst);
        pass(&cfg, gh).unwrap();
        assert_eq!(said(&c)[2..], [line("acme/loja#61 entrou", 61)]);
        // Amanhã, os de hoje saem do painel mesmo sem outra passada.
        assert!(pulls(&c, day + DAY_MS).unwrap().0.is_empty());
        // Sem o gh, o painel fica com o que tinha e com a hora de antes.
        let before = pulls(&c, day).unwrap();
        pass(&cfg, |_: &[&str]| None).unwrap();
        assert_eq!(pulls(&c, day).unwrap(), before);
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    /// A abertura do dia: a primeira passada depois de o leme ficar fechado desde ontem resume, numa
    /// linha, os merges e o que mudou nos PRs, e a conversa mostra só ela.
    #[test]
    fn the_first_pass_of_the_day_sums_up_in_one_line() {
        let cfg = config("dia");
        let now = now_ms();
        let at = time::minute(now - 3_600_000, 0).replace(' ', "T") + ":00Z";
        let world = Mutex::new((
            json!([open(20, "SUCCESS", "MERGEABLE", json!([]))]),
            json!([]),
        ));
        let gh = |a: &[&str]| -> Option<String> {
            let (mine, merged) = world.lock().unwrap().clone();
            match a[0] {
                "api" => Some(answer(mine, json!([]), merged, None)),
                _ => Some(
                    json!({"number": 12, "url": "https://github.com/acme/loja/pull/12",
                           "title": "Lote", "body": "", "files": [], "mergedAt": at,
                           "mergeCommit": {"oid": "abc1234"}})
                    .to_string(),
                ),
            }
        };
        assert!(
            pass(&cfg, gh).unwrap().day.is_none(),
            "a primeira passada só grava"
        );
        // O leme fechou ontem às 19:00; hoje o 20 ficou vermelho e o 12 entrou.
        let c = db::open(&cfg.db_path()).unwrap();
        let yesterday = time::day_start(now, 0) - 5 * 3_600_000;
        db::set_cursor(&c, PRS, yesterday as u64, 0).unwrap();
        *world.lock().unwrap() = (
            json!([open(20, "FAILURE", "MERGEABLE", json!([]))]),
            json!([{"number": 12, "url": "https://github.com/acme/loja/pull/12", "mergedAt": at,
                    "repository": {"nameWithOwner": "acme/loja"}}]),
        );
        let st = pass(&cfg, gh).unwrap();
        let want = "desde ontem às 19:00: 1 PR com CI vermelho · 1 PR mergeado";
        assert_eq!(st.day.as_deref(), Some(want));
        assert_eq!(
            (st.new.len(), st.prs.as_deref()),
            (1, Some("1 PR com CI vermelho"))
        );
        // No banco, os três; na conversa, só o resumo, com o detalhe dos dois.
        let kinds: Vec<String> = c
            .prepare("SELECT kind FROM event ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(kinds, ["merge", "github", "resumo"]);
        let shown = crate::chat::events_after(&cfg, &c, 0).unwrap();
        assert_eq!(shown.len(), 1, "{shown:?}");
        let crate::chat::Out::Event {
            kind,
            line,
            detail,
            items,
            since,
            ..
        } = &shown[0]
        else {
            panic!("{shown:?}")
        };
        assert_eq!(kind, "resumo");
        assert_eq!(*since, Some(yesterday));
        let items: Vec<_> = (items.iter())
            .map(|i| (&*i.name, i.what.join("·"), i.at))
            .collect();
        assert_eq!(
            items,
            [
                ("acme/loja#20", "CI vermelho".to_string(), None),
                (
                    "acme/loja#12",
                    "mergeado".to_string(),
                    time::parse_iso_ms(&at)
                )
            ]
        );
        assert!(line.ends_with(&format!(" · {want}")), "{line}");
        assert_eq!(
            detail,
            &[
                "acme/loja#20 «PR 20» · CI vermelho",
                "acme/loja#12 «Lote» · mergeado"
            ]
        );
        // A passada seguinte, minutos depois, não resume de novo; mais para trás, a data.
        *world.lock().unwrap() = (
            json!([open(20, "SUCCESS", "MERGEABLE", json!([]))]),
            json!([]),
        );
        let st = pass(&cfg, gh).unwrap();
        assert_eq!(
            (st.day, st.prs.as_deref()),
            (None, Some("1 PR voltou ao verde"))
        );
        let old = time::day_start(now, 0) - 3 * DAY_MS + 9 * 3_600_000 + 5 * 60_000;
        assert!(
            when(old, now, 0).ends_with(" às 09:05") && !when(old, now, 0).starts_with("ontem")
        );
        // Noutra manhã, com o resumo desligado nas configurações: a mudança se grava, e a conversa abre sem ela.
        for (on, kinds) in [(false, vec![]), (true, vec!["resumo"])] {
            let set = settings::Settings {
                day_summary: on,
                ..settings::load(&cfg.conf_dir)
            };
            settings::save(&cfg.conf_dir, set).unwrap();
            let last: i64 = c
                .query_row("SELECT max(id) FROM event", [], |r| r.get(0))
                .unwrap();
            let state = if on { "SUCCESS" } else { "FAILURE" };
            db::set_cursor(&c, PRS, yesterday as u64, 0).unwrap();
            *world.lock().unwrap() = (json!([open(20, state, "MERGEABLE", json!([]))]), json!([]));
            let st = pass(&cfg, gh).unwrap();
            assert!(st.prs.is_some() && st.day.is_some() == on);
            let shown: Vec<_> = crate::chat::events_after(&cfg, &c, last)
                .unwrap()
                .into_iter()
                .filter_map(|o| match o {
                    crate::chat::Out::Event { kind, .. } => Some(kind),
                    _ => None,
                })
                .collect();
            assert_eq!(shown, kinds);
        }
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    #[test]
    fn the_detail_and_the_brain_have_a_ceiling() {
        let items: Vec<Value> = (1..=12)
            .map(|n| json!({"pr": format!("acme/loja#{n}"), "titulo": "t", "mudou": ["CI vermelho"]}))
            .collect();
        let p = json!({"itens": items});
        assert_eq!(line(&items), "12 PRs com CI vermelho");
        let d = detail(&p);
        assert_eq!((d.len(), d[6].as_str()), (DETAIL + 1, "+6 PRs"));
        assert!(brain(&p).ends_with("acme/loja#8 e +4"), "{}", brain(&p));
        assert!(detail(&json!({"number": 12})).is_empty());
    }
}
