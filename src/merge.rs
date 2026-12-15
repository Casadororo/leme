//! Merge de PR pelo `gh`: T3, difícil de desfazer (`.claude/rules/seguranca.md`). Só com a ordem
//! explícita do operador no turno, e o cartão só aprova com o nome do PR digitado. O merge usa o head
//! que o operador viu (`--match-head-commit`): um push depois da proposta faz o `gh` recusar.

use crate::Res;
use crate::config::Config;
use serde_json::{Value, json};
use std::process::Command;

/// O `gh` (ou o de `LEME_GH`, nos testes e no demo), rodando na `run/` do leme.
fn gh(cfg: &Config, args: &[&str]) -> Res<String> {
    let prog = std::env::var("LEME_GH").unwrap_or_else(|_| "gh".into());
    let out = Command::new(prog)
        .args(args)
        .current_dir(cfg.data_dir.join("run"))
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
            "state,headRefOid,title,isDraft",
        ],
    )?;
    Ok(serde_json::from_str(&out)?)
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
        "texto": v["title"]}),
    )
}

/// T3, aprovado com o nome digitado: confere de novo que o PR está aberto no mesmo head, faz o merge
/// com esse head e confere que entrou.
pub fn run(cfg: &Config, args: &Value) -> Res<String> {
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
    gh(
        cfg,
        &[
            "pr",
            "merge",
            &n.to_string(),
            "--repo",
            repo,
            "--merge",
            "--match-head-commit",
            sha,
        ],
    )?;
    let after = view(cfg, repo, n)?;
    Ok(if after["state"] == "MERGED" {
        format!("{repo}#{n} mergeado e conferido")
    } else {
        format!(
            "{repo}#{n}: o gh aceitou o merge, mas o PR está {}",
            after["state"]
        )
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
            let path = std::env::temp_dir().join(format!("leme-gh-falso-{}.sh", std::process::id()));
            std::fs::write(
                &path,
                r#"#!/bin/sh
case "$1 $2" in
  "pr view")
    state=OPEN; [ -f "merged-$3" ] && state=MERGED
    head=abc1234def; [ "$3" = 13 ] && [ -f seen-13 ] && head=fff9999aaa; touch "seen-$3"
    draft=false; [ "$3" = 14 ] && draft=true
    printf '{"state":"%s","headRefOid":"%s","title":"Dedup na importação em lote","isDraft":%s}\n' "$state" "$head" "$draft";;
  "pr merge")
    echo "$@" >> gh-merge.txt; touch "merged-$3";;
  *) exit 1;;
esac
"#,
            )
            .unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
            // SAFETY: só os testes leem LEME_GH, e o valor é o mesmo para todos.
            unsafe { std::env::set_var("LEME_GH", path) };
        });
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
        assert_eq!(run(&cfg, &p).unwrap(), "acme/loja#12 mergeado e conferido");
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
