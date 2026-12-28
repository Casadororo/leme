//! Merge de PR pelo `gh`: T3, difícil de desfazer (`.claude/rules/seguranca.md`). Só com a ordem
//! explícita do operador no turno, e o cartão só aprova com o nome do PR digitado. O merge usa o head
//! que o operador viu (`--match-head-commit`): um push depois da proposta faz o `gh` recusar.

use crate::Res;
use crate::actions::{self, Done, Halt};
use crate::config::Config;
use serde_json::{Value, json};

/// O `gh` (ou o de `LEME_GH`, nos testes e no demo), rodando na `run/` do leme.
pub(crate) fn gh(cfg: &Config, args: &[&str]) -> Res<String> {
    gh_in(&cfg.data_dir.join("run"), args)
}

fn gh_in(dir: &std::path::Path, args: &[&str]) -> Res<String> {
    let prog = std::env::var("LEME_GH").unwrap_or_else(|_| "gh".into());
    let out = crate::platform::program(&prog)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("não rodei o gh: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("o gh recusou: {}", err.trim()).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `dono/repo#12` ou o link do PR no GitHub → (`dono/repo`, 12).
pub fn parse(pr: &str) -> Option<(String, u64)> {
    let pr = pr.trim();
    if let Some(rest) = pr.strip_prefix("https://github.com/") {
        let mut parts = rest.split('/');
        let (owner, repo, pull, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        return (pull == "pull").then(|| Some((format!("{owner}/{repo}"), n.parse().ok()?)))?;
    }
    let (repo, n) = pr.split_once('#')?;
    let ok = repo.split('/').count() == 2 && !repo.starts_with('/') && !repo.ends_with('/');
    ok.then(|| Some((repo.to_string(), n.parse().ok()?)))?
}

fn view(cfg: &Config, repo: &str, n: u64) -> Res<Value> {
    let out = gh(
        cfg,
        &[
            "pr",
            "view",
            &n.to_string(),
            "--repo",
            repo,
            "--json",
            "state,headRefOid,title,isDraft,statusCheckRollup,reviewDecision,latestReviews,reviewRequests,mergeable,additions,deletions,changedFiles",
        ],
    )?;
    Ok(serde_json::from_str(&out)?)
}

/// De qual PR é este merge, para o portão de um trabalho: o número, a branch, quando foi criado e o que um
/// bypass pularia.
pub fn head(dir: &std::path::Path, repo: &str, pr: &str) -> Res<Value> {
    let what = "number,headRefName,createdAt,reviewDecision,statusCheckRollup";
    Ok(serde_json::from_str(&gh_in(
        dir,
        &["pr", "view", pr, "--repo", repo, "--json", what],
    )?)?)
}

/// Os checks que falharam, pelo nome, que vem do repositório: uma linha curta, sem crase.
fn failed(v: &Value) -> Vec<String> {
    let all = v["statusCheckRollup"].as_array().into_iter().flatten();
    all.filter(|r| RED.contains(&state_of(r)))
        .filter_map(|r| r["name"].as_str().or(r["context"].as_str()))
        .map(|n| {
            let n: String = n.chars().filter(|c| !c.is_control() && *c != '`').collect();
            crate::context::cut(n.trim(), 40)
        })
        .collect()
}

/// O que um merge com bypass passa por cima, em meia linha, como se lê depois de «entrou».
pub fn skipped(v: &Value) -> String {
    let mut out = vec![];
    match v["reviewDecision"].as_str() {
        Some("REVIEW_REQUIRED") => out.push("sem a aprovação obrigatória".to_string()),
        Some("CHANGES_REQUESTED") => out.push("com mudanças pedidas".into()),
        _ => {}
    }
    match (&failed(v)[..], ci(v)) {
        ([one], _) => out.push(format!("com o check {one} falhando")),
        ([one, ..], _) => out.push(format!("com o check {one} e outros falhando")),
        (_, "vermelho") => out.push("com o CI vermelho".into()),
        (_, "rodando") => out.push("com o CI ainda rodando".into()),
        _ => {}
    }
    match out.is_empty() {
        true => "passando por cima das regras do repositório".into(),
        false => out.join(" e "),
    }
}

/// O GitHub recusou o merge só por uma regra do repositório, que um administrador pode passar por cima.
fn only_the_rule(error: &str) -> bool {
    let e = error.to_lowercase();
    !e.contains("cleanly")
        && [
            "base branch policy",
            "`--admin` flag",
            "approving review",
            "required status check",
            "rule violations",
            "not up to date",
        ]
        .iter()
        .any(|w| e.contains(w))
}

const RED: &[&str] = &[
    "FAILURE",
    "ERROR",
    "CANCELLED",
    "TIMED_OUT",
    "ACTION_REQUIRED",
];

fn state_of(r: &Value) -> &str {
    r["conclusion"]
        .as_str()
        .or(r["state"].as_str())
        .unwrap_or("")
}

/// O CI do PR pelo `statusCheckRollup`: `vermelho` se algum falhou, `rodando` se algum não acabou,
/// `verde` com todos bem e `sem` sem nenhum.
fn ci(v: &Value) -> &'static str {
    let runs = v["statusCheckRollup"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if runs.is_empty() {
        "sem"
    } else if runs.iter().any(|r| RED.contains(&state_of(r))) {
        "vermelho"
    } else if runs.iter().any(|r| {
        matches!(
            r["status"].as_str(),
            Some("IN_PROGRESS" | "QUEUED" | "PENDING")
        ) || state_of(r) == "PENDING"
    }) {
        "rodando"
    } else {
        "verde"
    }
}

/// O que o cartão do merge mostra que o leme conferiu: o CI, as aprovações, o conflito e o tamanho.
fn checks(v: &Value) -> Vec<String> {
    let approved = v["latestReviews"]
        .as_array()
        .map_or(0, |r| r.iter().filter(|x| x["state"] == "APPROVED").count());
    let mut out = vec![
        match ci(v) {
            "sem" => "sem CI".to_string(),
            c => format!("CI {c}"),
        },
        match (v["reviewDecision"].as_str(), approved) {
            (Some("CHANGES_REQUESTED"), _) => "mudanças pedidas".into(),
            (_, 0) => "sem aprovação".into(),
            (_, 1) => "1 aprovação".into(),
            (_, n) => format!("{n} aprovações"),
        },
    ];
    match v["mergeable"].as_str() {
        Some("MERGEABLE") => out.push("sem conflito".into()),
        Some("CONFLICTING") => out.push("com conflito".into()),
        _ => {}
    }
    if let Some(n) = v["changedFiles"].as_u64() {
        out.push(format!(
            "{n} arquivo{} · +{} −{}",
            if n == 1 { "" } else { "s" },
            v["additions"].as_u64().unwrap_or(0),
            v["deletions"].as_u64().unwrap_or(0)
        ));
    }
    out
}

/// O estado de um PR como o painel o mostra: `mergeado`, `fechado`, `CI vermelho`, `em revisão`
/// (alguém revisou ou foi chamado a revisar) ou `aberto`.
pub fn state(v: &Value) -> &'static str {
    let any = |k: &str| v[k].as_array().is_some_and(|a| !a.is_empty());
    match v["state"].as_str() {
        Some("MERGED") => "mergeado",
        Some("CLOSED") => "fechado",
        _ if ci(v) == "vermelho" => "CI vermelho",
        _ if any("latestReviews") || any("reviewRequests") => "em revisão",
        _ => "aberto",
    }
}

/// O que o painel mostra de um PR, e o que se pede ao `gh` para isso.
const SHOWN: &str = "number,title,state,statusCheckRollup,latestReviews,reviewRequests,createdAt";

fn shown(repo: &str, v: &Value) -> (crate::tasks::Pr, i64) {
    let pr = crate::tasks::Pr {
        name: format!("{repo}#{}", v["number"]),
        title: v["title"].as_str().unwrap_or_default().into(),
        state: state(v).into(),
    };
    let created = v["createdAt"].as_str().and_then(crate::time::parse_iso_ms);
    (pr, created.unwrap_or(0))
}

/// Os PRs de uma branch (a do trabalho), com o estado de cada um e quando foi criado.
pub fn of_branch(cfg: &Config, repo: &str, branch: &str) -> Res<Vec<(crate::tasks::Pr, i64)>> {
    let out = gh(
        cfg,
        &[
            "pr", "list", "--repo", repo, "--head", branch, "--state", "all", "--json", SHOWN,
        ],
    )?;
    let list: Vec<Value> = serde_json::from_str(&out)?;
    Ok(list.iter().map(|v| shown(repo, v)).collect())
}

/// Um PR pelo número, como o painel o mostra, e quando foi criado.
pub fn one(cfg: &Config, repo: &str, n: u64) -> Res<(crate::tasks::Pr, i64)> {
    let out = gh(
        cfg,
        &[
            "pr",
            "view",
            &n.to_string(),
            "--repo",
            repo,
            "--json",
            SHOWN,
        ],
    )?;
    Ok(shown(repo, &serde_json::from_str(&out)?))
}

/// A proposta de um merge: o PR aberto, o head que o operador vai ver e o nome que ele digita
/// (`alvo`) para aprovar.
pub fn proposal(cfg: &Config, pr: &str) -> Res<Value> {
    let (repo, n) = parse(pr).ok_or(format!("«{pr}» não é um PR (dono/repo#12 ou o link)"))?;
    let v = view(cfg, &repo, n)?;
    if v["state"] != "OPEN" {
        return Err(format!("{repo}#{n} não está aberto: {}", v["state"]).into());
    }
    if v["isDraft"] == true {
        return Err(format!("{repo}#{n} é rascunho").into());
    }
    let sha = v["headRefOid"].as_str().ok_or("o gh não deu o head")?;
    Ok(
        json!({"alvo": format!("{repo}#{n}"), "repo": repo, "numero": n, "sha": sha,
        "texto": v["title"], "checks": checks(&v)}),
    )
}

/// Os argumentos do cartão de um merge que o GitHub recusou pela regra do repositório: o mesmo PR, com bypass.
pub fn with_bypass(args: &Value) -> Value {
    let mut a = args.clone();
    a["bypass"] = true.into();
    a["recusado"] = true.into();
    a
}

/// T3, aprovado com o nome digitado: confere de novo que o PR está aberto no mesmo head e sem um aviso
/// ruim que o cartão não mostrava (ele pode ter esperado dias), faz o merge com esse head e confere que
/// entrou. Com `bypass`, o merge passa por cima das regras do repositório; sem ele, uma recusa só por uma
/// regra é [`Halt::Stale`]: nada foi feito, e o cartão volta oferecendo o bypass ([`with_bypass`]).
pub fn run(cfg: &Config, args: &Value) -> Res<Done> {
    let s = |k: &str| args[k].as_str().unwrap_or_default();
    let (repo, sha) = (s("repo"), s("sha"));
    let n = args["numero"].as_u64().ok_or("falta o número do PR")?;
    let v = view(cfg, repo, n)?;
    if v["state"] != "OPEN" {
        return Err(format!("{repo}#{n} não está mais aberto: {}", v["state"]).into());
    }
    if v["headRefOid"] != sha {
        return Err(format!(
            "{repo}#{n} mudou desde a proposta: o head era {}, agora é {}",
            &sha[..sha.len().min(7)],
            v["headRefOid"]
                .as_str()
                .map_or("?", |h| &h[..h.len().min(7)])
        )
        .into());
    }
    let shown: Vec<String> = serde_json::from_value(args["checks"].clone()).unwrap_or_default();
    let worse: Vec<String> = checks(&v)
        .into_iter()
        .filter(|c| actions::bad_check(c) && !shown.contains(c))
        .collect();
    if !worse.is_empty() {
        return Err(format!(
            "{repo}#{n} mudou desde o cartão, que mostrava «{}»: agora está com «{}». Nada foi feito; \
             peça o merge de novo para ver um cartão com o estado de agora",
            shown.join(" · "),
            worse.join(" · ")
        )
        .into());
    }
    let number = n.to_string();
    let bypass = args["bypass"] == true;
    let mut merge = vec!["pr", "merge", &number, "--repo", repo, "--merge"];
    merge.extend(["--match-head-commit", sha]);
    merge.extend(bypass.then_some("--admin"));
    if let Err(e) = gh(cfg, &merge) {
        if !bypass && only_the_rule(&e.to_string()) {
            return Err(Halt::Stale(format!(
                "o GitHub recusou o merge de {repo}#{n} pela regra do repositório, e nada foi feito. O cartão \
                 voltou oferecendo o bypass."
            ))
            .into());
        }
        return Err(e);
    }
    // O PR é do GitHub: o link é o endereço dele, e o merge volta na hora; a conferência de que o PR
    // entrou segue atrás.
    let link = actions::link_from(&format!("https://github.com/{repo}/pull/{n}"), args, "");
    let (cfg, repo) = (cfg.clone(), repo.to_string());
    Ok(Done {
        said: match bypass {
            true => format!("{repo}#{n} mergeado com bypass: entrou {}", skipped(&v)),
            false => format!("{repo}#{n} mergeado"),
        },
        link,
        check: Some(Box::new(move || match view(&cfg, &repo, n) {
            Ok(after) if after["state"] == "MERGED" => "conferido: o PR entrou".into(),
            Ok(after) => format!("o gh aceitou o merge, mas o PR está {}", after["state"]),
            Err(e) => format!("a conferência falhou: {e}"),
        })),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fronts::tests::config;

    /// Um `gh` falso, um só por processo de teste: o PR 12 está aberto no head `abc1234…` até o
    /// merge (que grava os argumentos em `gh-merge.txt` e o marca como mergeado); o 13 mudou de
    /// head; o 14 é rascunho.
    pub fn use_fake_gh() {
        static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        ONCE.get_or_init(|| {
            let path = crate::fake_cli::bin("gh");
            // SAFETY: só os testes leem LEME_GH, e o valor é o mesmo para todos.
            unsafe { std::env::set_var("LEME_GH", path) };
        });
    }

    /// O cartão do merge diz o que o leme conferiu, e o painel o estado de cada PR, pelo que o `gh`
    /// devolve.
    #[test]
    fn reads_the_checks_and_the_state_of_a_pr() {
        let green = json!({"state": "OPEN", "mergeable": "MERGEABLE", "changedFiles": 3,
            "additions": 46, "deletions": 7,
            "statusCheckRollup": [{"status": "COMPLETED", "conclusion": "SUCCESS"},
                                  {"state": "SUCCESS"}],
            "latestReviews": [{"state": "APPROVED"}, {"state": "COMMENTED"}]});
        assert_eq!(
            checks(&green),
            [
                "CI verde",
                "1 aprovação",
                "sem conflito",
                "3 arquivos · +46 −7"
            ]
        );
        assert_eq!(state(&green), "em revisão");
        let red = json!({"state": "OPEN", "mergeable": "CONFLICTING",
            "statusCheckRollup": [{"status": "COMPLETED", "conclusion": "FAILURE"},
                                  {"status": "IN_PROGRESS"}],
            "reviewDecision": "CHANGES_REQUESTED"});
        assert_eq!(
            checks(&red),
            ["CI vermelho", "mudanças pedidas", "com conflito"]
        );
        assert_eq!(state(&red), "CI vermelho");
        let running = json!({"statusCheckRollup": [{"status": "QUEUED"}]});
        assert_eq!(checks(&running)[0], "CI rodando");
        assert_eq!(state(&json!({"state": "OPEN"})), "aberto");
        assert_eq!(checks(&json!({}))[..2], ["sem CI", "sem aprovação"]);
        assert_eq!(state(&json!({"state": "MERGED"})), "mergeado");
        assert_eq!(state(&json!({"state": "CLOSED"})), "fechado");
    }

    /// O que o bypass pula, em meia linha, e o que conta como recusa só pela regra do repositório.
    #[test]
    fn says_what_a_bypass_skips() {
        let red = json!({"name": "lint`\n", "status": "COMPLETED", "conclusion": "FAILURE"});
        for (v, want) in [
            (
                json!({"reviewDecision": "REVIEW_REQUIRED"}),
                "sem a aprovação obrigatória",
            ),
            (
                json!({"reviewDecision": "REVIEW_REQUIRED", "statusCheckRollup": [red]}),
                "sem a aprovação obrigatória e com o check lint falhando",
            ),
            (
                json!({"statusCheckRollup": [{"status": "QUEUED"}]}),
                "com o CI ainda rodando",
            ),
            (json!({}), "passando por cima das regras do repositório"),
        ] {
            assert_eq!(skipped(&v), want);
        }
        assert!(only_the_rule(
            "o gh recusou: GraphQL: At least 1 approving review is required"
        ));
        assert!(!only_the_rule(
            "the merge commit cannot be cleanly created; use the `--admin` flag"
        ));
        assert!(!only_the_rule("connection reset by peer"));
    }

    /// A regra do repositório não é falha: o cartão volta oferecendo o bypass, e só ele leva o `--admin`.
    #[test]
    fn a_rule_refusal_offers_the_bypass() {
        use_fake_gh();
        let cfg = config("bypass");
        cfg.ensure_data_dir().unwrap();
        let run_dir = cfg.data_dir.join("run");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(run_dir.join("sem-aprovacao-12"), "").unwrap();
        let p = proposal(&cfg, "acme/loja#12").unwrap();
        let err = run(&cfg, &p).map(|d| d.said).unwrap_err();
        assert!(matches!(err.downcast_ref(), Some(Halt::Stale(_))), "{err}");
        assert!(!run_dir.join("gh-merge.txt").exists());
        let done = run(&cfg, &with_bypass(&p)).unwrap();
        assert_eq!(
            done.said,
            "acme/loja#12 mergeado com bypass: entrou sem a aprovação obrigatória"
        );
        let merge = std::fs::read_to_string(run_dir.join("gh-merge.txt")).unwrap();
        assert_eq!(
            merge.trim(),
            "pr merge 12 --repo acme/loja --merge --match-head-commit abc1234def --admin"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn parses_the_pr_reference() {
        assert_eq!(parse("acme/loja#12"), Some(("acme/loja".into(), 12)));
        assert_eq!(
            parse("https://github.com/acme/loja/pull/12"),
            Some(("acme/loja".into(), 12))
        );
        assert_eq!(parse("loja#12"), None);
        assert_eq!(parse("acme/loja#x"), None);
        assert_eq!(parse("https://github.com/acme/loja/issues/12"), None);
    }

    /// O merge usa o head que o operador viu, e recusa se ele mudou.
    #[test]
    fn merges_only_the_head_the_operator_saw() {
        use_fake_gh();
        let cfg = config("merge");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(cfg.data_dir.join("run")).unwrap();
        let p = proposal(&cfg, "acme/loja#12").unwrap();
        assert_eq!(p["alvo"], "acme/loja#12");
        assert_eq!(p["sha"], "abc1234def");
        let done = run(&cfg, &p).unwrap();
        assert_eq!(done.said, "acme/loja#12 mergeado");
        assert_eq!(
            done.link.as_ref().unwrap().url,
            "https://github.com/acme/loja/pull/12"
        );
        assert_eq!(done.check.unwrap()(), "conferido: o PR entrou");
        let merge = std::fs::read_to_string(cfg.data_dir.join("run/gh-merge.txt")).unwrap();
        assert_eq!(
            merge.trim(),
            "pr merge 12 --repo acme/loja --merge --match-head-commit abc1234def"
        );
        assert!(
            proposal(&cfg, "acme/loja#12")
                .unwrap_err()
                .to_string()
                .contains("não está aberto")
        );
        // O CI ficou vermelho enquanto o cartão esperava: nada se faz, e o motivo diz o que mudou.
        let old = proposal(&cfg, "acme/loja#15").unwrap();
        std::fs::write(cfg.data_dir.join("run/ci-vermelho-15"), "").unwrap();
        let err = run(&cfg, &old).unwrap_err().to_string();
        assert!(err.contains("agora está com «CI vermelho»"), "{err}");
        // Com o vermelho à vista no cartão, a decisão é do operador.
        let red = proposal(&cfg, "acme/loja#15").unwrap();
        assert!(run(&cfg, &red).is_ok());
        let moved = proposal(&cfg, "acme/loja#13").unwrap();
        let err = run(&cfg, &moved).unwrap_err().to_string();
        assert!(err.contains("o head era abc1234, agora é fff9999"), "{err}");
        assert!(
            proposal(&cfg, "acme/loja#14")
                .unwrap_err()
                .to_string()
                .contains("rascunho")
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
