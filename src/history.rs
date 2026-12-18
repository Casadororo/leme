//! O histórico, só de leitura: os comandos de `git` e de `gh` que a pesquisa e o cérebro rodam pela
//! ferramenta de comandos do Claude Code. O portão (`leme portao`) confere cada um antes de rodar:
//!
//! - **Um comando só, sem nada que o shell expanda:** nenhum encadeamento, substituição ou
//!   redirecionamento (`;`, `&`, `|`, `$`, crase, `>`, `<`, quebra de linha), em lugar nenhum, nem
//!   entre aspas; fora de aspas, só letras, números e `-_./:=@^~,%+` (nada de glob, chave, til no
//!   começo, barra invertida). Assim as palavras que o portão confere são as que o programa recebe.
//! - **git:** `git -C <uma pasta da regra> <log|show|diff|branch|tag|rev-parse|merge-base|ls-tree|
//!   cat-file|ls-remote>`, cada um com uma lista fechada de opções pelo nome inteiro (o git aceita
//!   abreviação: `--out` seria `--output`, que escreve arquivo). Nada de caminho absoluto, `..`, `~`
//!   nem arquivo de segredo nos argumentos; `branch` e `tag` só listam; `ls-remote` só com o nome
//!   do remoto. Nada de `fetch`, `checkout`, `reset` nem `push`: o estado remoto vem do `gh`.
//! - **gh:** `pr view|list|diff|checks`, `run list|view` e `issue view` com `-R <um repositório da
//!   regra>`, sem `--web`; `api` só com GET, sem `-f`, `-F` nem `--input`, e só em
//!   `repos/<um repositório da regra>/…`.
//!
//! O que o `gh` traz escrito por outras pessoas (corpo e comentários de PR e de issue, reviews, log
//! de CI) é texto de terceiros: [`third_party`] diz quando, e o turno fica contaminado.

use crate::worker::{BLOCKED, inside};
use serde_json::Value;

/// As regras de permissão (`--allowedTools`) da ferramenta de comandos: só estes começos rodam,
/// ainda que o portão falhe. O portão confere o resto.
pub const ALLOWED: &[&str] = &[
    "Bash(git -C *)",
    "Bash(gh pr view *)",
    "Bash(gh pr list *)",
    "Bash(gh pr diff *)",
    "Bash(gh pr checks *)",
    "Bash(gh run list *)",
    "Bash(gh run view *)",
    "Bash(gh issue view *)",
    "Bash(gh api *)",
    // Os filtros que só leem o que o comando de antes imprime (`filter`): o Claude Code confere cada
    // parte de um encadeamento contra estas regras, e o portão confere de novo.
    "Bash(head *)",
    "Bash(tail *)",
    "Bash(wc *)",
    "Bash(sort *)",
    "Bash(uniq *)",
    "Bash(cut *)",
    "Bash(grep *)",
];

/// Em lugar nenhum do comando, nem entre aspas.
const CHAINS: &[char] = &[';', '&', '|', '$', '`', '>', '<', '\n', '\r'];
/// Fora de aspas, além de letras e números.
const PLAIN: &str = "-_./:=@^~,%+";

/// As palavras do comando como o shell as entregaria ao programa, ou o motivo da recusa.
pub fn words(cmd: &str) -> Result<Vec<String>, String> {
    if let Some(c) = cmd.chars().find(|c| CHAINS.contains(c)) {
        let c = if c == '\n' || c == '\r' {
            "quebra de linha".to_string()
        } else {
            format!("«{c}»")
        };
        return Err(format!(
            "{c} encadeia, substitui ou redireciona: rode um comando só, sem isso nem entre aspas"
        ));
    }
    let (mut out, mut word, mut started) = (Vec::new(), String::new(), false);
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' | '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some(q) if q == c => break,
                        Some('\\' | '!') if c == '"' => {
                            return Err("barra invertida ou «!» entre aspas duplas: use aspas \
                                        simples"
                                .into());
                        }
                        Some(x) => word.push(x),
                        None => return Err("aspas sem fechar".into()),
                    }
                }
            }
            '~' if word.is_empty() || word.ends_with(['=', ':']) => {
                return Err("«~» vira a pasta pessoal: escreva o caminho inteiro".into());
            }
            c if c.is_alphanumeric() || PLAIN.contains(c) => {
                started = true;
                word.push(c);
            }
            c => {
                return Err(format!(
                    "«{c}» fora de aspas: ponha esse argumento entre aspas simples"
                ));
            }
        }
    }
    if started {
        out.push(word);
    }
    Ok(out)
}

/// Uma opção de um subcomando do git: `--nome` ou `--nome=valor` pelo nome inteiro, ou a curta.
struct Git {
    sub: &'static str,
    long: &'static [&'static [&'static str]],
    short: &'static [&'static str],
    /// Curtas que levam o valor colado (`-n5`, `-Sfrete`).
    glued: &'static [char],
    /// `branch` e `tag`: argumento solto só listando (senão, ele cria).
    lists: bool,
}

