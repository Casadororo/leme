//! Entidades: chaves `tipo:canônico` tiradas do texto.
//!
//! Os padrões genéricos (PR, issue e repositório do GitHub, branch, caminho, commit) estão aqui.
//! Os da organização vêm do `entities.toml`: regex (`[[padrao]]`), nomes de tabela de um schema
//! (`[[schema]]`), nomes de pasta (`[[pastas]]`) e listas literais (`[[nomes]]`).

use crate::Res;
use crate::config::expand;
use regex::Regex;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Clone)]
struct Pattern {
    kind: String,
    re: Regex,
    template: String,
}

#[derive(Clone)]
pub struct Extractor {
    patterns: Vec<Pattern>,
    words: HashMap<String, String>,
    strip: Vec<String>,
    stability: HashMap<String, f64>,
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("regex de entidade")
}

macro_rules! static_re {
    ($name:ident, $re:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| re($re))
        }
    };
}

static_re!(url_re, r#"https?://[^\s"'<>()\[\]`]+"#);
static_re!(
    path_re,
    r"(?:[A-Za-z]:|~|\.\.?)?[/\\]?(?:[\w@+.-]+[/\\])+[\w@+.-]*\w\.[A-Za-z][A-Za-z0-9]{0,5}\b"
);
static_re!(
    branch_re,
    r"\b(?:feat|feature|fix|bugfix|hotfix|chore|refactor|docs|test|perf|ci|build|style|release)/[\w.-]+(?:/[\w.-]+)*"
);
static_re!(ext_re, r"\.[A-Za-z][A-Za-z0-9]{0,5}$");
static_re!(commit_re, r"\b[0-9a-f]{7,40}\b");

/// Peso de estabilidade por tipo: a parte das menções que volta depois de 90 dias.
fn default_stability(kind: &str) -> f64 {
    match kind {
        "branch" => 0.29,
        "arquivo" => 0.3,
        "repo" => 0.5,
        _ => 0.0, // pr, issue, commit: quase nunca voltam
    }
}

impl Extractor {
    /// `ents` é o `entities.toml`; `repos` dá as pastas a tirar do começo dos caminhos.
    pub fn new(
        ents: &toml::Table,
        repos: &[(String, std::path::PathBuf)],
        home: &Path,
    ) -> Res<Self> {
        let mut x = Extractor {
            patterns: Vec::new(),
            words: HashMap::new(),
            strip: repos
                .iter()
                .map(|(_, p)| {
                    format!(
                        "{}/",
                        p.to_string_lossy().replace('\\', "/").trim_end_matches('/')
                    )
                })
                .collect(),
            stability: HashMap::new(),
        };
        for (kind, tail, template) in [
            ("pr", r"/pull/(\d+)", "${1}/${2}#${3}"),
            ("issue", r"/issues/(\d+)", "${1}/${2}#${3}"),
            ("repo", "", "${1}/${2}"),
        ] {
            x.patterns.push(Pattern {
                kind: kind.into(),
                re: re(&format!(
                    r"https?://github\.com/([\w.-]+)/([\w-]+(?:\.[\w-]+)*?)(?:\.git)?{tail}\b"
                )),
                template: template.into(),
            });
        }
        let s = |t: &toml::Value, k: &str| t.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let list = |t: &toml::Value, k: &str| -> Vec<String> {
            t.get(k)
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let items = |k: &str| {
            ents.get(k)
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
        };
        for t in items("padrao") {
            let kind = s(&t, "tipo").ok_or("entities.toml: [[padrao]] sem tipo")?;
            let rx = s(&t, "regex").ok_or("entities.toml: [[padrao]] sem regex")?;
            x.patterns.push(Pattern {
                re: Regex::new(&rx).map_err(|e| format!("entities.toml: regex de {kind}: {e}"))?,
                template: s(&t, "canonico").unwrap_or_else(|| "${0}".into()),
                kind: kind.clone(),
            });
            x.set_stability(&kind, &t);
        }
        for (section, from) in [("schema", "arquivos"), ("pastas", "em"), ("nomes", "nomes")] {
            for t in items(section) {
                let kind = s(&t, "tipo").ok_or(format!("entities.toml: [[{section}]] sem tipo"))?;
                let ignore = list(&t, "ignorar");
                let mut names = Vec::new();
                match section {
                    "schema" => {
                        for f in list(&t, from) {
                            names.extend(schema_tables(&expand(&f, home)));
                        }
                    }
                    "pastas" => {
                        let dir = expand(&s(&t, from).unwrap_or_default(), home);
                        match std::fs::read_dir(&dir) {
                            Ok(rd) => names.extend(
                                rd.flatten()
                                    .filter(|e| e.path().is_dir())
                                    .map(|e| e.file_name().to_string_lossy().into_owned()),
                            ),
                            Err(e) => eprintln!("leme: entities.toml: {}: {e}", dir.display()),
                        }
                    }
                    _ => names = list(&t, from),
                }
                for n in names.into_iter().filter(|n| !ignore.contains(n)) {
                    // «dono/nome» casa a palavra «nome» e guarda o canônico inteiro.
                    let word = n.rsplit('/').next().unwrap_or(&n).to_lowercase();
                    x.words.insert(word, format!("{kind}:{n}"));
                }
                x.set_stability(&kind, &t);
            }
        }
        Ok(x)
    }

    fn set_stability(&mut self, kind: &str, t: &toml::Value) {
        if let Some(v) = t
            .get("estabilidade")
            .and_then(|v| v.as_float().or(v.as_integer().map(|i| i as f64)))
        {
            self.stability.insert(kind.to_string(), v);
        }
    }

    pub fn stability(&self, kind: &str) -> f64 {
        self.stability
            .get(kind)
            .copied()
            .unwrap_or_else(|| default_stability(kind))
    }

    pub fn extract(&self, text: &str) -> Vec<String> {
        let mut out = BTreeSet::new();
        let mut buf = String::new();
        for p in &self.patterns {
            for c in p.re.captures_iter(text) {
                buf.clear();
                c.expand(&p.template, &mut buf);
                out.insert(format!("{}:{}", p.kind, buf));
            }
        }
        let rest = url_re().replace_all(text, " ");
        for m in path_re().find_iter(&rest) {
            if let Some(p) = self.canon_path(m.as_str()) {
                out.insert(format!("arquivo:{p}"));
            }
        }
        for m in branch_re().find_iter(&rest) {
            let b = m.as_str().trim_end_matches(['.', '-']);
            if !ext_re().is_match(b) {
                out.insert(format!("branch:{b}"));
            }
        }
        let bytes = rest.as_bytes();
        for m in commit_re().find_iter(&rest) {
            let h = m.as_str();
            let near_dash = |i: Option<&u8>| i == Some(&b'-');
            if (h.len() <= 12 || h.len() == 40)
                && h.bytes().any(|b| b.is_ascii_digit())
                && h.bytes().any(|b| b.is_ascii_lowercase())
                && !near_dash(m.start().checked_sub(1).and_then(|i| bytes.get(i)))
                && !near_dash(bytes.get(m.end()))
            {
                out.insert(format!("commit:{h}"));
            }
        }
        if !self.words.is_empty() {
            for tok in rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
                if tok.len() >= 3
                    && let Some(id) = self.words.get(&tok.to_ascii_lowercase())
                {
                    out.insert(id.clone());
                }
            }
        }
        out.into_iter().collect()
    }

    /// Caminho relativo à raiz do repositório quando dá para saber; senão, como veio (sempre com `/`).
    fn canon_path(&self, s: &str) -> Option<String> {
        let norm = s.replace('\\', "/");
        if norm.starts_with("/tmp/") {
            return None; // arquivo temporário de uma sessão, não do projeto
        }
        let mut p = norm.trim_start_matches("./");
        if let Some(i) = p.find("/.claude/worktrees/") {
            let after = &p[i + "/.claude/worktrees/".len()..];
            p = after.split_once('/').map_or(after, |x| x.1);
        }
        for pre in &self.strip {
            if let Some(r) = p.strip_prefix(pre.as_str()) {
                p = r;
                break;
            }
        }
        (!p.is_empty() && p.contains('/')).then(|| p.to_string())
    }
}

/// Nomes de tabela de um `schema.rb` do Rails (`create_table "x"`) ou de um SQL (`CREATE TABLE x`).
fn schema_tables(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("leme: entities.toml: não li {}", path.display());
        return Vec::new();
    };
    let rx = re(
        r#"(?m)^\s*create_table\s+"(?:\w+\.)?(\w+)"|(?i)\bcreate\s+table\s+(?:if\s+not\s+exists\s+)?(?:"?\w+"?\.)?"?(\w+)"?"#,
    );
    rx.captures_iter(&text)
        .filter_map(|c| c.get(1).or(c.get(2)).map(|m| m.as_str().to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extractor() -> Extractor {
        let dir = std::env::temp_dir().join(format!("leme-ent-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("vendor/pagamentos")).unwrap();
        std::fs::create_dir_all(dir.join("vendor/config")).unwrap();
        std::fs::write(
            dir.join("schema.rb"),
            "  create_table \"tabela_pedidos\", force: :cascade do |t|\n  create_table \"tags\" do |t|\n",
        )
        .unwrap();
        let d = dir.to_string_lossy().replace('\\', "/");
        let toml: toml::Table = format!(
            r#"
            [[padrao]]
            tipo = "card"
            regex = 'https://cards\.example\.com/boards/[\w-]+/cards/(\d+)'
            canonico = '${{1}}'
            [[schema]]
            tipo = "tabela"
            arquivos = ["{d}/schema.rb"]
            ignorar = ["tags"]
            estabilidade = 0.27
            [[pastas]]
            tipo = "modulo"
            em = "{d}/vendor"
            ignorar = ["config"]
            [[nomes]]
            tipo = "repo"
            nomes = ["acme/loja"]
            "#,
        )
        .parse()
        .unwrap();
        let repos = vec![("acme/loja".to_string(), "/src/loja".into())];
        Extractor::new(&toml, &repos, Path::new("/home/x")).unwrap()
    }

    #[test]
    fn extracts_generic_and_configured() {
        let x = extractor();
        let text = "Corrigido em https://github.com/acme/loja/pull/42 (issue https://github.com/acme/loja/issues/7). \
            O card https://cards.example.com/boards/time/cards/123 pede mexer na tabela_pedidos e em tags; \
            o código fica em vendor/pagamentos/app/models/pedido.rb:12, /src/loja/.claude/worktrees/wt/lib/a.rs e \
            /src/loja/db/schema.rb. Branch feat/login-rapido, commit 2d25f40, sessão 4cd72b4d-4874-43c9. A loja e o config.";
        let got = x.extract(text);
        for want in [
            "pr:acme/loja#42",
            "issue:acme/loja#7",
            "repo:acme/loja",
            "card:123",
            "tabela:tabela_pedidos",
            "modulo:pagamentos",
            "arquivo:vendor/pagamentos/app/models/pedido.rb",
            "arquivo:lib/a.rs",
            "arquivo:db/schema.rb",
            "branch:feat/login-rapido",
            "commit:2d25f40",
        ] {
            assert!(got.iter().any(|g| g == want), "faltou {want} em {got:?}");
        }
        for unwanted in ["tabela:tags", "modulo:config", "commit:4cd72b4d"] {
            assert!(
                !got.iter().any(|g| g == unwanted),
                "sobrou {unwanted} em {got:?}"
            );
        }
        assert_eq!(x.stability("tabela"), 0.27);
        assert_eq!(x.stability("pr"), 0.0);
    }

    #[test]
    fn a_file_is_not_a_branch() {
        let got = extractor().extract("veja docs/plano.md e test/fixtures/a.json");
        assert!(got.iter().all(|g| !g.starts_with("branch:")), "{got:?}");
        assert!(got.contains(&"arquivo:docs/plano.md".to_string()));
    }
}
