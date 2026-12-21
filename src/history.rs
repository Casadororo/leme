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
];

/// Em lugar nenhum do comando, nem entre aspas.
const CHAINS: &[char] = &[';', '&', '|', '$', '`', '>', '<', '\n', '\r'];
/// Fora de aspas, além de letras e números.
const PLAIN: &str = "-_./:=@^~,%+";

/// As palavras do comando como o shell as entregaria ao programa, ou o motivo da recusa.
pub fn words(cmd: &str) -> Result<Vec<String>, String> {
    words_in(cmd, false)
}

/// `relaxed`: um pedaço já separado por `segments`. `; | & < > $` entre aspas simples são texto (o
/// padrão de um `grep 'a|b'`); entre aspas duplas, `$` e a crase expandem e continuam recusados.
fn words_in(cmd: &str, relaxed: bool) -> Result<Vec<String>, String> {
    if let Some(c) = cmd
        .chars()
        .find(|c| CHAINS.contains(c) && (!relaxed || matches!(c, '\n' | '\r')))
    {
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
    let mut chars = cmd.chars().peekable();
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
                        Some('\\' | '!' | '$' | '`') if c == '"' => {
                            return Err("barra invertida, «!», «$» ou crase entre aspas duplas: \
                                        use aspas simples"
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
    let w = word.replace('\\', "/").to_lowercase();
    crate::brain::SECRETS
        .iter()
        .map(|p| p.trim_start_matches("**/").replace('*', ""))
        .any(|s| w.contains(&s))
}

/// Um argumento solto (revisão, caminho, padrão) não sai da pasta: bloqueia caminhos absolutos
/// Unix (`/…`) e Windows (`C:\…`, `C:/…`, `\…`, `\\…`) e `..` com qualquer separador.
fn plain(arg: &str) -> Result<(), String> {
    let b = arg.as_bytes();
    let win_drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if arg.starts_with(['/', '\\']) || win_drive || arg.split(['/', '\\']).any(|c| c == "..") {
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
    let w = words(cmd).map_err(|e| format!("{BLOCKED} {e}"))?;
    if let Some(a) = w.iter().find(|a| secret(a)) {
        return Err(format!("{BLOCKED} {a} é arquivo de segredo: o leme não lê"));
    }
    let checked = match w.first().map(String::as_str) {
        Some("git") => git(&w, rule),
        Some("gh") => gh(&w, rule),
        _ => Err("só git e gh de leitura".into()),
    };
    checked.map_err(|e| format!("{BLOCKED} {e}"))
}

/// Divide o comando nos `;`, `|`, `&&` e `||` que ficam fora de aspas. Recusa o resto que o shell
/// interpretaria: um `&` sozinho (segundo plano), `<`, `>` (redirecionamento), `$` e crase fora de
/// aspas simples, e a quebra de linha em qualquer lugar. Cada pedaço é conferido sozinho.
pub fn segments(cmd: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut quote, mut chars) = (None::<char>, cmd.chars().peekable());
    while let Some(c) = chars.next() {
        match (quote, c) {
            (_, '\n' | '\r') => return Err("quebra de linha encadeia: rode numa linha só".into()),
            (Some(q), c) if c == q => {
                quote = None;
                cur.push(c);
            }
            (Some('"'), '$' | '`') => {
                return Err("«$» ou crase entre aspas duplas expande: use aspas simples".into());
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, '$' | '`') => return Err(format!("«{c}» substitui ou expande: não use")),
            (None, '<' | '>') => return Err(format!("«{c}» redireciona: o leme só lê")),
            (None, ';') => out.push(std::mem::take(&mut cur)),
            (None, '|') => {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            (None, '&') => {
                if chars.next_if_eq(&'&').is_none() {
                    return Err("«&» sozinho roda em segundo plano: não use".into());
                }
                out.push(std::mem::take(&mut cur));
            }
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err("aspas sem fechar".into());
    }
    out.push(cur);
    let out: Vec<String> = out
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err("comando vazio".into());
    }
    Ok(out)
}

/// Os utilitários de leitura que o cérebro da sessão única encadeia com `|`, `&&` e `;`
/// (`brain::gate_rule`): nenhum escreve arquivo, roda outro programa nem lê o ambiente. O que escreve
/// ou executa (`sed -i`, `awk`, `find -exec`, `sort -o`, `tee`, `xargs`, `env`, `sh`) fica de fora ou
/// vai com as opções recusadas abaixo.
pub const READERS: &[&str] = &[
    "ls", "cat", "head", "tail", "wc", "cut", "tr", "sort", "uniq", "grep", "find", "basename",
    "dirname", "echo", "stat", "du", "diff", "date", "nl", "tac", "rev", "pwd", "true", "false",
];

/// Opções recusadas de cada leitor: a que escreve, executa ou segue um arquivo (`tail -f` trava).
fn reader_flags(name: &str) -> &'static [&'static str] {
    match name {
        "tail" => &["-f", "-F", "--follow", "--pid"],
        "sort" => &[
            "-o",
            "--output",
            "-T",
            "--temporary-directory",
            "--compress-program",
        ],
        "find" => &[
            "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf",
            "-fls",
        ],
        "date" => &["-s", "--set", "-f", "--file"],
        // `-r`: a busca numa pasta inteira é do Grep, que pula os arquivos de segredo.
        "grep" => &[
            "-r",
            "-R",
            "--recursive",
            "--dereference-recursive",
            "--directories",
        ],
        _ => &[],
    }
}

fn reader(w: &[String], rule: &Value) -> Result<(), String> {
    let name = w[0].as_str();
    if !READERS.contains(&name) {
        return Err(format!(
            "{name} não é leitura permitida: git e gh de leitura, ou {}. Para ler um arquivo grande \
             (um resultado salvo), use a ferramenta Read com offset e limit, ou grep -n",
            READERS.join(", ")
        ));
    }
    let bad = reader_flags(name);
    for a in &w[1..] {
        let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        let cluster = name == "grep"
            && a.starts_with('-')
            && !a.starts_with("--")
            && a[1..].chars().any(|c| c == 'r' || c == 'R');
        if bad.contains(&flag) || cluster {
            return Err(format!(
                "{name} {a}: opção que escreve, executa ou varre pasta"
            ));
        }
        if a.split('/').any(|c| c == "..") {
            return Err(format!("{a}: caminho com .. fica fora das pastas"));
        }
        if a.starts_with('/') && !readable(a, rule) {
            return Err(format!("{a}: fora das pastas que o leme lê"));
        }
    }
    // `uniq entrada saída` escreve na saída.
    if name == "uniq" && w[1..].iter().filter(|a| !a.starts_with('-')).count() > 1 {
        return Err("uniq com dois arquivos escreve no segundo".into());
    }
    Ok(())
}

/// Um caminho absoluto que o cérebro pode ler: dentro de uma pasta da regra (`pastas`, as dos
/// repositórios e a raiz das sessões) e fora das `negar` (a pasta real das sessões, quando a raiz foi
/// trocada por `LEME_SESSOES`).
pub fn readable(path: &str, rule: &Value) -> bool {
    let dirs = rule["pastas"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let denied = rule["negar"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let p = std::path::Path::new(path);
    // As próprias conversas do cérebro (os resultados grandes de ferramenta que o CLI salva) ficam na
    // pasta real das sessões, mesmo quando a raiz foi trocada.
    if let Some(own) = rule["propria"].as_str()
        && inside(path, &[Value::from(own)])
    {
        return true;
    }
    inside(path, dirs)
        && !denied
            .iter()
            .filter_map(Value::as_str)
            .any(|d| p.starts_with(d))
}

/// Confere o comando que o cérebro da sessão única roda: um ou vários `git` e `gh` de leitura e
/// leitores de `READERS`, encadeados com `|`, `&&`, `||` e `;`, sem redirecionamento nem substituição,
/// cada pedaço pelas mesmas regras de um comando só.
pub fn check_read(cmd: &str, rule: &Value) -> Result<(), String> {
    let segs = segments(cmd).map_err(|e| format!("{BLOCKED} {e}"))?;
    for seg in &segs {
        let w = words_in(seg, true).map_err(|e| format!("{BLOCKED} {e}"))?;
        if w.is_empty() {
            continue;
        }
        if let Some(a) = w.iter().find(|a| secret(a)) {
            return Err(format!("{BLOCKED} {a} é arquivo de segredo: o leme não lê"));
        }
        let checked = match w[0].as_str() {
            "git" => git(&w, rule),
            "gh" => gh(&w, rule),
            _ => reader(&w, rule),
        };
        checked.map_err(|e| format!("{BLOCKED} {e}"))?;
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
    // Encadeado (a sessão única): contamina se algum pedaço contamina; só `git`, `gh` e os leitores
    // de arquivo passam o portão, e arquivo não é texto de terceiros.
    if words(cmd).is_err()
        && let Ok(segs) = segments(cmd)
    {
        return segs.iter().any(|s| {
            words_in(s, true)
                .is_ok_and(|w| w.first().is_some_and(|f| f == "gh") && third_party_gh(&w))
        });
    }
    let Ok(w) = words(cmd) else { return true };
    // O git e os leitores de arquivo são conteúdo do repositório; só o gh traz texto de outras pessoas.
    if !w.first().is_some_and(|p| p == "gh") {
        return false;
    }
    third_party_gh(&w)
}

fn third_party_gh(w: &[String]) -> bool {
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
            ("git -C /src/loja log; rm -rf /", "«;»"),
            ("git -C /src/loja log && git push", "«&»"),
            ("git -C /src/loja log || curl x", "«|»"),
            ("git -C /src/loja log | sh", "«|»"),
            ("git -C /src/loja log $(curl x)", "«$»"),
            ("git -C /src/loja log `curl x`", "«`»"),
            ("git -C /src/loja log > /tmp/x", "«>»"),
            ("git -C /src/loja log < /etc/passwd", "«<»"),
            ("git -C /src/loja log & curl x", "«&»"),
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
            ("git -C /src/loja log \\; ls", "«;»"),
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

    /// O git e o estado do gh não contaminam; o texto livre de outras pessoas e o que não se conhece,
    /// sim.
    /// O Git Bash apaga a `\` solta: o git receberia outro caminho. Só entre aspas simples, em
    /// qualquer sistema.
    #[test]
    fn a_loose_backslash_is_refused_everywhere() {
        let rule = json!({"ferramentas": ["Bash"], "pastas": ["/src/loja"], "repos": []});
        let err = check(r"git -C C:\src\loja log", &rule).expect_err("sem aspas");
        assert!(err.contains("«\\»"), "{err}");
    }

    /// Os caminhos de drive só valem no Windows (no Unix a `\` não separa).
    #[cfg(windows)]
    #[test]
    fn windows_paths_are_allowed_only_for_permitted_git_dirs() {
        let win_rule = json!({
            "ferramentas": ["Bash"],
            "pastas": [r"C:\src\loja", r"C:\src\leme"],
            "repos": ["acme/loja"]
        });
        for ok in [
            r"git -C 'C:\src\loja' log --oneline -5",
            r"git -C 'C:\src\loja' diff main...feat/frete --name-only",
            r"git -C 'c:\src\loja' log -1",
            r"git -C C:/src/loja log -1",
        ] {
            assert_eq!(check(ok, &win_rule), Ok(()), "{ok}");
        }
        for (bad, why) in [
            (r"git -C 'C:\outro' log", "fora das pastas"),
            (r"git -C 'C:\src\loja-admin' log", "fora das pastas"),
            (r"git -C 'C:\src\loja\..\..\Windows' log", "fora das pastas"),
            (r"git -C 'C:\src\loja' diff ..\segredo x", "«\\»"),
            (r"git -C 'C:\src\loja' diff '..\segredo' x", "fora da pasta"),
            (r"git -C 'C:\src\loja' diff 'C:\outro\x' y", "fora da pasta"),
            (r"git -C 'C:\src\loja' diff 'C:/outro/x' y", "fora da pasta"),
            (
                r"git -C 'C:\src\loja' diff '\\server\share\x' y",
                "fora da pasta",
            ),
            (
                r"git -C 'C:\src\loja' show 'HEAD:tmp\local_secret.txt'",
                "segredo",
            ),
            (r"git -C 'C:\src\loja' log -- '.kamal\secrets'", "segredo"),
            (r"git -C 'C:\src\loja' log; whoami", "«;»"),
            // O Git Bash apaga a `\` solta: o git receberia outro caminho. Só entre aspas simples.
            (r"git -C C:\src\loja log", "«\\»"),
            (r"git -C /src/loja log a\ b", "«\\»"),
        ] {
            let err = check(bad, &win_rule).expect_err(bad);
            assert!(err.starts_with(BLOCKED), "{bad}: {err}");
            assert!(err.contains(why), "{bad}: «{why}» não está em «{err}»");
        }
    }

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