const DIFF: &[&str] = &[
    "stat",
    "shortstat",
    "numstat",
    "name-only",
    "name-status",
    "patch",
    "no-patch",
    "unified",
    "word-diff",
    "diff-filter",
    "ignore-space-change",
    "ignore-all-space",
    "find-renames",
    "summary",
    "compact-summary",
    "dirstat",
    "color",
    "no-color",
    "abbrev",
    "full-index",
    "raw",
    "relative",
    "histogram",
    "minimal",
];
const LOG: &[&str] = &[
    "oneline",
    "graph",
    "decorate",
    "no-decorate",
    "all",
    "branches",
    "remotes",
    "tags",
    "first-parent",
    "merges",
    "no-merges",
    "max-count",
    "skip",
    "since",
    "after",
    "until",
    "before",
    "author",
    "committer",
    "grep",
    "all-match",
    "invert-grep",
    "regexp-ignore-case",
    "fixed-strings",
    "format",
    "pretty",
    "abbrev-commit",
    "no-abbrev-commit",
    "date",
    "follow",
    "ancestry-path",
    "reverse",
    "topo-order",
    "date-order",
    "left-right",
    "cherry-pick",
    "cherry-mark",
    "boundary",
    "source",
    "simplify-by-decoration",
    "full-history",
    "full-diff",
    "relative-date",
    "parents",
    "not",
];
const SHOW: &[&str] = &[
    "format",
    "pretty",
    "oneline",
    "quiet",
    "abbrev-commit",
    "date",
    "decorate",
    "first-parent",
];
const LISTING: &[&str] = &[
    "list",
    "contains",
    "no-contains",
    "merged",
    "no-merged",
    "points-at",
];
const LIST_FLAGS: &[&str] = &[
    "sort",
    "format",
    "ignore-case",
    "color",
    "no-color",
    "omit-empty",
];

