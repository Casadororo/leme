//! O histórico, só de leitura: os comandos de `git` e de `gh` que a pesquisa e o cérebro rodam pela
//! ferramenta de comandos do Claude Code. O portão (`leme portao`) confere cada um antes de rodar:
//!
//! - **Um comando só, sem nada que o shell expanda:** nenhum encadeamento, substituição ou
//!   redirecionamento (`;`, `&`, `|`, `$`, crase, `>`, `<`, quebra de linha), em lugar nenhum, nem
//!   entre aspas; fora de aspas, só letras, números e `-_./:=@^~,%+` (nada de glob, chave, til no
//!   começo, barra invertida). Assim as palavras que o portão confere são as que o programa recebe.
//! - **git:** `git -C <uma pasta da regra> <log|show|diff|branch|tag|rev-parse|merge-base|ls-tree|
//!   cat-file|ls-remote>`, cada um com uma lista fechada de opções pelo nome inteiro (o git aceita
//!   abreviação: `--out` seria `--output`, que escreve arquivo). O valor de uma opção que começa por
//!   `-` só colado nela, para o portão e o git lerem as mesmas opções. Nada de caminho absoluto, `..`,
//!   `~` nem arquivo de segredo nos argumentos; `branch` e `tag` só listam; `ls-remote` só com o nome
//!   do remoto. Nada de `fetch`, `checkout`, `reset` nem `push`: o estado remoto vem do `gh`.
//!   O repositório de outra pessoa, dentro de uma das pastas, passa ainda por `git::check`.
//! - **gh:** `pr view|list|diff|checks`, `run list|view` e `issue view` com `-R <um repositório da
//!   regra>`, sem `--web`; `api` só com GET, sem `-f`, `-F` nem `--input`, e só em
//!   `repos/<um repositório da regra>/…`.
//!
//! O que o `gh` traz escrito por outras pessoas (corpo e comentários de PR e de issue, reviews, log
//! de CI) é texto de terceiros: [`third_party`] diz quando, e o turno fica contaminado.

use crate::worker::{BLOCKED, inside};
use serde_json::Value;

/// Quem roda cada `git` e cada `gh` que o portão libera: `leme _ler <regra> …`, que confere de novo
/// e tira da saída o segredo versionado (`agy_read::reader_main`). O portão troca o comando por este.
pub fn reader(rule: &std::path::Path) -> std::io::Result<String> {
    let q = |p: &std::path::Path| {
        let p = p.to_string_lossy();
        // No Windows quem roda é o Git Bash: a `/` vale, e a regra de permissão não a escapa.
        let p = if cfg!(windows) {
            p.replace('\\', "/")
        } else {
            p.into_owned()
        };
        format!("'{}'", p.replace('\'', r"'\''"))
    };
    Ok(format!("{} _ler {}", q(&std::env::current_exe()?), q(rule)))
}

/// A regra de permissão (`--allowedTools`) da ferramenta de comandos: só o `leme _ler` desta regra
/// roda. Com o portão mudo, o comando cru do modelo não tem permissão, e o `_ler` confere sozinho.
pub fn allowed(rule: &std::path::Path) -> std::io::Result<String> {
    Ok(format!("Bash({} *)", reader(rule)?))
}

/// O comando que o portão liberou, com o `git` e o `gh` de cada pedaço rodados pelo `reader`.
pub fn through(cmd: &str, reader: &str) -> Result<String, String> {
    let (mut out, mut rest) = (String::new(), cmd);
    for (_, seg) in segments(cmd)? {
        let (before, after) = rest.split_once(seg.as_str()).ok_or("comando ilegível")?;
        out.push_str(before);
        if words_in(&seg, true)?
            .first()
            .is_some_and(|w| w == "git" || w == "gh")
        {
            out.push_str(reader);
            out.push(' ');
        }
        out.push_str(&seg);
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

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
pub(crate) fn words_in(cmd: &str, relaxed: bool) -> Result<Vec<String>, String> {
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
    "histogram",
    "minimal",
    "ignore-submodules",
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
        ]],
        short: &["h", "t", "b", "q"],
        glued: &[],
        lists: false,
    },
];