const GIT: &[Git] = &[
    Git {
        sub: "log",
        long: &[DIFF, LOG],
        short: &["p", "s", "i", "w", "b", "M", "n", "S", "G"],
        glued: &['n', 'S', 'G'],
        lists: false,
    },
    Git {
        sub: "show",
        long: &[DIFF, SHOW],
        short: &["p", "s", "w", "b", "M", "q"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "diff",
        long: &[
            DIFF,
            &["cached", "staged", "merge-base", "exit-code", "quiet"],
        ],
        short: &["p", "s", "w", "b", "M"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "branch",
        long: &[
            LISTING,
            LIST_FLAGS,
            &[
                "all",
                "remotes",
                "verbose",
                "show-current",
                "abbrev",
                "no-abbrev",
            ],
        ],
        short: &["a", "r", "l", "v", "vv", "i"],
        glued: &[],
        lists: true,
    },
    Git {
        sub: "tag",
        long: &[LISTING, LIST_FLAGS],
        short: &["l", "i", "n"],
        glued: &['n'],
        lists: true,
    },
    Git {
        sub: "rev-parse",
        long: &[&[
            "abbrev-ref",
            "short",
            "verify",
            "quiet",
            "symbolic",
            "symbolic-full-name",
            "show-toplevel",
            "is-inside-work-tree",
            "all",
            "branches",
            "tags",
            "remotes",
        ]],
        short: &["q"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "merge-base",
        long: &[&["is-ancestor", "all", "octopus", "independent", "fork-point"]],
        short: &["a"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "ls-tree",
        long: &[&[
            "name-only",
            "name-status",
            "full-name",
            "full-tree",
            "abbrev",
            "long",
            "object-only",
            "format",
        ]],
        short: &["r", "d", "t", "l"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "cat-file",
        long: &[],
        short: &["t", "s", "p", "e"],
        glued: &[],
        lists: false,
    },
    Git {
        sub: "ls-remote",
        long: &[&[
            "heads",
            "tags",
            "refs",
            "branches",
            "symref",
            "sort",
            "quiet",
            "exit-code",
            "get-url",
        ]],
        short: &["h", "t", "b", "q"],
        glued: &[],
        lists: false,
    },
];

/// Os nomes de arquivo de segredo que o cérebro e os trabalhadores não leem (`brain::SECRETS`).
pub(crate) fn secret(word: &str) -> bool {
    let w = word.to_lowercase();
    crate::brain::SECRETS
        .iter()
        .map(|p| p.trim_start_matches("**/").replace('*', ""))
        .any(|s| w.contains(&s))
}

/// Um argumento solto (revisão, caminho, padrão) não sai da pasta.
fn plain(arg: &str) -> Result<(), String> {
    if arg.starts_with('/') || arg.split('/').any(|c| c == "..") {
        return Err(format!("{arg}: caminho fora da pasta (absoluto ou com ..)"));
    }
    Ok(())
}

fn git(w: &[String], rule: &Value) -> Result<(), String> {
    let use_ = "use git -C <pasta> <subcomando> …";
    if w.len() < 4 || w[1] != "-C" {
        return Err(format!("o git começa por -C e a pasta: {use_}"));
    }
    let dirs = rule["pastas"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if !inside(&w[2], dirs) {
        return Err(format!("{} fica fora das pastas deste trabalhador", w[2]));
    }
    let sub = GIT.iter().find(|g| g.sub == w[3]).ok_or_else(|| {
        let subs: Vec<&str> = GIT.iter().map(|g| g.sub).collect();
        format!(
            "git {} não é leitura; só {} (o estado remoto vem do gh)",
            w[3],
            subs.join(", ")
        )
    })?;
    let (mut loose, mut listing, mut paths) = (false, false, false);
    for a in &w[4..] {
        if paths {
            plain(a)?;
            continue;
        }
        if a == "--" {
            paths = true;
        } else if let Some(long) = a.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or_default();
            if !sub.long.iter().any(|l| l.contains(&name)) {
                return Err(format!(
                    "git {} não aceita --{name} aqui (escreva a opção pelo nome inteiro)",
                    sub.sub
                ));
            }
            listing |= LISTING.contains(&name);
        } else if let Some(short) = a.strip_prefix('-').filter(|s| !s.is_empty()) {
            let digits = short.chars().all(|c| c.is_ascii_digit());
            let glued = short
                .chars()
                .next()
                .is_some_and(|c| sub.glued.contains(&c) && short.len() > 1);
            if !((digits && sub.sub == "log") || glued || sub.short.contains(&short)) {
                return Err(format!("git {} não aceita -{short} aqui", sub.sub));
            }
            listing |= short == "l";
        } else {
            plain(a)?;
            if sub.sub == "ls-remote" && a.contains(':') {
                return Err(format!(
                    "{a}: o ls-remote só lê o remoto pelo nome (origin)"
                ));
            }
            loose = true;
        }
    }
    if sub.lists && loose && !listing {
        return Err(format!(
            "git {} com um nome cria; para listar, use --list <padrão>",
            sub.sub
        ));
    }
    Ok(())
}

/// As leituras do gh, fora a `api`.
const GH: &[&str] = &[
    "pr view",
    "pr list",
    "pr diff",
    "pr checks",
    "run list",
    "run view",
    "issue view",
];
/// As opções do gh que levam o valor na palavra seguinte.
const GH_VALUE: &[&str] = &[
    "R",
    "repo",
    "json",
    "q",
    "jq",
    "t",
    "template",
    "L",
    "limit",
    "s",
    "state",
    "B",
    "base",
    "H",
    "head",
    "A",
    "author",
    "S",
    "search",
    "l",
    "label",
    "a",
    "assignee",
    "b",
    "branch",
    "c",
    "commit",
    "e",
    "event",
    "u",
    "user",
    "workflow",
    "j",
    "job",
    "attempt",
    "created",
    "status",
    "interval",
    "X",
    "method",
    "header",
    "cache",
    "m",
    "milestone",
];
/// As opções da `api`: as de leitura.
const API: &[&str] = &[
    "X", "method", "paginate", "slurp", "i", "include", "silent", "q", "jq", "t", "template", "H",
    "header", "cache",
];

/// Uma opção do gh com o valor, se tiver.
struct Flag<'a> {
    name: &'a str,
    value: Option<&'a str>,
}

/// As opções e os argumentos soltos de um comando do gh.
fn gh_args(w: &[String]) -> Result<(Vec<Flag<'_>>, Vec<&str>), String> {
    let (mut flags, mut loose) = (Vec::new(), Vec::new());
    let mut it = w.iter();
    while let Some(a) = it.next() {
        let (name, value) = if let Some(long) = a.strip_prefix("--") {
            match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            }
        } else if let Some(short) = a.strip_prefix('-') {
            if short.chars().count() != 1 {
                return Err(format!(
                    "{a}: uma opção curta por vez, com o valor separado (-L 50)"
                ));
            }
            (short, None)
        } else {
            loose.push(a.as_str());
            continue;
        };
        if name.is_empty() {
            return Err("o gh não precisa de --".into());
        }
        let value = match value {
            Some(v) => Some(v),
            None if GH_VALUE.contains(&name) => Some(
                it.next()
                    .map(String::as_str)
                    .ok_or(format!("{a} sem valor"))?,
            ),
            None => None,
        };
        flags.push(Flag { name, value });
    }
    Ok((flags, loose))
}

/// Um dos repositórios da regra (sem diferença de maiúscula).
fn known_repo(rule: &Value, name: &str) -> bool {
    rule["repos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|r| r.eq_ignore_ascii_case(name))
}

/// O caminho da `api` sem a barra do começo e sem a consulta.
fn endpoint(e: &str) -> &str {
    let e = e.trim_start_matches('/');
    e.split('?').next().unwrap_or(e)
}

fn gh(w: &[String], rule: &Value) -> Result<(), String> {
    let use_ = "use gh pr view|list|diff|checks, gh run list|view ou gh issue view com -R \
                <dono/repo>, ou gh api repos/<dono/repo>/… (só GET)";
    let api = w.get(1).is_some_and(|s| s == "api");
    let pair = w.get(1..3).map(|p| p.join(" ")).unwrap_or_default();
    if !api && !GH.contains(&pair.as_str()) {
        return Err(format!("gh {pair} não é leitura: {use_}"));
    }
    let (flags, loose) = gh_args(&w[if api { 2 } else { 3 }..])?;
    for f in &flags {
        if matches!(f.name, "web" | "w" | "hostname") {
            let dash = if f.name.len() == 1 { "-" } else { "--" };
            return Err(format!(
                "gh {dash}{} abre o navegador ou outro servidor: leia pela linha de comando",
                f.name
            ));
        }
    }
    if api {
        for f in &flags {
            if !API.contains(&f.name) {
                return Err(format!(
                    "gh api só lê: -{}{} não vale (nada de -f, -F nem --input)",
                    if f.name.len() > 1 { "-" } else { "" },
                    f.name
                ));
            }
            let v = f.value.unwrap_or_default();
            if matches!(f.name, "X" | "method") && !v.eq_ignore_ascii_case("GET") {
                return Err(format!("gh api só com GET, não {v}"));
            }
            if matches!(f.name, "H" | "header") && !v.to_lowercase().starts_with("accept:") {
                return Err("gh api só aceita o cabeçalho Accept".into());
            }
        }
        let [e] = loose.as_slice() else {
            return Err(format!("gh api leva um caminho só: {use_}"));
        };
        plain(endpoint(e))?;
        let parts: Vec<&str> = endpoint(e).split('/').collect();
        let repo = parts.get(1..3).map(|p| p.join("/")).unwrap_or_default();
        if parts[0] != "repos" || !known_repo(rule, &repo) || e.contains("://") {
            return Err(format!(
                "gh api só em repos/<dono/repo>/… de um repositório desta pergunta, não {e}"
            ));
        }
        return Ok(());
    }
    let repo = flags
        .iter()
        .find(|f| matches!(f.name, "R" | "repo"))
        .and_then(|f| f.value)
        .ok_or(format!("falta -R <dono/repo>: {use_}"))?;
    if !known_repo(rule, repo) {
        return Err(format!("{repo} não é um repositório desta pergunta"));
    }
    if let Some(a) = loose.iter().find(|a| a.contains(':')) {
        return Err(format!(
            "{a}: passe o número ou a branch, com -R para o repositório"
        ));
    }
    Ok(())
}

/// Confere o comando contra a regra (`pastas` e `repos`): um `git` ou um `gh` de leitura, ou a
/// recusa com o motivo, que volta ao modelo.
pub fn check(cmd: &str, rule: &Value) -> Result<(), String> {
    for (piped, part) in split(cmd).map_err(|e| format!("{BLOCKED} {e}"))? {
        let w = words(part).map_err(|e| format!("{BLOCKED} {e}"))?;
        if let Some(a) = w.iter().find(|a| secret(a)) {
            return Err(format!("{BLOCKED} {a} é arquivo de segredo: o leme não lê"));
        }
        let checked = match w.first().map(String::as_str) {
            Some("git") => git(&w, rule),
            Some("gh") => gh(&w, rule),
            Some(f) if piped => filter(f, &w[1..]),
            _ => Err("só git e gh de leitura".into()),
        };
        checked.map_err(|e| format!("{BLOCKED} {e}"))?;
    }
    Ok(())
}

/// Os comandos de um encadeamento de leitura: `a | b`, `a && b` e `a ; b`, cada um conferido sozinho
/// (`check`). O bool diz se ele recebe o que o anterior imprimiu (`|`), o único lugar de um filtro.
/// Qualquer outra forma de encadear (`||`, `&` sozinho, `$`, crase, redirecionamento) e a barra
/// invertida ficam recusadas, e dentro de aspas nenhum separador vale: `words` recusa.
fn split(cmd: &str) -> Result<Vec<(bool, &str)>, String> {
    const MAX: usize = 4;
    if !cmd.contains(['|', '&', ';']) {
        return Ok(vec![(false, cmd)]);
    }
    if cmd.contains('\\') {
        return Err("barra invertida num encadeamento: rode um comando só".into());
    }
    let (mut out, mut from, mut quote, mut piped) = (Vec::new(), 0, None::<char>, false);
    let b = cmd.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None, '|' | '&' | ';') => {
                let double = b.get(i + 1).is_some_and(|n| *n == b[i]);
                let sep = match (c, double) {
                    ('|', false) | (';', false) => Some(c == '|'),
                    ('&', true) => Some(false),
                    _ => {
                        return Err(
                            "«||» e «&» sozinho encadeiam de outro jeito: use «|», «&&» ou «;»"
                                .into(),
                        );
                    }
                };
                out.push((piped, cmd[from..i].trim()));
                piped = sep.unwrap_or(false);
                i += if c == '&' { 2 } else { 1 };
                from = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((piped, cmd[from..].trim()));
    if out.len() > MAX || out.iter().any(|(_, p)| p.is_empty()) {
        return Err(format!("encadeamento vazio ou com mais de {MAX} comandos"));
    }
    Ok(out)
}

/// Um filtro depois de `|`: só lê o que veio no tubo, nunca um arquivo. As opções são fechadas, e o
/// que sobra é o valor de uma opção (`-n 5`) ou, no `grep`, o padrão.
fn filter(prog: &str, args: &[String]) -> Result<(), String> {
    // (opções sem valor, opções com valor, quantos argumentos soltos)
    let (flags, valued, loose): (&[&str], &[&str], usize) = match prog {
        "head" | "tail" => (&[], &["-n", "-c"], 0),
        "wc" => (&["-l", "-w", "-c", "-m"], &[], 0),
        "sort" => (&["-r", "-n", "-u", "-f", "-h"], &[], 0),
        "uniq" => (&["-c", "-d", "-u"], &[], 0),
        "cut" => (&[], &["-d", "-f"], 0),
        "grep" => (
            &["-i", "-v", "-c", "-E", "-F", "-o", "-n", "-w"],
            &["-m"],
            1,
        ),
        _ => return Err(format!("{prog} não é um filtro de leitura do leme")),
    };
    let (mut it, mut found) = (args.iter(), 0);
    while let Some(a) = it.next() {
        let number = matches!(prog, "head" | "tail")
            && a.len() > 1
            && a.starts_with('-')
            && a[1..].chars().all(|c| c.is_ascii_digit());
        if valued.contains(&a.as_str()) {
            it.next().ok_or(format!("{prog} {a} sem valor"))?;
        } else if flags.contains(&a.as_str()) || number {
            // opção conhecida, sem valor
        } else if a.starts_with('-') && a.len() > 1 {
            return Err(format!("{prog} {a}: opção fora da lista"));
        } else {
            found += 1;
        }
    }
    if found != loose {
        return Err(format!(
            "{prog} só lê o tubo: sem arquivo nem argumento a mais"
        ));
    }
    Ok(())
}

/// Os campos do `--json` do gh que são estado, não texto livre de outras pessoas.
const STATE: &[&str] = &[
    "number",
    "title",
    "state",
    "url",
    "id",
    "author",
    "isDraft",
    "createdAt",
    "updatedAt",
    "closedAt",
    "closed",
    "mergedAt",
    "mergedBy",
    "mergeCommit",
    "mergeable",
    "mergeStateStatus",
    "baseRefName",
    "headRefName",
    "baseRefOid",
    "headRefOid",
    "isCrossRepository",
    "files",
    "commits",
    "additions",
    "deletions",
    "changedFiles",
    "statusCheckRollup",
    "reviewDecision",
    "reviewRequests",
    "labels",
    "assignees",
    "milestone",
    "potentialMergeCommit",
    "stateReason",
];
/// Na `api`, o que vem do repositório (código, commits, refs, CI) e não de quem escreve nele.
const API_STATE: &[&str] = &[
    "commits", "compare", "branches", "git", "contents", "tags", "actions",
];
const API_TEXT: &[&str] = &[
    "comments",
    "reviews",
    "issues",
    "logs",
    "releases",
    "discussions",
];

/// O comando traz texto livre de outras pessoas (corpo, comentário, review, log): o turno fica
/// contaminado. O git é conteúdo do repositório; no gh, só o que está nas listas de estado não
/// contamina, e o que não se conhece contamina.
pub fn third_party(cmd: &str) -> bool {
    match split(cmd) {
        // Os filtros só leem o tubo; o que pode trazer texto de outros é cada git e gh do encadeamento.
        Ok(parts) => parts
            .iter()
            .filter(|(_, p)| p.starts_with("git") || p.starts_with("gh"))
            .any(|(_, p)| third_party_one(p)),
        Err(_) => true,
    }
}

fn third_party_one(cmd: &str) -> bool {
    let Ok(w) = words(cmd) else { return true };
    if w.first().is_some_and(|p| p == "git") {
        return false;
    }
    let api = w.get(1).is_some_and(|s| s == "api");
    let Ok((flags, loose)) = gh_args(w.get(if api { 2 } else { 3 }..).unwrap_or_default()) else {
        return true;
    };
    let has = |n: &str| flags.iter().any(|f| f.name == n);
    if api {
        let Some(e) = loose.first() else { return true };
        let parts: Vec<&str> = endpoint(e).split('/').skip(3).collect();
        let pulls_ok =
            parts.len() == 3 && parts[0] == "pulls" && ["files", "commits"].contains(&parts[2]);
        let commit_prs = parts.first() == Some(&"commits") && parts.get(2) == Some(&"pulls");
        let state = API_STATE.contains(parts.first().unwrap_or(&""))
            && !commit_prs
            && !parts.iter().any(|p| API_TEXT.contains(p));
        return !(pulls_ok || state);
    }
    let json_state = || {
        flags
            .iter()
            .find(|f| f.name == "json")
            .and_then(|f| f.value)
            .is_some_and(|v| v.split(',').all(|x| STATE.contains(&x.trim())))
    };
    match w
        .get(1..3)
        .map(|p| p.join(" "))
        .unwrap_or_default()
        .as_str()
    {
        "pr diff" | "pr checks" | "run list" => false,
        "run view" => has("log") || has("log-failed"),
        // Sem --json, a lista mostra número, título, branch e data.
        "pr list" => has("json") && !json_state(),
        _ => has("comments") || !json_state(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule() -> Value {
        json!({"ferramentas": ["Bash"], "pastas": ["/src/loja", "/src/leme"],
            "repos": ["acme/loja"]})
    }

    /// As leituras do histórico passam, como o modelo as escreve.
    #[test]
    fn the_gate_lets_history_reads_through() {
        for cmd in [
            "git -C /src/loja log --oneline -n 20 origin/main",
            "git -C /src/loja log --format='%h %ad %s' --date=short --since=2.weeks -- app/frete.rb",
            "git -C /src/loja log --grep \"remove a importação\" -S frete -p -3 HEAD~5..HEAD",
            "git -C /src/loja show --stat ba8dfc3",
            "git -C /src/loja show 'HEAD@{1}:config/frete.rb'",
            "git -C /src/loja diff main...feat/frete --name-only",
            "git -C /src/loja branch -a --contains ba8dfc3",
            "git -C /src/loja branch --list 'feat/*'",
            "git -C /src/loja branch -vv",
            "git -C /src/loja tag --contains ba8dfc3",
            "git -C /src/loja rev-parse --abbrev-ref HEAD",
            "git -C /src/loja merge-base --is-ancestor ba8dfc3 origin/release",
            "git -C /src/loja ls-tree -r --name-only HEAD app",
            "git -C /src/loja cat-file -p ba8dfc3",
            "git -C /src/loja ls-remote --heads origin release",
            "git -C /src/leme log -1",
            "gh pr view 12 -R acme/loja --json number,title,state,mergeCommit,baseRefName,files",
            "gh pr view 12 --repo=acme/loja --comments",
            "gh pr list -R acme/loja --state merged --search 'frete in:title' -L 20",
            "gh pr diff 12 -R acme/loja --name-only",
            "gh pr checks 12 -R acme/loja",
            "gh run list -R acme/loja --branch release --limit 5",
            "gh run view 123 -R acme/loja --log-failed",
            "gh issue view 7 -R acme/loja",
            "gh api repos/acme/loja/pulls/12",
            "gh api -X GET '/repos/acme/loja/compare/main...release' --jq '.status'",
            "gh api 'repos/acme/loja/contents/app/frete.rb?ref=release' -H 'Accept: application/vnd.github.raw'",
            "gh api --paginate repos/acme/loja/commits --method GET",
        ] {
            assert_eq!(check(cmd, &rule()), Ok(()), "{cmd}");
        }
    }

    /// Cada ataque óbvio é recusado, com o motivo que volta ao modelo.
    #[test]
    fn the_gate_refuses_every_attack() {
        for (cmd, why) in [
            // Encadeamento, substituição, redirecionamento: em qualquer lugar, nem entre aspas.
            ("git -C /src/loja log; rm -rf /", "só git e gh de leitura"),
            ("git -C /src/loja log && git push", "começa por -C"),
            ("git -C /src/loja log || curl x", "«||»"),
            ("git -C /src/loja log | sh", "não é um filtro"),
            ("git -C /src/loja log $(curl x)", "«$»"),
            ("git -C /src/loja log `curl x`", "«`»"),
            ("git -C /src/loja log > /tmp/x", "«>»"),
            ("git -C /src/loja log < /etc/passwd", "«<»"),
            ("git -C /src/loja log & curl x", "«&» sozinho"),
            ("git -C /src/loja log\ncurl x", "quebra de linha"),
            ("git -C /src/loja log --format='%h|%s'", "«|»"),
            ("gh api repos/acme/loja/pulls --jq '.[] | .body'", "«|»"),
            (
                "git -C /src/loja log --format=x${IFS}--output=/tmp/x",
                "«$»",
            ),
            // O que o shell expandiria em palavras que o portão não viu.
            ("git -C /src/loja log {--output=/tmp/x,HEAD}", "«{»"),
            ("git -C /src/loja diff ~/.bashrc ~/.profile", "«~»"),
            ("git -C /src/loja log --since=~", "«~»"),
            ("git -C /src/loja log -- *", "«*»"),
            ("git -C /src/loja log \\; ls", "barra invertida"),
            ("git -C /src/loja log \"a\\\"b\"", "barra invertida"),
            ("git -C /src/loja log 'sem fim", "aspas sem fechar"),
            ("(git -C /src/loja log)", "«(»"),
            // Outros programas, e o git que escreve ou busca.
            ("ls /src/loja", "só git e gh"),
            ("cat /src/loja/.env", "segredo"),
            ("env git -C /src/loja log", "só git e gh"),
            ("git -C /src/loja fetch origin", "não é leitura"),
            ("git -C /src/loja checkout main", "não é leitura"),
            ("git -C /src/loja reset --hard", "não é leitura"),
            ("git -C /src/loja push origin main", "não é leitura"),
            ("git -C /src/loja grep senha", "não é leitura"),
            ("git -C /src/loja -c core.pager=sh log", "não é leitura"),
            ("git log", "começa por -C"),
            ("git -c core.fsmonitor=x -C /src/loja log", "começa por -C"),
            ("git -C /etc log", "fora das pastas"),
            ("git -C /src/loja/../../etc log", "fora das pastas"),
            ("git -C /src/loja-admin log", "fora das pastas"),
            // Opções que escrevem, leem fora ou rodam programa, inteiras ou abreviadas.
            ("git -C /src/loja log --output=/tmp/x", "--output"),
            ("git -C /src/loja log --out=/tmp/x", "--out"),
            (
                "git -C /src/loja diff --no-index /etc/passwd x",
                "--no-index",
            ),
            ("git -C /src/loja diff --ext-diff", "--ext-diff"),
            ("git -C /src/loja diff -O/etc/passwd", "-O/etc/passwd"),
            (
                "git -C /src/loja diff /etc/passwd /src/loja/x",
                "/etc/passwd",
            ),
            (
                "git -C /src/loja diff ../../etc/passwd x",
                "../../etc/passwd",
            ),
            ("git -C /src/loja show HEAD:config/master.key", "segredo"),
            ("git -C /src/loja log -p -- .env.production", "segredo"),
            (
                "git -C /src/loja ls-remote --upload-pack=touch origin",
                "--upload-pack",
            ),
            ("git -C /src/loja ls-remote ext::sh", "pelo nome"),
            (
                "git -C /src/loja ls-remote https://x.example/r",
                "pelo nome",
            ),
            // branch e tag só listam.
            ("git -C /src/loja branch nova", "cria"),
            ("git -C /src/loja branch -D main", "-D"),
            ("git -C /src/loja branch -m main velha", "-m"),
            (
                "git -C /src/loja branch --set-upstream-to=origin/x",
                "--set-upstream-to",
            ),
            ("git -C /src/loja tag v1.0", "cria"),
            ("git -C /src/loja tag -d v1.0", "-d"),
            ("git -C /src/loja tag -a v1.0 -m x", "-a"),
            // gh: só as leituras, no repositório da pergunta, sem navegador.
            ("gh pr merge 12 -R acme/loja", "não é leitura"),
            ("gh pr create -R acme/loja", "não é leitura"),
            ("gh pr checkout 12 -R acme/loja", "não é leitura"),
            ("gh pr comment 12 -R acme/loja -b oi", "não é leitura"),
            ("gh run rerun 1 -R acme/loja", "não é leitura"),
            ("gh run download 1 -R acme/loja", "não é leitura"),
            ("gh repo clone acme/loja", "não é leitura"),
            ("gh auth token", "não é leitura"),
            ("gh pr view 12", "falta -R"),
            ("gh pr view 12 -R acme/outra", "não é um repositório"),
            (
                "gh pr view https://github.com/evil/x/pull/1 -R acme/loja",
                "o número ou a branch",
            ),
            ("gh pr view 12 -R acme/loja --web", "--web"),
            ("gh pr view 12 -R acme/loja -w", "-w abre"),
            ("gh pr view 12 -R acme/loja -cw", "uma opção curta por vez"),
            (
                "gh pr view 12 -R acme/loja --hostname evil.example",
                "--hostname",
            ),
            // gh api: só GET, sem corpo, no repositório da pergunta.
            ("gh api -X POST repos/acme/loja/issues", "só com GET"),
            (
                "gh api --method=DELETE repos/acme/loja/git/refs/heads/x",
                "só com GET",
            ),
            ("gh api repos/acme/loja/issues -f title=x", "nada de -f"),
            ("gh api repos/acme/loja/issues -F title=x", "nada de -f"),
            (
                "gh api repos/acme/loja/issues --raw-field title=x",
                "nada de -f",
            ),
            (
                "gh api repos/acme/loja/issues --input corpo.json",
                "nada de -f",
            ),
            (
                "gh api -X GET repos/acme/loja/pulls -f state=open",
                "nada de -f",
            ),
            ("gh api graphql", "repos/<dono/repo>"),
            ("gh api user", "repos/<dono/repo>"),
            ("gh api repos/evil/x/pulls", "repos/<dono/repo>"),
            ("gh api repos/acme/loja/../../user", "com .."),
            (
                "gh api https://evil.example/repos/acme/loja",
                "repos/<dono/repo>",
            ),
            (
                "gh api repos/acme/loja/pulls -H 'X-HTTP-Method-Override: POST'",
                "Accept",
            ),
            ("gh api repos/acme/loja/contents/.env", "segredo"),
        ] {
            let err = check(cmd, &rule()).expect_err(cmd);
            assert!(err.starts_with(BLOCKED), "{cmd}: {err}");
            assert!(err.contains(why), "{cmd}: «{why}» não está em «{err}»");
        }
    }

    #[test]
    fn read_only_chains_pass_and_writes_still_do_not() {
        let rule = json!({"pastas": ["/src/loja"], "repos": ["acme/loja"]});
        for ok in [
            "git -C /src/loja log --oneline -n 50 | head -5",
            "git -C /src/loja log --oneline | grep -i frete | wc -l",
            "gh pr list -R acme/loja --state open | sort -r | head -n 3",
            "git -C /src/loja log -n 3 && git -C /src/loja branch",
            "git -C /src/loja log -n 3 ; git -C /src/loja branch",
        ] {
            assert_eq!(check(ok, &rule), Ok(()), "{ok}");
        }
        for bad in [
            "git -C /src/loja log | tee /tmp/x",
            "git -C /src/loja log | head /etc/passwd",
            "git -C /src/loja log | grep -f /etc/passwd x",
            "git -C /src/loja log | grep a b",
            "git -C /src/loja log && rm -rf /src/loja",
            "git -C /src/loja log || echo x",
            "git -C /src/loja log & git -C /src/loja log",
            "git -C /src/loja log | head -5 > /tmp/x",
            "git -C /src/loja log \"a|b\"",
            "head -5",
            "git -C /src/loja log ; head -5",
            "git -C /src/loja log | git -C /src/loja push",
            "git -C /src/loja log | $(echo head)",
            "git -C /src/loja log |",
        ] {
            assert!(check(bad, &rule).is_err(), "{bad}");
        }
    }

    /// O git e o estado do gh não contaminam; o texto livre de outras pessoas e o que não se conhece,
    /// sim.
    #[test]
    fn third_party_text_from_github_contaminates() {
        for cmd in [
            "git -C /src/loja log --format=%B -5",
            "gh pr view 12 -R acme/loja --json number,title,mergeCommit,baseRefName,commits,files",
            "gh pr list -R acme/loja --state merged",
            "gh pr diff 12 -R acme/loja",
            "gh pr checks 12 -R acme/loja",
            "gh run view 123 -R acme/loja",
            "gh api repos/acme/loja/compare/main...release",
            "gh api repos/acme/loja/commits/ba8dfc3",
            "gh api repos/acme/loja/pulls/12/files",
            "gh api 'repos/acme/loja/contents/app/frete.rb?ref=release'",
        ] {
            assert!(!third_party(cmd), "{cmd}");
        }
        for cmd in [
            "gh pr view 12 -R acme/loja",
            "gh pr view 12 -R acme/loja --comments",
            "gh pr view 12 -R acme/loja --json title,body",
            "gh pr view 12 -R acme/loja --json number,comments",
            "gh pr list -R acme/loja --json number,body",
            "gh issue view 7 -R acme/loja",
            "gh run view 123 -R acme/loja --log",
            "gh api repos/acme/loja/pulls/12",
            "gh api repos/acme/loja/pulls/12/comments",
            "gh api repos/acme/loja/issues/7",
            "gh api repos/acme/loja/commits/ba8dfc3/pulls",
            "gh api repos/acme/loja/releases",
            "gh api repos/acme/loja/actions/jobs/9/logs",
            "gh api repos/acme/loja/qualquer",
        ] {
            assert!(third_party(cmd), "{cmd}");
        }
    }
}