/// A palavra cita um arquivo de segredo (`brain::SECRETS`). Ela pode trazer mais do que o nome
/// (`HEAD:.env`, `contents/.env?ref=main`), então basta conter um deles. O modelo do arquivo de ambiente só
/// conta quando o nome acaba nele: em `.env.example/banco` e em `.env.example local` ele é só um pedaço.
pub(crate) fn secret(word: &str) -> bool {
    let w: String = word
        .replace('\\', "/")
        .to_lowercase()
        .split('?')
        .map(|part| {
            let other = |c: char| !(c.is_alphanumeric() || "._-".contains(c));
            let name = part.rsplit(other).next().unwrap_or_default();
            let before = &part[..part.len() - name.len()];
            match crate::brain::env_template(name) {
                true => format!("{before}{}", name.replace(".env", "")),
                false => part.into(),
            }
        })
        .collect::<Vec<_>>()
        .join("?");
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

/// As opções aceitas que tomam a palavra seguinte como valor, como o git as lê. O teste
/// `what_the_gate_accepts_only_reads` compara as duas leituras.
pub(crate) fn takes_value(sub: &str, opt: &str) -> bool {
    match sub {
        "log" | "show" | "diff" => matches!(
            opt,
            "-n" | "-S"
                | "-G"
                | "--max-count"
                | "--skip"
                | "--since"
                | "--after"
                | "--until"
                | "--before"
                | "--author"
                | "--committer"
                | "--grep"
                | "--date"
                | "--diff-filter"
        ),
        "branch" | "tag" | "ls-tree" | "ls-remote" => {
            matches!(opt, "--sort" | "--format") || defaults_to_head(opt)
        }
        _ => false,
    }
}

/// As que, no fim do comando, valem para o `HEAD`: `branch --merged`.
fn defaults_to_head(opt: &str) -> bool {
    opt.strip_prefix("--")
        .is_some_and(|o| o != "list" && LISTING.contains(&o))
}

/// Estes campos de um formato ou de uma ordem conferem a assinatura, e quem confere é outro programa
/// (o `gpg`).
fn checks_signature(opt: &str) -> bool {
    let given = |names: &[&str]| names.iter().any(|n| opt.starts_with(n));
    given(&["--format", "--sort"]) && opt.to_ascii_lowercase().contains("signature")
        || given(&["--format", "--pretty"])
            && ["%G", "%+G", "%-G", "% G"].iter().any(|f| opt.contains(f))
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
    // Fora de um repositório o `git diff a b` vira `--no-index`: compara dois arquivos quaisquer e
    // imprime um `.env` inteiro. E o config de um repositório que veio de fora executa programas.
    // Numa pasta que não existe, o `git -C` nem começa.
    let real = std::path::Path::new(&w[2]).is_dir();
    if real {
        crate::git::check(&w[2], dirs)?;
    }
    let sub = GIT.iter().find(|g| g.sub == w[3]).ok_or_else(|| {
        let subs: Vec<&str> = GIT.iter().map(|g| g.sub).collect();
        format!(
            "git {} não é leitura; só {} (o estado remoto vem do gh)",
            w[3],
            subs.join(", ")
        )
    })?;
    // O endereço de um remoto pode levar a credencial, e estas duas grafias o mostram: o campo
    // `remotename` de um formato, sozinho ou depois de outra opção, e o `@{push}`.
    let shown = |a: &&String| {
        let a = a.to_ascii_lowercase();
        sub.lists && a.contains("remotename") || a.contains("@{push")
    };
    if let Some(a) = w[4..].iter().find(shown) {
        return Err(format!(
            "{a} pode mostrar o endereço do remoto, com a credencial: use @{{upstream}}"
        ));
    }
    // O campo `raw` de um formato é o conteúdo do que a tag aponta, e nada diz de que arquivo ele é.
    let raw = |a: &&String| {
        let a = a.to_ascii_lowercase();
        sub.lists && (a.contains("%(raw") || a.contains("%(*raw"))
    };
    if let Some(a) = w[4..].iter().find(raw) {
        return Err(format!(
            "{a} mostra o conteúdo de um arquivo sem dizer qual: leia-o com git show <revisão>:<caminho>"
        ));
    }
    let (mut listing, mut paths, mut stays_out) = (false, false, false);
    let (mut graph, mut patch) = (false, false);
    let (mut searches, mut full_diff) = (false, false);
    let mut loose: Option<&str> = None;
    // A opção que ainda espera o valor dela.
    let mut open: Option<&str> = None;
    let joined = |opt: &str| {
        let sign = if opt.starts_with("--") { "=" } else { "" };
        format!(
            "{opt} toma a palavra seguinte como valor: escreva o valor junto, {opt}{sign}<valor>"
        )
    };
    let signature =
        |a: &str| format!("{a} roda outro programa para conferir a assinatura: tire esse campo");
    for a in &w[4..] {
        if let Some(opt) = open.take() {
            if a.starts_with('-') {
                return Err(joined(opt));
            }
            if checks_signature(&format!("{opt}={a}")) {
                return Err(signature(a));
            }
            plain(a)?;
            continue;
        }
        if !paths && a == "--" {
            paths = true;
            continue;
        }
        if let Some(long) = a.strip_prefix("--").filter(|_| !paths) {
            let name = long.split('=').next().unwrap_or_default();
            if !sub.long.iter().any(|l| l.contains(&name)) {
                return Err(format!(
                    "git {} não aceita --{name} aqui (escreva a opção pelo nome inteiro)",
                    sub.sub
                ));
            }
            // Só os valores que deixam o git fora do submódulo.
            if name == "ignore-submodules"
                && ![crate::git::STAY_OUT, "--ignore-submodules=all"].contains(&a.as_str())
            {
                return Err(format!("{a}: aqui, só {}", crate::git::STAY_OUT));
            }
            if checks_signature(a) {
                return Err(signature(a));
            }
            stays_out |= name == "ignore-submodules";
            full_diff |= name == "full-diff";
            graph |= name == "graph";
            patch |= matches!(name, "patch" | "unified");
            listing |= LISTING.contains(&name);
        } else if let Some(short) = a.strip_prefix('-').filter(|s| !paths && !s.is_empty()) {
            let digits = short.chars().all(|c| c.is_ascii_digit());
            let glued = short
                .chars()
                .next()
                .is_some_and(|c| sub.glued.contains(&c) && short.len() > 1);
            if !((digits && sub.sub == "log") || glued || sub.short.contains(&short)) {
                return Err(format!("git {} não aceita -{short} aqui", sub.sub));
            }
            listing |= short == "l";
            patch |= short == "p";
            searches |= short.starts_with(['S', 'G']);
        } else {
            plain(a)?;
            if sub.sub == "ls-remote" && a.contains(':') {
                return Err(format!(
                    "{a}: o ls-remote só lê o remoto pelo nome (origin)"
                ));
            }
            loose = loose.or(Some(a));
        }
        open = (!paths && takes_value(sub.sub, a)).then_some(a.as_str());
    }
    if let Some(opt) = open.filter(|o| !defaults_to_head(o)) {
        return Err(joined(opt));
    }
    // Os caminhos deixam de fora os arquivos de segredo, e o `--full-diff` procuraria além deles.
    if searches && full_diff {
        return Err("--full-diff com -S ou -G não vale: tire o --full-diff".into());
    }
    // O desenho vem antes de cada linha do diff, e o corte do arquivo de segredo não saberia o que é
    // cabeçalho e o que é conteúdo.
    if graph && patch {
        return Err("--graph com o diff não vale: peça o desenho e o diff em dois comandos".into());
    }
    if sub.lists && loose.is_some() && !listing {
        return Err(format!(
            "git {} com um nome cria; para listar, use --list <padrão>",
            sub.sub
        ));
    }
    if sub.sub == "ls-remote" {
        // Sem o nome, o git escreve o endereço inteiro.
        let name = loose.ok_or("diga o remoto pelo nome: git -C <pasta> ls-remote origin")?;
        if real {
            crate::git::check_remote(&w[2], name, dirs)?;
        }
    }
    if real && sub.sub == "diff" && !stays_out && crate::git::has_submodules(&w[2]) {
        return Err(format!(
            "este repositório tem submódulo, e o git diff rodaria o que o config dele manda: \
             acrescente {}",
            crate::git::STAY_OUT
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
/// As opções da `api`: as de leitura, sem as que mudam a forma da resposta (`-i`, `-t`), de onde o
/// leme tira o diff dos arquivos de segredo (`agy_read::api_shown`).
const API: &[&str] = &[
    "X", "method", "paginate", "slurp", "silent", "q", "jq", "H", "header", "cache",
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

/// Os `repo:`, `org:` e `user:` de uma busca alargam o alcance para além do `-R`: só os
/// repositórios da regra e os donos deles.
fn search_in_scope(rule: &Value, query: &str) -> bool {
    let q = query.to_ascii_lowercase();
    let owned = |owner: &str| {
        rule["repos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str()?.split_once('/'))
            .any(|(o, _)| o.eq_ignore_ascii_case(owner))
    };
    ["repo:", "org:", "user:"].iter().all(|name| {
        q.match_indices(name)
            .filter(|(i, _)| !q[..*i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
            .all(|(i, _)| {
                let value = q[i + name.len()..]
                    .trim_start_matches(['"', '\''])
                    .split(|c: char| c.is_whitespace() || "\"'()".contains(c))
                    .next()
                    .unwrap_or_default();
                match *name {
                    "repo:" => known_repo(rule, value),
                    _ => owned(value),
                }
            })
    })
}

/// O gh põe a busca entre parênteses antes do `repo:`: um parêntese sem par fecha o grupo e alcança
/// outros repositórios, e uma aspa aberta engole o `repo:`. A barra invertida mudaria o que é aspa.
fn closed(query: &str) -> bool {
    let (mut depth, mut quoted) = (0i32, false);
    for c in query.chars() {
        match c {
            '\\' => return false,
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0 && !quoted
}

/// A palavra é a opção, curta, longa ou longa com `=`.
pub(crate) fn flag(word: &str, short: &str, long: &str) -> bool {
    word == short
        || word
            .strip_prefix(long)
            .is_some_and(|r| r.is_empty() || r.starts_with('='))
}

/// A expressão usa `env` ou `$ENV` (e não um campo `.env`).
fn reads_env(expr: &str) -> bool {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = expr.as_bytes();
    ["env", "ENV"].iter().any(|word| {
        expr.match_indices(word).any(|(i, _)| {
            let before = i.checked_sub(1).map(|j| b[j]);
            !before.is_some_and(|c| ident(c) || c == b'.')
                && !b.get(i + 3).copied().is_some_and(ident)
        })
    })
}

/// Uma busca que exclui (`-label:x`) como valor de `--search` no `pr list`. Só com um qualificador
/// conhecido: se o gh a tomasse por opções curtas, daria erro ou um valor de outra opção, nunca o
/// navegador, outro repositório ou o `jq`.
fn excluding(pair: &str, before: &str, word: &str) -> bool {
    pair == "pr list"
        && matches!(before, "-S" | "--search")
        && word
            .strip_prefix('-')
            .and_then(|w| w.split_once(':'))
            .is_some_and(|(name, _)| QUALIFIERS.contains(&name))
}

const QUALIFIERS: &[&str] = &[
    "assignee",
    "author",
    "base",
    "commenter",
    "draft",
    "head",
    "in",
    "involves",
    "is",
    "label",
    "linked",
    "mentions",
    "milestone",
    "review",
    "review-requested",
    "reviewed-by",
    "state",
    "status",
    "type",
];

/// O caminho da `api` sem a barra do começo e sem a consulta.
fn endpoint(e: &str) -> &str {
    let e = e.trim_start_matches('/');
    e.split('?').next().unwrap_or(e)
}

/// O mesmo caminho como o servidor o lê: `%2E` é um ponto.
fn decoded(path: &str) -> String {
    let (b, mut out, mut i) = (path.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| path.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// O que a `api` entregaria sem dizer de que arquivo é: um conteúdo pelo id e o repositório inteiro
/// num pacote.
fn unnamed_content(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .skip(3)
        .collect();
    matches!(
        parts.as_slice(),
        ["git", "blobs", ..] | ["tarball" | "zipball", ..]
    )
}

fn gh(w: &[String], rule: &Value) -> Result<(), String> {
    let use_ = "use gh pr view|list|diff|checks, gh run list|view ou gh issue view com -R \
                <dono/repo>, ou gh api repos/<dono/repo>/… (só GET)";
    let api = w.get(1).is_some_and(|s| s == "api");
    let pair = w.get(1..3).map(|p| p.join(" ")).unwrap_or_default();
    if !api && !GH.contains(&pair.as_str()) {
        return Err(format!("gh {pair} não é leitura: {use_}"));
    }
    let args = &w[if api { 2 } else { 3 }..];
    // O que muda o alcance se confere nas palavras cruas: quais opções levam valor muda com o
    // subcomando, e o que se toma aqui por valor de uma o gh pode ler como outra opção. Na dúvida,
    // recusa.
    let mut before = "";
    for a in args {
        let short = a.len() > 2 && a.starts_with('-') && !a.starts_with("--");
        if short && !excluding(&pair, before, a) {
            return Err(format!(
                "{a}: uma opção curta por vez, com o valor separado (-L 50); busca que começa por - \
                 vai junto (--search=-label:x)"
            ));
        }
        let search = match a.strip_prefix("--search=") {
            Some(v) => Some(v),
            None if matches!(before, "-S" | "--search") => Some(a.as_str()),
            None => None,
        };
        if search.is_some_and(|q| !closed(q)) {
            return Err(format!(
                "{a}: parêntese sem par, aspa aberta ou \\ na busca leva o gh a outros repositórios"
            ));
        }
        if search.is_some_and(|q| !search_in_scope(rule, q)) {
            return Err(format!(
                "{a}: a busca cita repo:, org: ou user: fora dos repositórios desta pergunta"
            ));
        }
        let bad = [("-w", "--web"), ("--hostname", "--hostname")]
            .iter()
            .any(|(short, long)| flag(a, short, long));
        if bad {
            return Err(format!(
                "gh {a} abre o navegador ou outro servidor: leia pela linha de comando"
            ));
        }
        if flag(a, "--color", "--color") {
            return Err("gh --color não vale: a saída vem sem cor".into());
        }
        let lower = a.to_ascii_lowercase();
        if !api && (lower.starts_with("http:") || lower.starts_with("https:")) {
            return Err(format!(
                "{a}: passe o número ou a branch, com -R para o repositório"
            ));
        }
        before = a;
    }
    // O `jq` do gh lê o ambiente do processo (`env`, `$ENV`), onde podem estar tokens. A expressão é
    // a palavra depois de todo `-q` ou `--jq` cru (o gh sempre a toma, seja o que for), ou a que vem
    // colada no `--jq=`.
    let reads = args.iter().enumerate().any(|(i, a)| {
        let expr = match a.strip_prefix("--jq=") {
            Some(v) => Some(v),
            None if a == "-q" || a == "--jq" => args.get(i + 1).map(String::as_str),
            None => None,
        };
        expr.is_some_and(reads_env)
    });
    if reads {
        return Err("--jq com env lê o ambiente do leme: não vale".into());
    }
    let (flags, loose) = gh_args(args)?;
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
            // O gh leria a opção seguinte como o valor desta.
            if v.starts_with('-') {
                return Err(format!("gh api: {v} não é valor de opção"));
            }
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
        let path = decoded(endpoint(e));
        plain(&path)?;
        if secret(&path) || crate::agy_read::secret_file(&path) {
            return Err(format!("{e} é arquivo de segredo: o leme não lê"));
        }
        if unnamed_content(&path) {
            return Err(format!(
                "{e} não diz de que arquivo é: leia por contents/<caminho>?ref=<revisão>"
            ));
        }
        let parts: Vec<&str> = endpoint(e).split('/').collect();
        let repo = parts.get(1..3).map(|p| p.join("/")).unwrap_or_default();
        if parts[0] != "repos" || !known_repo(rule, &repo) || e.contains("://") {
            return Err(format!(
                "gh api só em repos/<dono/repo>/… de um repositório desta pergunta, não {e}"
            ));
        }
        return Ok(());
    }
    // Todo `-R`, e não o primeiro: o gh usa o último.
    let mut named = false;
    for (i, a) in args.iter().enumerate() {
        if !flag(a, "-R", "--repo") {
            continue;
        }
        let repo = match a.strip_prefix("--repo=") {
            Some(v) => v,
            None => args.get(i + 1).ok_or(format!("{a} sem valor"))?,
        };
        if !known_repo(rule, repo) {
            return Err(format!("{repo} não é um repositório desta pergunta"));
        }
        named = true;
    }
    if !named {
        return Err(format!("falta -R <dono/repo>: {use_}"));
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
    check_words(&w, rule).map_err(|e| format!("{BLOCKED} {e}"))
}

/// O mesmo, com o comando já em palavras.
pub(crate) fn check_words(w: &[String], rule: &Value) -> Result<(), String> {
    if let Some(a) = w.iter().find(|a| secret(a)) {
        return Err(format!("{a} é arquivo de segredo: o leme não lê"));
    }
    match w.first().map(String::as_str) {
        Some("git") => git(w, rule),
        Some("gh") => gh(w, rule),
        _ => Err("só git e gh de leitura".into()),
    }
}

/// Divide o comando nos `;`, `|`, `&&` e `||` que ficam fora de aspas. Recusa o resto que o shell
/// interpretaria: um `&` sozinho (segundo plano), `<`, `>` (redirecionamento), `$` e crase fora de
/// aspas simples, e a quebra de linha em qualquer lugar. Cada pedaço é conferido sozinho, e diz se
/// lê o anterior por um `|`.
pub fn segments(cmd: &str) -> Result<Vec<(bool, String)>, String> {
    let (mut out, mut cur, mut piped) = (Vec::new(), String::new(), false);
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
            (None, ';') => {
                out.push((piped, std::mem::take(&mut cur)));
                piped = false;
            }
            (None, '|') => {
                out.push((piped, std::mem::take(&mut cur)));
                piped = chars.next_if_eq(&'|').is_none();
            }
            (None, '&') => {
                if chars.next_if_eq(&'&').is_none() {
                    return Err("«&» sozinho roda em segundo plano: não use".into());
                }
                out.push((piped, std::mem::take(&mut cur)));
                piped = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err("aspas sem fechar".into());
    }
    out.push((piped, cur));
    let out: Vec<(bool, String)> = out
        .into_iter()
        .map(|(piped, s)| (piped, s.trim().to_string()))
        .filter(|(_, s)| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err("comando vazio".into());
    }
    Ok(out)
}

/// Um filtro que o cérebro da sessão única põe depois de um `|`: só lê o que o comando de antes
/// escreveu. A lista é fechada: as opções curtas sem valor e as que levam um valor (colado, ou na
/// palavra seguinte, que o programa consome como valor). Fora dela nada passa: nem opção longa (o
/// GNU aceita abreviação), nem `-` ou `--`, nem argumento solto, que seria um arquivo. Ler, listar e
/// procurar arquivo é com Read, Glob e Grep.
pub struct Filter {
    pub name: &'static str,
    flags: &'static str,
    values: &'static str,
    /// `-50`: quantas linhas (`head`, `tail`) ou o contexto (`grep`).
    digits: bool,
}

const fn filter_of(
    name: &'static str,
    flags: &'static str,
    values: &'static str,
    digits: bool,
) -> Filter {
    Filter {
        name,
        flags,
        values,
        digits,
    }
}

pub const FILTERS: &[Filter] = &[
    filter_of("head", "qv", "nc", true),
    filter_of("tail", "qv", "nc", true),
    filter_of("wc", "lwcmL", "", false),
    filter_of("cut", "s", "dfcb", false),
    filter_of("grep", "ivncowxqshaEFP", "emABC", true),
    filter_of("sort", "nrufbdgiMhVs", "kt", false),
    filter_of("uniq", "cdui", "fsw", false),
];

fn filter(w: &[String]) -> Result<(), String> {
    let name = w[0].as_str();
    let f = FILTERS
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| not_a_filter(name))?;
    let no = |a: &str| {
        format!(
            "{name} {a}: depois do «|» só as opções curtas de filtro, sem arquivo. Para ler ou \
             procurar arquivo, use Read, Grep ou Glob"
        )
    };
    let (mut loose, mut pattern_given) = (Vec::new(), false);
    let mut args = w[1..].iter();
    while let Some(a) = args.next() {
        let Some(short) = a.strip_prefix('-') else {
            loose.push(a);
            continue;
        };
        if short.is_empty() {
            return Err(no(a));
        }
        if f.digits && short.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        for (i, c) in short.char_indices() {
            if f.values.contains(c) {
                pattern_given |= c == 'e';
                if i + c.len_utf8() == short.len() && args.next().is_none() {
                    return Err(format!("{name} -{c} sem valor"));
                }
                break;
            }
            if !f.flags.contains(c) {
                return Err(no(a));
            }
        }
    }
    // Só o `grep` leva um argumento solto, o padrão, e só quando não veio em `-e`.
    let operands = usize::from(name == "grep" && !pattern_given);
    match loose.get(operands) {
        Some(a) => Err(no(a)),
        None => Ok(()),
    }
}

fn not_a_filter(name: &str) -> String {
    let filters: Vec<&str> = FILTERS.iter().map(|f| f.name).collect();
    format!(
        "{name} não roda: só git e gh de leitura e, depois de um «|», {}. Para ler, listar ou \
         procurar arquivo (um resultado salvo também), use Read, Glob ou Grep",
        filters.join(", ")
    )
}

/// Um caminho absoluto que o cérebro ou um trabalhador pode ler: dentro de uma pasta da regra
/// (`pastas`) e longe das `negar` (a `run/` do leme, onde ficam a regra e o turno, e as conversas do
/// Claude Code): nem dentro delas, nem uma pasta que as contém, que o Grep e o Glob varreriam. Das
/// conversas do próprio cérebro (`propria`) só os resultados grandes que o CLI salva.
pub fn readable(path: &str, rule: &Value) -> bool {
    let list = |k: &str| rule[k].as_array().map(Vec::as_slice).unwrap_or_default();
    let p = std::path::Path::new(path);
    if let Some(own) = rule["propria"].as_str()
        && inside(path, &[Value::from(own)])
    {
        return p.components().any(|c| c.as_os_str() == "tool-results");
    }
    // Um link dentro de uma pasta liberada não leva para dentro de uma negada.
    let real = std::fs::canonicalize(p).ok();
    let denied = list("negar").iter().filter_map(Value::as_str).any(|d| {
        let d = std::path::Path::new(d);
        p.starts_with(d)
            || d.starts_with(p)
            || real.as_ref().is_some_and(|r| {
                std::fs::canonicalize(d).is_ok_and(|d| r.starts_with(&d) || d.starts_with(r))
            })
    });
    let secret_link = real.is_some_and(|r| secret(&r.to_string_lossy()));
    inside(path, list("pastas")) && !denied && !secret_link
}

/// Confere o comando que o cérebro da sessão única roda: um ou vários `git` e `gh` de leitura,
/// encadeados com `|`, `&&`, `||` e `;`, sem redirecionamento nem substituição, cada um pelas mesmas
/// regras de um comando só. Depois de um `|`, também um filtro de `FILTERS`; no `agy`, nenhum.
pub fn check_read(cmd: &str, rule: &Value) -> Result<(), String> {
    let segs = segments(cmd).map_err(|e| format!("{BLOCKED} {e}"))?;
    for (piped, seg) in &segs {
        let w = words_in(seg, true).map_err(|e| format!("{BLOCKED} {e}"))?;
        let checked = match w.first().map(String::as_str) {
            Some("git" | "gh") => check_words(&w, rule),
            Some(_) if *piped && rule["backend"] != "agy" => filter(&w),
            name => Err(not_a_filter(name.unwrap_or_default())),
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
    // Encadeado (a sessão única): contamina se algum pedaço contamina; só `git`, `gh` e os filtros do
    // que eles escrevem passam o portão.
    if words(cmd).is_err()
        && let Ok(segs) = segments(cmd)
    {
        return segs.iter().any(|(_, s)| {
            words_in(s, true)
                .is_ok_and(|w| w.first().is_some_and(|f| f == "gh") && third_party_gh(&w))
        });
    }
    let Ok(w) = words(cmd) else { return true };
    // O git é conteúdo do repositório; só o gh traz texto de outras pessoas.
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

/// Cada subcomando do git que o portão aceita, com as opções dele.
#[cfg(all(test, unix))]
pub(crate) fn accepted() -> Vec<(&'static str, Vec<String>)> {
    let options = |g: &Git| {
        let long = g.long.iter().copied().flatten().map(|o| format!("--{o}"));
        long.chain(g.short.iter().map(|o| format!("-{o}")))
            .collect()
    };
    GIT.iter().map(|g| (g.sub, options(g))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule() -> Value {
        json!({"ferramentas": ["Bash"], "pastas": ["/src/loja", "/src/leme"],
            "repos": ["acme/loja"]})
    }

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
            "git -C /src/loja branch -a --merged",
            "git -C /src/loja branch -a --format '%(refname:short)'",
            "git -C /src/loja branch --sort=-committerdate",
            "git -C /src/loja tag --contains ba8dfc3",
            "git -C /src/loja tag -l --sort=-version:refname 'v*'",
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
            "gh pr list -R acme/loja --search '-label:wip'",
            "gh pr list -R acme/loja -S '-is:draft' -L 5",
            "gh pr list -R acme/loja --search '-label:\"good first issue\"'",
            "gh pr list -R acme/loja --search env --json url --jq '.[].url'",
            "gh pr list -R acme/loja --search 'repo:acme/loja is:open'",
            "gh pr list -R acme/loja --search '(is:open OR is:merged) \"fix (x\" in:title'",
            "gh pr list -R acme/loja --search='-label:wip org:ACME user:\"acme\"'",
            "gh run list -R acme/loja --branch chore/env-vars --json url --jq '.[].url'",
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
            // O que esconderia do corte o arquivo de segredo, ou o entregaria sem o nome.
            ("git -C /src/loja log -p --relative", "--relative"),
            ("git -C /src/loja show --word-diff HEAD", "--word-diff"),
            ("git -C /src/loja log --graph -p", "--graph"),
            ("git -C /src/loja log --graph --unified=1", "--graph"),
            ("gh pr diff 12 -R acme/loja --color always", "--color"),
            ("gh pr diff 12 -R acme/loja --color=always", "--color"),
            ("gh api repos/acme/loja/git/blobs/ba8dfc3", "que arquivo"),
            ("gh api repos/acme/loja/%67it/blobs/ba8dfc3", "que arquivo"),
            ("gh api repos/acme/loja/tarball/main", "que arquivo"),
            ("gh api repos/acme/loja/contents/%2Enpmrc", "segredo"),
            ("gh api repos/acme/loja/contents/.kube/config", "segredo"),
            ("gh api repos/acme/loja/contents/%2e%2e/x", "fora da pasta"),
            ("gh api repos/acme/loja/pulls/1/files -t x", "não vale"),
            ("gh api repos/acme/loja/pulls/1/files -i", "não vale"),
            (
                "gh api --cache --jq=. repos/acme/loja/pulls/1/files",
                "não é valor",
            ),
            ("git -C /src/loja log -p -- .env.production", "segredo"),
            (
                "git -C /src/loja ls-remote --upload-pack=touch origin",
                "--upload-pack",
            ),
            ("git -C /src/loja ls-remote ext::sh", "pelo nome"),
            // O endereço do remoto pode levar a credencial.
            ("git -C /src/loja ls-remote --get-url origin", "--get-url"),
            ("git -C /src/loja ls-remote", "pelo nome"),
            ("git -C /src/loja ls-remote --heads", "pelo nome"),
            (
                "git -C /src/loja branch --format='%(push:remotename)'",
                "credencial",
            ),
            (
                "git -C /src/loja branch --format='%(push:nobracket,remotename)'",
                "credencial",
            ),
            (
                "git -C /src/loja branch --format '%(upstream:remotename,short)'",
                "credencial",
            ),
            ("git -C /src/loja log 'main@{push}..'", "credencial"),
            (
                "git -C /src/loja tag -l --format='%(raw)'",
                "sem dizer qual",
            ),
            (
                "git -C /src/loja tag --list --format '%(refname) %(*raw)'",
                "sem dizer qual",
            ),
            (
                "git -C /src/loja branch --format='%(if)%(raw:size)%(then)x%(end)'",
                "sem dizer qual",
            ),
            (
                "git -C /src/loja ls-remote https://x.example/r",
                "pelo nome",
            ),
            // O valor que começa por - só colado na opção, e a opção sem valor não passa.
            (
                "git -C /src/loja branch --sort -- -D main",
                "--sort=<valor>",
            ),
            (
                "git -C /src/loja branch --format --list nova",
                "--format=<valor>",
            ),
            ("git -C /src/loja tag --format -l nova", "--format=<valor>"),
            (
                "git -C /src/loja branch --merged -- nova",
                "--merged=<valor>",
            ),
            (
                "git -C /src/loja ls-remote --sort -- origin",
                "--sort=<valor>",
            ),
            ("git -C /src/loja ls-remote --sort origin", "pelo nome"),
            (
                "git -C /src/loja log --grep --source HEAD",
                "--grep=<valor>",
            ),
            ("git -C /src/loja log --since -- app", "--since=<valor>"),
            ("git -C /src/loja log -p -S", "-S<valor>"),
            (
                "git -C /src/loja diff --diff-filter",
                "--diff-filter=<valor>",
            ),
            // Quem confere a assinatura é outro programa.
            ("git -C /src/loja log --format='%G?'", "assinatura"),
            (
                "git -C /src/loja show --pretty='tformat:%h %+GS'",
                "assinatura",
            ),
            (
                "git -C /src/loja branch --format '%(signature:key)'",
                "assinatura",
            ),
            ("git -C /src/loja tag --sort=-signature:grade", "assinatura"),
            (
                "git -C /src/loja ls-remote --sort=signature origin",
                "assinatura",
            ),
            // A busca no conteúdo só vale nos arquivos que os caminhos deixam.
            (
                "git -C /src/loja log -S frete --full-diff -- app",
                "--full-diff",
            ),
            (
                "git -C /src/loja log --full-diff -Gfrete -- app",
                "--full-diff",
            ),
            // branch e tag só listam.
            ("git -C /src/loja branch nova", "cria"),
            ("git -C /src/loja branch -a -- nova", "cria"),
            ("git -C /src/loja tag -- nova", "cria"),
            (
                "git -C /src/loja ls-remote -- https://x.example/r",
                "pelo nome",
            ),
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
            // Uma opção liga/desliga que o portão tomava por opção com valor escondia a seguinte.
            (
                "gh run list -R acme/loja --json databaseId -a --jq env.GH_TOKEN",
                "lê o ambiente",
            ),
            (
                "gh pr view 1 -R acme/loja --json url -c -q env",
                "lê o ambiente",
            ),
            ("gh run list -R acme/loja -a --jq=env", "lê o ambiente"),
            (
                "gh pr list -R acme/loja --search env -q env",
                "lê o ambiente",
            ),
            (
                "gh pr list -R acme/loja --search -qenv",
                "uma opção curta por vez",
            ),
            (
                "gh pr list -R acme/loja --json url --author --search -qenv",
                "uma opção curta por vez",
            ),
            (
                "gh pr list -R acme/loja --search -dw",
                "uma opção curta por vez",
            ),
            (
                "gh pr list -R acme/loja --author -label:x",
                "uma opção curta por vez",
            ),
            (
                "gh pr view 1 -R acme/loja --search -label:x",
                "uma opção curta por vez",
            ),
            (
                "gh run list -R acme/loja -a -qenv",
                "uma opção curta por vez",
            ),
            ("gh run list -R acme/loja -a --web", "--web"),
            ("gh pr list -R acme/loja --search 'x) OR (y'", "parêntese"),
            (
                "gh pr list -R acme/loja --search='a \") (\" b) OR (c'",
                "parêntese",
            ),
            ("gh pr list -R acme/loja -S 'frete (is:open'", "parêntese"),
            ("gh pr list -R acme/loja --search 'x\"'", "parêntese"),
            (
                "gh pr list -R acme/loja --search 'x \\\") OR (y \\\"'",
                "parêntese",
            ),
            (
                "gh pr list -R acme/loja --search 'repo:outra/privada'",
                "fora dos repositórios",
            ),
            (
                "gh pr list -R acme/loja --search '-label:x repo:outra/privada'",
                "fora dos repositórios",
            ),
            (
                "gh pr list -R acme/loja --search=REPO:outra/privada",
                "fora dos repositórios",
            ),
            (
                "gh pr list -R acme/loja -S 'is:open (org:outra)'",
                "fora dos repositórios",
            ),
            (
                "gh pr list -R acme/loja --search 'user:outra'",
                "fora dos repositórios",
            ),
            (
                "gh pr list -R acme/loja --search 'repo:\"outra/privada\"'",
                "fora dos repositórios",
            ),
            ("gh pr view 1 -R acme/loja -c -w", "-w abre"),
            (
                "gh pr list -R acme/loja -R acme/outra",
                "não é um repositório",
            ),
            (
                "gh pr list -R acme/loja --repo=acme/outra",
                "não é um repositório",
            ),
            (
                "gh pr view 1 -R acme/loja -c -R acme/outra",
                "não é um repositório",
            ),
            (
                "gh pr view -R acme/loja -c https://github.com/evil/x/pull/1",
                "passe o número",
            ),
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

    /// A lista é fechada: de cada filtro, toda letra fora dela, toda opção longa, `-`, `--` e
    /// qualquer arquivo são recusados.
    #[test]
    fn nothing_outside_the_filter_list_passes() {
        let rule = serde_json::json!({"pastas": ["/r"], "encadear": true});
        let ok = |tail: &str| check_read(&format!("git -C /r log | {tail}"), &rule).is_ok();
        let letters = ('a'..='z').chain('A'..='Z');
        for f in FILTERS {
            let name = f.name;
            let pattern = if name == "grep" { " x" } else { "" };
            for c in letters.clone() {
                let listed = f.flags.contains(c);
                let takes = f.values.contains(c);
                if takes {
                    // Com `-e`, o padrão já veio: um argumento solto seria um arquivo.
                    let rest = if c == 'e' { "" } else { pattern };
                    assert!(ok(&format!("{name} -{c} 1{rest}")), "{name} -{c}");
                } else {
                    assert_eq!(ok(&format!("{name} -{c}{pattern}")), listed, "{name} -{c}");
                }
            }
            for bad in [
                "-",
                "--",
                "--help",
                "--output=x",
                "--files0-from=x",
                "-o/x",
                "--o=x",
                "x y",
                "/etc/passwd",
                "../x",
                "./x",
                "''",
            ] {
                assert!(!ok(&format!("{name}{pattern} {bad}")), "{name} {bad}");
            }
        }
        for name in [
            "cat", "find", "diff", "date", "stat", "ls", "du", "echo", "tee", "xargs", "sed",
            "awk", "sh", "env", "tr", "nl", "tac", "rev",
        ] {
            assert!(!ok(name), "{name}");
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
