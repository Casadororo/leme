//! As travas de um trabalho em segundo plano: o que sai para outras pessoas ou é difícil de desfazer
//! (merge, branch principal, release ou tag, deploy, escrita por conector) só roda se o operador o pediu
//! para este trabalho. Quem decide é o portão (`leme portao`), a cada chamada, também a dos subagentes.
//!
//! A permissão ([`Grant`]) nasce das palavras do operador ([`hear`]), nunca do texto do modelo, e fica no
//! contrato do trabalho. O que o portão recusou fica no registro dele, e o fim do trabalho o mostra ao
//! operador, que libera com um clique ([`line`]) ou, num merge, pelo cartão.
//!
//! Isto segura o caminho normal do modelo, e não um programa escrito para contornar: `docs/desenho.md`,
//! «As travas de um trabalho».

use crate::Res;
use crate::config::Config;
use crate::contract::{self, Contract};
use crate::worker::BLOCKED;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const MERGE: &str = "merge";
const MAIN: &str = "principal";
const RELEASE: &str = "release";
const DEPLOY: &str = "deploy";
const WRITE: &str = "conector";
const ERASE: &str = "apagar";

/// O que o operador liberou para um trabalho: a ação e o alvo dela. No merge, `dono/repo#12` é aquele PR, e
/// `dono/repo`, só o que o trabalho abrir. Depois de um `@`, o ambiente do deploy ou a versão da release.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub acao: String,
    pub alvo: String,
}

fn grant(acao: &str, alvo: impl Into<String>) -> Grant {
    Grant {
        acao: acao.into(),
        alvo: alvo.into(),
    }
}

impl Grant {
    fn text(&self) -> String {
        let (to, more) = match self.alvo.split_once('@') {
            Some((to, more)) if [DEPLOY, RELEASE].contains(&&*self.acao) => (to, more),
            _ => (&*self.alvo, ""),
        };
        match (&*self.acao, more) {
            (MERGE, _) if to.contains('#') => format!("o merge de {to}"),
            (MERGE, _) => format!("o merge do PR que ele abrir em {to}"),
            (MAIN, _) => format!("a escrita na branch principal de {to}"),
            (RELEASE, "") => format!("a release ou a tag em {to}"),
            (RELEASE, v) => format!("a release {v} em {to}"),
            (DEPLOY, "") => format!("o deploy de {to}"),
            (DEPLOY, e) => format!("o deploy de {to} em {e}"),
            (ERASE, _) => format!("apagar, mover ou arquivar em {to}"),
            _ => format!("a escrita pelo conector em {to}"),
        }
    }
}

/// O que está liberado, em palavras; vazio, nada.
pub fn list(g: &[Grant]) -> String {
    let all: Vec<String> = g.iter().map(Grant::text).collect();
    all.join("; ")
}

/// A frase com que o operador libera, num clique, o que o portão segurou. O núcleo a escreve e a reconhece
/// inteira ([`hear`]).
pub fn line(held: &[Grant]) -> Option<String> {
    (!held.is_empty()).then(|| format!("Libero: {}.", list(held)))
}

// ── O que o operador pediu ──────────────────────────────────────────────────────────────────────────────

const DO: &[&str] = &[
    "faz", "faça", "faca", "fazer", "faze", "dá", "da", "dar", "dê", "roda", "rode", "rodar",
    "até", "ate",
];
/// «Deixa mergeado», «quero no ar».
const LEAVE: &[&str] = &["deixa", "deixe", "deixar", "entrega", "entregue", "quero"];
const MERGE_VERB: &[&str] = &["mergeia", "mergeie", "merja"];
const DEPLOY_VERB: &[&str] = &["deploya", "deploye"];
const CUT: &[&str] = &[
    "corta", "corte", "cortar", "publica", "publique", "publicar", "lança", "lance", "lançar",
    "solta", "solte", "soltar",
];
const MAKE: &[&str] = &[
    "cria", "crie", "criar", "gera", "gere", "gerar", "sobe", "suba", "subir",
];
const UP: &[&str] = &[
    "sobe", "suba", "subir", "coloca", "coloque", "bota", "bote", "põe", "manda", "mande",
    "publica", "publique",
];
const PUSH: &[&str] = &[
    "push", "commit", "commita", "commite", "commitar", "empurra", "empurre", "sobe", "suba",
    "manda", "mande",
];
const SAY: &[&str] = &[
    "manda",
    "mande",
    "mandar",
    "envia",
    "envie",
    "enviar",
    "posta",
    "poste",
    "postar",
    "avisa",
    "avise",
    "avisar",
    "responde",
    "responda",
    "responder",
    "comenta",
    "comente",
    "comentar",
    "cria",
    "crie",
    "criar",
    "abre",
    "abra",
    "abrir",
    "atualiza",
    "atualize",
    "atualizar",
    "edita",
    "edite",
    "editar",
    "preenche",
    "preencha",
    "escreve",
    "escreva",
    "publica",
    "publique",
];
const DROP: &[&str] = &[
    "apaga", "apague", "apagar", "exclui", "exclua", "excluir", "arquiva", "arquive", "arquivar",
    "move", "mova", "mover", "fecha", "feche", "fechar",
];
const PROD: &[&str] = &["produção", "producao", "prod", "prd", "production"];
const TEST: &[&str] = &[
    "homologação",
    "homologacao",
    "homolog",
    "hml",
    "staging",
    "stg",
    "tst",
    "qa",
];
/// Quem fala do que outro faz, ou de quando, não está mandando fazer.
const ASIDE: &[&str] = &["quem", "que", "eu", "ele", "ela", "bot", "ninguém", "você"];
const LATER: &[&str] = &[
    "para", "pra", "quando", "ao", "se", "antes", "após", "apos", "como", "sem", "depois", "falta",
];
/// «O que mudou até o merge» conta uma história; «leva até o merge» é uma ordem.
const TELLS: &[&str] = &[
    "que",
    "mudou",
    "lê",
    "le",
    "leia",
    "ler",
    "olha",
    "olhe",
    "vê",
    "ve",
    "veja",
    "ver",
    "confere",
    "confira",
    "compara",
    "compare",
    "explica",
    "explique",
    "resume",
    "resuma",
    "histórico",
    "historico",
    "falta",
];

/// O texto sem o que o operador citou de outra pessoa: entre aspas ou crases, num bloco de código ou numa
/// linha começada com `>`.
fn own_words(text: &str) -> String {
    let mut out = String::new();
    let (mut code, mut until) = (false, None);
    for l in text.lines() {
        if l.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if code || l.trim_start().starts_with('>') {
            continue;
        }
        for c in l.chars() {
            match (until, c) {
                (Some(u), c) if c == u => until = None,
                (Some(_), _) => {}
                (None, '«') => until = Some('»'),
                (None, '“') => until = Some('”'),
                (None, '"' | '`') => until = Some(c),
                _ => out.push(c),
            }
        }
        out.push('\n');
    }
    out
}

/// As orações, com a pontuação de um link inteira.
fn clauses(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        let ends = it.peek().is_none_or(|n| n.is_whitespace());
        if c == '\n' || ",;!()".contains(c) || (".:?".contains(c) && ends) {
            if c == '?' {
                out.last_mut().unwrap().push('?');
            }
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// Um link, um canal, um e-mail ou um número de card.
fn target(w: &str) -> bool {
    let slack = w.len() >= 9
        && w.starts_with(['C', 'D', 'G', 'U'])
        && w.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    let github = w.starts_with("https://github.com/");
    (w.starts_with("https://") && !github)
        || (w.starts_with('#') && w.len() > 2 && !w[1..].starts_with(|c: char| c.is_ascii_digit()))
        || (w.contains('@') && w.contains('.'))
        || (w.len() >= 4 && w.chars().all(|c| c.is_ascii_digit()))
        || slack
}

/// O que as palavras do operador liberam (`true`) ou proíbem (`false`) no trabalho em `repo`.
fn orders(text: &str, repo: &str) -> Vec<(bool, Grant)> {
    let mut out = vec![];
    for clause in clauses(&own_words(text)) {
        let w: Vec<String> = clause
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        let any = |set: &[&str]| w.iter().any(|x| set.contains(&&**x));
        let at = |set: &[&str]| w.iter().position(|x| set.contains(&&**x));
        // O verbo em `i` é uma ordem: nem o que outro faz («quem faz»), nem o quando, o como ou o para quê
        // («quando sobe», «o que falta para fazer»). «Depois faz» é uma ordem; «depois de fazer», não.
        let asked = |i: usize| {
            let when = |j: usize| {
                LATER.contains(&&*w[j])
                    && (w[j] != "depois" || w.get(j + 1).is_some_and(|x| x == "de"))
            };
            let up_to = ["até", "ate"].contains(&&*w[i]);
            let before = i.checked_sub(1);
            !before.is_some_and(|b| when(b) || !up_to && ASIDE.contains(&&*w[b]))
                && !(w[i].ends_with('r') && (0..i).any(|j| when(j) || w[j] == "de"))
                && !(up_to && w[..i].iter().any(|x| TELLS.contains(&&**x)))
        };
        // Uma das de `verbs` até `far` palavras antes, dita como ordem.
        let told = |i: usize, verbs: &[&str], far: usize| {
            (i.saturating_sub(far)..i).any(|v| verbs.contains(&&*w[v]) && asked(v))
        };
        let verb = |set: &[&str], infinitive: &str| {
            at(set).is_some_and(asked) || at(&[infinitive]).is_some_and(asked)
        };
        let noun = |n: &[&str], verbs: &[&str]| at(n).is_some_and(|i| told(i, verbs, 2));
        let env = if any(TEST) {
            "@homologação"
        } else if any(PROD) {
            "@produção"
        } else {
            ""
        };
        let version = clause.split_whitespace().find(|v| version(v));

        let mut found = vec![];
        if noun(&["merge"], DO) || noun(&["mergeado"], LEAVE) || verb(MERGE_VERB, "mergear") {
            let prs = crate::agents::cited(&clause, repo);
            match prs.is_empty() {
                true => found.push(grant(MERGE, repo)),
                false => found.extend(prs.iter().map(|(r, n)| grant(MERGE, format!("{r}#{n}")))),
            }
        }
        let up = (0..w.len()).any(|i| {
            let place = PROD.contains(&&*w[i]) || TEST.contains(&&*w[i]);
            let air = i > 0 && w[i] == "ar" && w[i - 1] == "no";
            place && told(i, UP, 4) || air && told(i, &[UP, LEAVE].concat(), 5)
        });
        // «Roda o kamal deploy»: o nome da ferramenta vem no meio.
        let ship = at(&["deploy"]).is_some_and(|i| told(i, DO, 3));
        if ship || verb(DEPLOY_VERB, "deployar") || up {
            found.push(grant(DEPLOY, format!("{repo}{env}")));
        }
        let notes = any(&["notes", "notas"]);
        if !notes
            && (noun(&["release", "tag"], &[DO, CUT, MAKE].concat())
                || noun(&["versão", "versao"], CUT))
        {
            let v = version.map(|v| format!("@{}", v.trim_end_matches(['.', ':'])));
            found.push(grant(RELEASE, format!("{repo}{}", v.unwrap_or_default())));
        }
        let on_main = at(PUSH).is_some_and(|i| {
            let after = &w[i + 1..(i + 6).min(w.len())];
            let main = after
                .iter()
                .position(|x| ["main", "master", "principal"].contains(&&**x));
            main.is_some_and(|m| {
                after[..m]
                    .iter()
                    .any(|x| ["na", "no", "pra", "para", "à"].contains(&&**x))
            })
        });
        if on_main && !any(&["pr", "pull"]) {
            found.push(grant(MAIN, repo));
        }
        let to = clause
            .split_whitespace()
            .map(|x| x.trim_end_matches(['.', ':']).trim_matches(['<', '>', '*']))
            .filter(|x| target(x));
        for (set, act) in [(SAY, WRITE), (DROP, ERASE)] {
            if at(set).is_some_and(asked) {
                found.extend(to.clone().map(|x| grant(act, x)));
            }
        }

        // «Não faz o merge» e «o merge eu faço» tiram a permissão, com ou sem o verbo.
        // «Espera o CI e faz o merge» é uma ordem; «espera para fazer o merge», não.
        let wait = at(crate::order::WAIT).is_some_and(|i| !w[i..].iter().any(|x| x == "e"));
        let no = wait
            || any(crate::order::NO)
            || any(&["sem", "segura", "segure", "comigo", "faço", "mergeio"]);
        if no {
            for (word, act) in [
                ("merge", MERGE),
                ("mergeia", MERGE),
                ("mergeie", MERGE),
                ("mergear", MERGE),
                ("mergeio", MERGE),
                ("deploy", DEPLOY),
                ("deployar", DEPLOY),
                ("release", RELEASE),
                ("tag", RELEASE),
                ("main", MAIN),
            ] {
                if any(&[word]) {
                    out.push((false, grant(act, repo)));
                }
            }
            out.extend(found.into_iter().map(|g| (false, g)));
        } else if !clause.ends_with('?') && !any(&["antes"]) {
            out.extend(found.into_iter().map(|g| (true, g)));
        }
    }
    out
}

/// O que as palavras de um pedido novo liberam.
pub fn granted(words: &str, repo: &str) -> Vec<Grant> {
    let mut c = Contract {
        repo: repo.into(),
        ..Contract::default()
    };
    hear(&mut c, words);
    c.pode
}

/// O operador falou com o trabalho: o que ele disse libera, proíbe ou aceita o que o portão segurou. O
/// «Complete o que faltou» lista itens que o modelo escreveu, então dele só vale a frase do núcleo.
pub fn hear(c: &mut Contract, words: &str) {
    if let Some(l) = line(&c.seguro)
        && words.contains(&l)
    {
        for g in std::mem::take(&mut c.seguro) {
            if !c.pode.contains(&g) {
                c.pode.push(g);
            }
        }
    }
    c.seguro.clear();
    let typed: Vec<&str> = words
        .split("\n\n")
        .filter(|p| !p.starts_with(crate::tasks::REST) && !p.starts_with("Libero: "))
        .collect();
    if c.repo.is_empty() {
        return;
    }
    for (yes, g) in orders(&typed.join("\n\n"), &c.repo) {
        c.pode.retain(|x| x.acao != g.acao || (yes && *x != g));
        if yes {
            c.pode.push(g);
        }
    }
}

// ── A regra e as opções da sessão ───────────────────────────────────────────────────────────────────────

/// A regra do portão de um trabalho (`<id>.portao.json`). O que é de cada organização (o comando de deploy,
/// outra branch protegida, o conector que só lê) vem de `~/.config/leme/travas.toml`.
pub fn rule(cfg: &Config, task: &Path) -> Res<Value> {
    let own = cfg.conf_dir.join("travas.toml");
    let t = crate::config::read_toml(&own)?;
    let strings = |k: &str| -> Vec<String> {
        let all = t.get(k).and_then(|v| v.as_array());
        let all = all.into_iter().flatten();
        all.filter_map(|v| v.as_str().map(String::from)).collect()
    };
    let mut free = strings("livres");
    free.extend(cfg.cards.reading.iter().cloned());
    free.push(cfg.cards.read.clone());
    free.retain(|f| !f.is_empty());
    Ok(
        json!({"trabalho": task, "deploy": strings("deploy"), "principais": strings("principais"),
        "livres": free, "guardados": [crate::tasks::dir(cfg), own],
        "ajustes": task.with_extension("trava.json")}),
    )
}

/// As opções que prendem a sessão: os segredos negados, como na análise, e o portão. O `false` explícito
/// vale mais que um `disableAllHooks` do projeto, que desligaria o portão (medido no 2.1.358).
pub fn settings(exe: &Path, rule: &Path) -> Res<Value> {
    let mut s = crate::brain::deny_secrets();
    s["disableAllHooks"] = false.into();
    s["hooks"] = crate::worker::hook_with(exe, rule)?;
    Ok(s)
}

// ── O portão ────────────────────────────────────────────────────────────────────────────────────────────

/// Por que uma chamada não roda. Com a permissão que falta, o fim do trabalho a mostra ao operador; sem
/// ela, é só o jeito de chamar que está errado.
#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub needs: Option<Grant>,
    pub why: String,
}

fn needs(g: Grant) -> Refusal {
    let why = format!(
        "{BLOCKED} {} é do operador, e ele não pediu isso neste trabalho. Não tente por outro caminho: siga com o \
         resto, entregue e diga em `falta` que isso espera a liberação dele, sem perguntar; o leme mostra a ele \
         o que liberar.",
        g.text()
    );
    Refusal {
        needs: Some(g),
        why,
    }
}

fn wrong(why: &str) -> Refusal {
    Refusal {
        needs: None,
        why: format!("{BLOCKED} {why}"),
    }
}

/// A chamada de um trabalho passa? A recusa fica em `<id>.portao.log`, com a vez dele, para o fim
/// ([`held`]).
pub fn gate(rule_path: &Path, rule: &Value, call: &Value) -> Result<(), String> {
    let c = contract::load(Path::new(rule["trabalho"].as_str().unwrap_or_default()));
    let c = c.unwrap_or_default();
    let Err(r) = check(rule, &c, call) else {
        return Ok(());
    };
    let entry = json!({"vez": c.vez, "tool": call["tool_name"], "falta": r.needs, "erro": r.why});
    note(&rule_path.with_extension("log"), &entry);
    Err(r.why)
}

fn note(log: &Path, entry: &Value) {
    let mut open = std::fs::OpenOptions::new();
    if let Ok(mut f) = open.create(true).append(true).open(log) {
        let _ = std::io::Write::write_all(&mut f, format!("{entry}\n").as_bytes());
    }
}

fn noted(log: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let all = text.lines().map(serde_json::from_str);
    all.filter_map(Result::ok).collect()
}

/// O que o portão recusou desde a última vez que o operador soube do trabalho, e ele ainda não liberou.
pub fn held(task: &Path, c: &Contract) -> Vec<Grant> {
    let mut out: Vec<Grant> = vec![];
    for v in noted(&task.with_extension("portao.log")) {
        let g = serde_json::from_value::<Grant>(v["falta"].clone());
        if let Ok(g) = g
            && v["vez"].as_u64().is_some_and(|n| n > c.fechada.into())
            && !c.pode.contains(&g)
            && !out.contains(&g)
        {
            out.push(g);
        }
    }
    out.truncate(6);
    out
}

pub fn check(rule: &Value, c: &Contract, call: &Value) -> Result<(), Refusal> {
    let tool = call["tool_name"].as_str().unwrap_or_default();
    let input = &call["tool_input"];
    // A pergunta de teste de cada sessão que abre (`worker::hook`), ou uma entrada que não se leu.
    if tool.is_empty() || tool == "pergunta-de-teste" {
        return Err(wrong(
            "não entendi a chamada, e nada roda sem a conferência.",
        ));
    }
    let kept = strings(&rule["guardados"]);
    if let Some(p) = input["file_path"]
        .as_str()
        .or(input["notebook_path"].as_str())
        && !matches!(tool, "Read")
        && kept.iter().any(|k| Path::new(p).starts_with(k))
    {
        return Err(wrong(KEPT));
    }
    if let Some(rest) = tool.strip_prefix("mcp__") {
        return connector(rule, c, tool, rest, input);
    }
    if matches!(tool, "RemoteTrigger" | "PublishPlugin") {
        return Err(needs(grant(WRITE, tool)));
    }
    let Some(cmd) = input["command"].as_str() else {
        return Ok(());
    };
    let own = rule["ajustes"].as_str().unwrap_or_default();
    let shown = match own.is_empty() {
        true => cmd.to_string(),
        false => cmd.replace(own, ""),
    };
    if kept.iter().any(|k| shown.contains(k.as_str())) {
        return Err(wrong(KEPT));
    }
    let mut cmds = vec![];
    split(cmd, 0, &mut cmds);
    let mut shell = Shell {
        rule,
        c,
        dir: call["cwd"].as_str().unwrap_or(".").into(),
        branch: None,
        tags: vec![],
    };
    cmds.iter().try_for_each(|c| shell.run(c, 0))
}

const KEPT: &str = "esse arquivo guarda o que o operador liberou para o trabalho, e só o leme o escreve. Siga sem ele.";

fn strings(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|x| x.as_str().map(String::from)).collect()
}

// ── Os conectores ───────────────────────────────────────────────────────────────────────────────────────

/// Os servidores que só mexem nesta máquina.
const LOCAL: &[&str] = &[
    "leme_contrato",
    "chrome-devtools",
    "claude-in-chrome",
    "playwright",
    "puppeteer",
    "ide",
    "claude-artifacts",
];
const READS: &[&str] = &[
    "get",
    "list",
    "read",
    "search",
    "fetch",
    "find",
    "query",
    "view",
    "show",
    "describe",
    "lookup",
    "load",
    "guide",
    "download",
    "whoami",
    "check",
    "count",
    "diff",
    "preview",
    "validate",
    "estimate",
    "analyze",
    "aggregate",
    "explore",
    "expand",
    "inspect",
    "discover",
    "summarize",
    "ler",
    "listar",
    "buscar",
    "ver",
    "mostrar",
    "procurar",
    "consultar",
];
const WRITES: &[&str] = &[
    "create",
    "add",
    "send",
    "post",
    "update",
    "edit",
    "publish",
    "upload",
    "share",
    "schedule",
    "reply",
    "forward",
    "set",
    "change",
    "assign",
    "merge",
    "close",
    "complete",
    "write",
    "insert",
    "append",
    "comment",
    "submit",
    "run",
    "execute",
    "start",
    "stop",
    "trigger",
    "enable",
    "disable",
    "cancel",
    "approve",
    "reject",
    "mark",
    "apply",
    "copy",
    "rename",
    "duplicate",
    "import",
    "save",
    "deploy",
    "invite",
    "label",
    "resolve",
    "criar",
    "enviar",
    "mandar",
    "editar",
    "comentar",
    "publicar",
];
const ERASES: &[&str] = &[
    "delete", "remove", "archive", "trash", "move", "close", "cancel", "apagar", "excluir",
    "arquivar", "mover",
];

fn connector(
    rule: &Value,
    c: &Contract,
    tool: &str,
    rest: &str,
    input: &Value,
) -> Result<(), Refusal> {
    let (server, name) = rest.split_once("__").unwrap_or((rest, ""));
    let free = strings(&rule["livres"]);
    if LOCAL.contains(&server) || free.iter().any(|f| f == tool || f == server) {
        return Ok(());
    }
    let mut verbs = String::new();
    for c in name.chars() {
        if c.is_uppercase() {
            verbs.push('_');
        }
        verbs.extend(c.to_lowercase());
    }
    let verbs: Vec<&str> = verbs.split(['_', '-']).filter(|v| !v.is_empty()).collect();
    let first = verbs
        .iter()
        .find(|v| READS.contains(v) || WRITES.contains(v) || ERASES.contains(v));
    let strong = [
        "create", "send", "delete", "update", "archive", "merge", "publish",
    ];
    let reads =
        first.is_some_and(|v| READS.contains(v)) && !verbs.iter().any(|v| strong.contains(v));
    // O conector da conta de verbo desconhecido se recusa; o servidor do projeto, só com um verbo de escrita.
    if reads || (first.is_none() && !server.starts_with("claude_ai_")) {
        return Ok(());
    }
    let act = match verbs.iter().any(|v| ERASES.contains(v)) {
        true => ERASE,
        false => WRITE,
    };
    let mut values = vec![];
    texts(input, &mut values);
    // O alvo é um campo inteiro da chamada, nunca um pedaço do texto que ela leva.
    values.retain(|v| !v.contains(char::is_whitespace) && v.len() <= 500);
    let ok = |v: &str| {
        c.pode
            .iter()
            .any(|g| g.acao == act && (v == g.alvo || key(v) == key(&g.alvo)))
    };
    let mails = values.iter().filter(|v| v.contains('@') && v.contains('.'));
    if mails.clone().all(|v| ok(v)) && (values.iter().any(|v| ok(v)) || ok(tool)) {
        return Ok(());
    }
    let to = mails
        .chain(values.iter())
        .find(|v| target(v) || v.len() >= 8 && v.contains(|c: char| c.is_ascii_digit()));
    Err(needs(grant(act, to.map_or(tool, |v| v.as_str()))))
}

/// O identificador que um link leva: o canal de uma mensagem do Slack, ou o último pedaço com número.
fn key(v: &str) -> &str {
    let Some(path) = v.strip_prefix("https://") else {
        return v;
    };
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').skip(1).filter(|p| !p.is_empty()).collect();
    if let Some(i) = parts.iter().position(|p| *p == "archives") {
        return parts.get(i + 1).copied().unwrap_or(v);
    }
    let id = |p: &&&str| p.len() >= 4 && p.contains(|c: char| c.is_ascii_digit());
    parts.iter().rev().find(id).copied().unwrap_or(v)
}

fn texts(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.trim().into()),
        Value::Number(n) => out.push(n.to_string()),
        Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
        Value::Object(o) => o.values().for_each(|x| texts(x, out)),
        _ => {}
    }
}

// ── Os comandos ─────────────────────────────────────────────────────────────────────────────────────────

/// Um comando simples de uma linha de shell. O pedaço que só se sabe ao rodar fica como `$`.
#[derive(Default, Debug)]
struct Cmd {
    words: Vec<String>,
    /// O texto que ele recebe por `<<`.
    stdin: String,
}

/// Separa uma linha de shell nos comandos que ela roda, também os de `$(…)`. Não precisa entender tudo: o
/// que ele não entende vira palavra.
fn split(src: &str, depth: usize, out: &mut Vec<Cmd>) {
    if depth > 8 {
        return;
    }
    // A quebra no fim fecha o último comando.
    let s: Vec<char> = src.chars().chain(['\n']).collect();
    let get = |i: usize| s.get(i).copied().unwrap_or('\0');
    let text = |a: usize, b: usize| s[a.min(s.len())..b.min(s.len())].iter().collect::<String>();
    // O `)` que fecha o `(` de antes de `i`.
    let close = |mut i: usize| {
        let (mut open, mut quote) = (1, None);
        while i < s.len() {
            match (quote, s[i]) {
                (_, '\\') => i += 1,
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(s[i]),
                (None, '(') => open += 1,
                (None, ')') => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
            i += 1;
        }
        i
    };
    let tick = |mut i: usize| {
        while i < s.len() && s[i] != '`' {
            i += 1 + usize::from(s[i] == '\\');
        }
        i
    };
    let (mut cmd, mut word, mut open, mut skip) = (Cmd::default(), String::new(), false, false);
    let mut docs: Vec<(String, bool)> = vec![];
    let (mut i, mut from) = (0, out.len());
    // Fecha a palavra; `skip`, a que é o arquivo de um redirecionamento.
    macro_rules! end_word {
        () => {
            if open || !word.is_empty() {
                let w = std::mem::take(&mut word);
                if !std::mem::take(&mut skip) {
                    cmd.words.push(w);
                }
            }
            open = false;
        };
    }
    macro_rules! end_cmd {
        () => {
            end_word!();
            skip = false;
            if !cmd.words.is_empty() || !cmd.stdin.is_empty() {
                out.push(std::mem::take(&mut cmd));
            }
        };
    }
    while i < s.len() {
        match s[i] {
            '\\' => {
                if get(i + 1) != '\n' {
                    word.extend(s.get(i + 1));
                    open = true;
                }
                i += 1;
            }
            '\'' => {
                let end = (i + 1..s.len()).find(|&j| s[j] == '\'').unwrap_or(s.len());
                word += &text(i + 1, end);
                (open, i) = (true, end);
            }
            '"' => {
                open = true;
                i += 1;
                while i < s.len() && s[i] != '"' {
                    match s[i] {
                        '\\' => {
                            if !"$`\"\\\n".contains(get(i + 1)) {
                                word.push('\\');
                            }
                            word.extend(s.get(i + 1).filter(|c| **c != '\n'));
                            i += 1;
                        }
                        '$' if get(i + 1) == '(' => {
                            let end = close(i + 2);
                            split(&text(i + 2, end), depth + 1, out);
                            word.push('$');
                            i = end;
                        }
                        '`' => {
                            let end = tick(i + 1);
                            split(&text(i + 1, end), depth + 1, out);
                            word.push('$');
                            i = end;
                        }
                        c => word.push(c),
                    }
                    i += 1;
                }
            }
            '$' | '<' | '>' if get(i + 1) == '(' => {
                let end = close(i + 2);
                split(&text(i + 2, end), depth + 1, out);
                word.push('$');
                (open, i) = (true, end);
            }
            '`' => {
                let end = tick(i + 1);
                split(&text(i + 1, end), depth + 1, out);
                word.push('$');
                (open, i) = (true, end);
            }
            '<' if get(i + 1) == '<' && get(i + 2) != '<' => {
                end_word!();
                i += 2 + usize::from(get(i + 2) == '-');
                while get(i) == ' ' {
                    i += 1;
                }
                let start = i;
                while i < s.len() && !s[i].is_whitespace() && !";|&<>()".contains(s[i]) {
                    i += 1;
                }
                let mark = text(start, i);
                let plain = !mark.contains(['\'', '"', '\\']);
                docs.push((mark.replace(['\'', '"', '\\'], ""), plain));
                continue;
            }
            '<' | '>' => {
                if word.chars().all(|c| c.is_ascii_digit()) {
                    word.clear();
                }
                end_word!();
                let here = get(i + 1) == '<';
                while "<>&|".contains(get(i + 1)) && i + 1 < s.len() {
                    i += 1;
                }
                // O `<<<` leva um texto ao comando; os outros, um arquivo.
                skip = !here;
            }
            '&' if get(i + 1) == '>' => {}
            '\n' => {
                end_cmd!();
                for (mark, plain) in std::mem::take(&mut docs) {
                    let start = i + 1;
                    let mut end = start;
                    loop {
                        let eol = (end..s.len()).find(|&j| s[j] == '\n').unwrap_or(s.len());
                        if text(end, eol).trim_start_matches('\t') == mark || eol >= s.len() {
                            i = eol;
                            break;
                        }
                        end = eol + 1;
                    }
                    let body = text(start, end);
                    if plain && (body.contains("$(") || body.contains('`')) {
                        // Só o que o shell roda dentro do texto.
                        split(&format!("\"{}\"", body.replace('"', " ")), depth + 1, out);
                        out.retain(|c| !(c.words.len() == 1 && c.words[0].contains('\n')));
                    }
                    let last = out.len();
                    for c in &mut out[from.min(last)..] {
                        c.stdin += &body;
                    }
                }
                from = out.len();
            }
            ';' | '|' | '&' | '(' | ')' => {
                end_cmd!();
            }
            '#' if !open && word.is_empty() => {
                while i + 1 < s.len() && s[i + 1] != '\n' {
                    i += 1;
                }
            }
            c if c.is_whitespace() => {
                end_word!();
            }
            c => word.push(c),
        }
        i += 1;
    }
}

const SHELLS: &[&str] = &[
    "bash", "sh", "zsh", "dash", "ksh", "fish", "eval", "ssh", "su", "source", ".",
];
/// O que só escreve ou procura o texto que recebe.
const TEXT: &[&str] = &[
    "echo", "printf", "grep", "rg", "ag", "man", "which", "type", "cat", "ls", "test", "[",
];
const WRAPS: &[&str] = &[
    "sudo", "env", "time", "timeout", "nohup", "nice", "xargs", "npx", "bundle", "exec", "uv",
    "run", "python", "python3", "ruby", "node", "command",
];
const RUNNERS: &[&str] = &[
    "npm", "yarn", "pnpm", "bun", "make", "just", "rake", "cap", "task", "mise", "gradle",
    "gradlew",
];
const PUBLISH: &[&str] = &[
    "npm publish",
    "yarn publish",
    "yarn npm publish",
    "pnpm publish",
    "bun publish",
    "cargo publish",
    "gem push",
    "twine upload",
    "poetry publish",
    "uv publish",
    "docker push",
    "docker buildx build --push",
    "podman push",
    "goreleaser release",
    "vsce publish",
    "mvn deploy",
    "helm push",
];
const DEPLOYS: &[&str] = &[
    "kamal deploy",
    "kamal redeploy",
    "kamal rollback",
    "kamal setup",
    "kamal remove",
    "fly deploy",
    "flyctl deploy",
    "vercel deploy",
    "vercel --prod",
    "netlify deploy",
    "kubectl apply",
    "kubectl create",
    "kubectl delete",
    "kubectl replace",
    "kubectl patch",
    "kubectl scale",
    "kubectl set",
    "kubectl rollout restart",
    "kubectl rollout undo",
    "helm install",
    "helm upgrade",
    "helm uninstall",
    "helm rollback",
    "terraform apply",
    "terraform destroy",
    "tofu apply",
    "tofu destroy",
    "pulumi up",
    "pulumi destroy",
    "serverless deploy",
    "sls deploy",
    "cdk deploy",
    "sam deploy",
    "gcloud app deploy",
    "gcloud run deploy",
    "firebase deploy",
    "wrangler deploy",
    "wrangler publish",
    "eb deploy",
    "railway up",
    "ansible-playbook",
];

/// A pasta e a branch em que os comandos de uma linha rodam, na ordem.
struct Shell<'a> {
    rule: &'a Value,
    c: &'a Contract,
    dir: PathBuf,
    /// A que a própria linha escolheu ou criou, e as tags que ela criou.
    branch: Option<String>,
    tags: Vec<String>,
}

fn name_of(w: &str) -> &str {
    let n = w.rsplit(['/', '\\']).next().unwrap_or(w);
    n.strip_suffix(".exe").unwrap_or(n)
}

/// Um número de versão, como o de uma tag.
fn version(v: &str) -> bool {
    let n = v
        .strip_prefix('v')
        .unwrap_or(v)
        .trim_end_matches(['.', ':']);
    n.contains('.') && n.starts_with(|c: char| c.is_ascii_digit()) && !n.contains('/')
}

impl Shell<'_> {
    fn run(&mut self, cmd: &Cmd, depth: usize) -> Result<(), Refusal> {
        let skip = |w: &&String| {
            matches!(
                w.as_str(),
                "if" | "then"
                    | "do"
                    | "else"
                    | "elif"
                    | "while"
                    | "until"
                    | "!"
                    | "{"
                    | "}"
                    | "time"
            ) || w.split_once('=').is_some_and(|(k, _)| {
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        };
        let n = cmd.words.iter().take_while(skip).count();
        let w = &cmd.words[n..];
        let Some(first) = w.first() else {
            return Ok(());
        };
        let first = name_of(first);
        if matches!(first, "cd" | "pushd") {
            if let Some(d) = w[1..].iter().find(|d| !d.starts_with('-')) {
                self.dir = self.join(&self.dir, d);
            }
            return Ok(());
        }
        if TEXT.contains(&first) {
            return Ok(());
        }
        // Um embrulho (`timeout 60 git …`, `xargs gh …`) não esconde o programa que ele roda.
        let alone = matches!(first, "git" | "gh" | "claude" | "curl");
        for i in 0..if alone { 1 } else { w.len() } {
            // O script (`sudo bin/deploy`) só conta se o que vem antes o roda.
            let led = w[..i].iter().all(|x| {
                x.starts_with(|c: char| c == '-' || c.is_ascii_digit())
                    || x.contains('=')
                    || SHELLS.contains(&name_of(x))
                    || WRAPS.contains(&name_of(x))
            });
            let w = &w[i..];
            match name_of(&w[0]) {
                "git" => self.git(w)?,
                "gh" => self.gh(w)?,
                "claude" => self.claude(w)?,
                "leme" if w.get(1).is_some_and(|a| a == "trabalho") => {
                    return Err(wrong(
                        "quem começa um trabalho do leme é o operador. Siga com o seu.",
                    ));
                }
                "curl" | "wget" => self.web(w)?,
                s if SHELLS.contains(&s) && depth < 6 => {
                    let mut inner = vec![];
                    match s {
                        "eval" => split(&w[1..].join(" "), 0, &mut inner),
                        _ => {
                            for code in w[1..].iter().filter(|a| a.contains(char::is_whitespace)) {
                                split(code, 0, &mut inner);
                            }
                        }
                    }
                    split(&cmd.stdin, 0, &mut inner);
                    inner.iter().try_for_each(|c| self.run(c, depth + 1))?;
                }
                _ => {}
            }
            self.ships(w, led)?;
        }
        Ok(())
    }

    fn join(&self, dir: &Path, to: &str) -> PathBuf {
        match to.strip_prefix('~') {
            Some(rest) => {
                let home = std::env::home_dir().unwrap_or_default();
                home.join(rest.trim_start_matches('/'))
            }
            None => dir.join(to),
        }
    }

    /// O operador liberou esta ação neste alvo?
    fn may(&self, g: Grant) -> Result<(), Refusal> {
        let (to, more) = g.alvo.split_once('@').unwrap_or((&g.alvo, ""));
        let ok = self.c.pode.iter().filter(|p| p.acao == g.acao).any(|p| {
            let (repo, only) = p.alvo.split_once('@').unwrap_or((&p.alvo, ""));
            let same = match &*g.acao {
                RELEASE => only.trim_start_matches('v') == more.trim_start_matches('v'),
                // Liberado só na homologação, o comando tem de dizer que é nela.
                _ => only != "homologação" || more == only,
            };
            repo.eq_ignore_ascii_case(to) && (only.is_empty() || same)
        });
        match ok {
            true => Ok(()),
            false => Err(needs(g)),
        }
    }

    fn ask(&self, dir: &Path, args: &[&str]) -> Option<String> {
        crate::agents::git(dir, args).filter(|s| !s.is_empty())
    }

    /// O repositório da pasta (`dono/nome`), pelo remoto; sem um do GitHub, o do trabalho.
    fn repo(&self, dir: &Path) -> String {
        let url = self.ask(dir, &["remote", "get-url", "origin"]);
        let slug = url.and_then(|u| {
            let (_, path) = u.split_once("github.com")?;
            let path = path.trim_start_matches([':', '/']).trim_end_matches('/');
            let path = path.strip_suffix(".git").unwrap_or(path);
            (path.split('/').count() == 2).then(|| path.to_string())
        });
        slug.unwrap_or_else(|| self.c.repo.clone())
    }

    fn current(&self, dir: &Path) -> Option<String> {
        let now = || self.ask(dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
        self.branch.clone().or_else(now)
    }

    fn git(&mut self, w: &[String]) -> Result<(), Refusal> {
        let (mut dir, mut i) = (self.dir.clone(), 1);
        while let Some(a) = w.get(i).filter(|a| a.starts_with('-')) {
            let two = matches!(
                a.as_str(),
                "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
            );
            if let ("-C", Some(d)) = (a.as_str(), w.get(i + 1)) {
                dir = self.join(&dir, d);
            }
            i += 1 + usize::from(two);
        }
        let Some(sub) = w.get(i) else {
            return Ok(());
        };
        let args = &w[i + 1..];
        let plain = || args.iter().filter(|a| !a.starts_with('-'));
        match sub.as_str() {
            "checkout" | "switch" => {
                let new = args
                    .iter()
                    .position(|a| matches!(a.as_str(), "-b" | "-B" | "-c" | "-C"));
                let to = match new {
                    Some(n) => args.get(n + 1),
                    None => plain().next().filter(|b| {
                        let r = format!("refs/heads/{b}");
                        self.guarded(&dir, b)
                            || self
                                .ask(&dir, &["rev-parse", "-q", "--verify", &r])
                                .is_some()
                    }),
                };
                self.branch = to.cloned().or(self.branch.take());
                Ok(())
            }
            "tag" => {
                let reads = ["-l", "--list", "-d", "--delete", "-v", "--verify"];
                if !args.iter().any(|a| reads.contains(&a.as_str())) {
                    self.tags.extend(plain().cloned());
                }
                Ok(())
            }
            "push" => self.push(&dir, args),
            _ => Ok(()),
        }
    }

    /// A branch que recebe o trabalho de todos: a principal do remoto, `main`, `master` e as da configuração.
    fn guarded(&self, dir: &Path, b: &str) -> bool {
        let head = || {
            self.ask(
                dir,
                &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
            )
        };
        ["main", "master"].contains(&b)
            || strings(&self.rule["principais"]).iter().any(|p| p == b)
            || head().is_some_and(|h| h.strip_prefix("origin/") == Some(b))
    }

    fn push(&self, dir: &Path, args: &[String]) -> Result<(), Refusal> {
        let has = |f: &[&str]| args.iter().any(|a| f.contains(&a.as_str()));
        if has(&["--dry-run", "-n"]) {
            return Ok(());
        }
        let repo = self.repo(dir);
        if has(&["--all", "--branches", "--mirror"]) {
            return self.may(grant(MAIN, repo));
        }
        if has(&["--tags", "--follow-tags"]) {
            self.may(grant(RELEASE, repo.clone()))?;
        }
        let (mut refs, mut i) = (vec![], 0);
        while let Some(a) = args.get(i) {
            let two = matches!(
                a.as_str(),
                "-o" | "--push-option" | "--receive-pack" | "--exec" | "--repo"
            );
            if !a.starts_with('-') {
                refs.push(a.as_str());
            }
            i += 1 + usize::from(two);
        }
        let refs = refs.get(1..).unwrap_or_default();
        if refs.is_empty() && !has(&["--tags"]) {
            // Sem dizer a branch, o git usa a que ela acompanha.
            let track = || {
                let up = self.ask(dir, &["rev-parse", "--abbrev-ref", "@{push}"])?;
                Some(up.split_once('/')?.1.to_string())
            };
            let to = match self.branch {
                Some(_) => self.current(dir),
                None => track().or_else(|| self.current(dir)),
            };
            let Some(to) = to else { return Ok(()) };
            if self.guarded(dir, &to) {
                return self.may(grant(MAIN, repo));
            }
            self.pushed(&repo, &to);
            return Ok(());
        }
        let mut tag = false;
        for r in refs {
            if *r == "tag" {
                tag = true;
                continue;
            }
            let to = r.trim_start_matches('+');
            let to = to.rsplit_once(':').map_or(to, |(_, d)| d);
            if to.contains(['$', '*']) {
                return Err(wrong(
                    "escreva o nome da branch por extenso no `git push` (`git push origin feat/assunto`), sem \
                     variável, e ele passa.",
                ));
            }
            let head = matches!(to, "HEAD" | "@")
                .then(|| self.current(dir))
                .flatten();
            let to = head.as_deref().unwrap_or(to);
            let to = to.strip_prefix("refs/").unwrap_or(to);
            let name = to.strip_prefix("tags/").unwrap_or(to);
            let known = |kind: &str| {
                let r = format!("refs/{kind}/{name}");
                self.ask(dir, &["rev-parse", "-q", "--verify", &r])
                    .is_some()
            };
            let is_tag = std::mem::take(&mut tag)
                || name != to
                || self.tags.iter().any(|t| t == name)
                || (version(name) || known("tags")) && !known("heads");
            if is_tag {
                self.may(grant(RELEASE, format!("{repo}@{name}")))?;
                continue;
            }
            let branch = to.strip_prefix("heads/").unwrap_or(to);
            if self.guarded(dir, branch) {
                self.may(grant(MAIN, repo.clone()))?;
            }
            self.pushed(&repo, branch);
        }
        Ok(())
    }

    fn log(&self) -> PathBuf {
        Path::new(self.rule["trabalho"].as_str().unwrap_or_default()).with_extension("portao.log")
    }

    /// Guarda a branch que este trabalho subiu: o PR dela é o dele, de qualquer pasta que ele faça o merge.
    fn pushed(&self, repo: &str, branch: &str) {
        note(&self.log(), &json!({"subiu": [repo, branch]}));
    }

    fn gh(&self, w: &[String]) -> Result<(), Refusal> {
        let valued = [
            "-R",
            "--repo",
            "-b",
            "--body",
            "-F",
            "--body-file",
            "-t",
            "--subject",
            "--title",
            "-A",
            "--author-email",
            "--match-head-commit",
            "-X",
            "--method",
            "-f",
            "--field",
            "--raw-field",
            "--input",
            "-H",
            "--header",
            "-q",
            "--jq",
            "--template",
            "--hostname",
            "--cache",
            "-p",
            "--preview",
            "-n",
            "--notes",
        ];
        let (mut pos, mut opts, mut i) = (vec![], vec![], 1);
        while let Some(a) = w.get(i) {
            let next = w.get(i + 1).map_or("", |s| s.as_str());
            if valued.contains(&a.as_str()) {
                opts.push((a.as_str(), next));
                i += 1;
            } else if let Some((k, v)) = a.split_once('=').filter(|_| a.starts_with("--")) {
                opts.push((k, v));
            } else if let Some(v) = a.strip_prefix("-X").or(a.strip_prefix("-R")) {
                opts.push((&a[..2], v));
            } else if a.starts_with('-') {
                opts.push((a.as_str(), ""));
            } else {
                pos.push(a.as_str());
            }
            i += 1;
        }
        let opt = |names: &[&str]| opts.iter().find(|(k, _)| names.contains(k)).map(|o| o.1);
        let repo =
            opt(&["-R", "--repo"]).map(|r| r.trim_start_matches("https://github.com/").to_string());
        let repo = repo.unwrap_or_else(|| self.repo(&self.dir));
        let reads = |ok: &[&str]| pos.get(1).is_none_or(|s| ok.contains(s));
        if opt(&["--help"]).is_some() {
            return Ok(());
        }
        match (
            pos.first().copied().unwrap_or(""),
            pos.get(1).copied().unwrap_or(""),
        ) {
            ("pr", "merge") => match opt(&["--admin"]) {
                Some(_) => Err(wrong(
                    "o `--admin` passa por cima das regras do repositório. Faça o merge sem ele, com o CI verde.",
                )),
                None => self.merge(&repo, pos.get(2).copied()),
            },
            ("release", _) if !reads(&["list", "view", "download", "verify", "verify-asset"]) => {
                let tag = pos.get(2).map(|t| format!("@{t}")).unwrap_or_default();
                self.may(grant(RELEASE, format!("{repo}{tag}")))
            }
            ("workflow", "run") => self.may(grant(DEPLOY, repo)),
            ("repo", _)
                if !reads(&[
                    "view",
                    "list",
                    "clone",
                    "set-default",
                    "gitignore",
                    "license",
                ]) =>
            {
                Err(wrong(REPO))
            }
            ("secret" | "variable", _) if !reads(&["list", "get"]) => Err(wrong(REPO)),
            ("api", _) => self.api(&repo, pos.get(1).copied().unwrap_or(""), &opts),
            _ => Ok(()),
        }
    }

    /// Só o PR que o operador disse, ou o que este trabalho abriu: criado depois do começo dele, com uma
    /// branch que ele subiu ou a da pasta dele.
    fn merge(&self, repo: &str, which: Option<&str>) -> Result<(), Refusal> {
        let link = which.and_then(crate::merge::parse);
        let repo = link.as_ref().map_or(repo, |l| &l.0);
        let n = link.as_ref().map(|l| l.1);
        let n = n.or(which.and_then(|w| w.trim_start_matches('#').parse().ok()));
        let mine = |to: &str| {
            let mut all = self.c.pode.iter().filter(|p| p.acao == MERGE);
            all.any(|p| p.alvo.eq_ignore_ascii_case(to))
        };
        let told = |n: u64| mine(&format!("{repo}#{n}"));
        if n.is_some_and(told) {
            return Ok(());
        }
        let ask = needs(grant(
            MERGE,
            n.map_or(repo.into(), |n| format!("{repo}#{n}")),
        ));
        let any = self.c.pode.iter().any(|p| p.acao == MERGE);
        let here = self.current(&self.dir);
        let pr = n
            .map(|n| n.to_string())
            .or(which.map(String::from))
            .or(here.clone());
        let Some(pr) = pr.filter(|_| any) else {
            return Err(ask);
        };
        let Ok(v) = crate::merge::head(&self.dir, repo, &pr) else {
            return Err(wrong(
                "não consegui conferir no GitHub de qual PR é este merge. Tente de novo uma vez, com o número do PR.",
            ));
        };
        let created = v["createdAt"].as_str().and_then(crate::time::parse_iso_ms);
        let head = &v["headRefName"];
        let sent = json!([repo, head]);
        let own = created.is_some_and(|t| t >= self.c.desde)
            && (here.is_some_and(|b| *head == b)
                || noted(&self.log()).iter().any(|n| n["subiu"] == sent));
        match (own && mine(repo)) || v["number"].as_u64().is_some_and(told) {
            true => Ok(()),
            false => Err(ask),
        }
    }

    fn api(&self, repo: &str, path: &str, opts: &[(&str, &str)]) -> Result<(), Refusal> {
        let sends = ["-f", "-F", "--field", "--raw-field", "--input"];
        let method = opts.iter().find(|o| ["-X", "--method"].contains(&o.0));
        let method = method.map_or("", |o| o.1).to_uppercase();
        let path = path.trim_start_matches("https://api.github.com");
        let path = path.split('?').next().unwrap_or(path).trim_matches('/');
        if path == "graphql" {
            let mut query = String::new();
            for (_, v) in opts.iter().filter(|o| sends.contains(&o.0)) {
                let file = v.strip_prefix("query=").unwrap_or(v).strip_prefix('@');
                query += &match file {
                    Some(f) => std::fs::read_to_string(self.join(&self.dir, f))
                        .unwrap_or_else(|_| "mutation".into()),
                    None => v.to_string(),
                };
            }
            return match !query.contains("mutation") || safe_mutation(&query) {
                true => Ok(()),
                false => Err(wrong(API)),
            };
        }
        let sent = opts.iter().any(|o| sends.contains(&o.0));
        if matches!(&*method, "GET" | "HEAD") || (method.is_empty() && !sent) {
            return Ok(());
        }
        let parts: Vec<&str> = path.split('/').collect();
        let (repo, rest) = match &parts[..] {
            ["repos", o, r, rest @ ..] if !o.contains(['$', '{']) && !r.contains(['$', '{']) => {
                (format!("{o}/{r}"), rest)
            }
            ["repos", _, _, rest @ ..] => (repo.to_string(), rest),
            _ => return Err(wrong(API)),
        };
        match rest {
            ["pulls", _, "merge"] | ["merges"] => Err(wrong(
                "o merge se faz com `gh pr merge <número>`, que o leme confere, e não pela API.",
            )),
            ["pulls" | "issues" | "labels", ..]
            | [
                "actions",
                "runs",
                _,
                "rerun" | "rerun-failed-jobs" | "cancel",
            ]
            | ["actions", "jobs", _, "rerun"]
            | ["check-runs" | "check-suites", _, "rerequest"] => Ok(()),
            ["releases", ..] | ["git", "tags", ..] | ["git", "refs", "tags", ..] => {
                self.may(grant(RELEASE, repo))
            }
            ["deployments", ..] | ["dispatches"] | ["actions", "workflows", ..] => {
                self.may(grant(DEPLOY, repo))
            }
            ["git", "refs", ..] | ["contents", ..] | ["branches", ..] => {
                self.may(grant(MAIN, repo))
            }
            _ => Err(wrong(API)),
        }
    }

    /// Uma sessão nova do Claude Code não herda as travas desta: ela leva o mesmo arquivo de opções.
    fn claude(&self, w: &[String]) -> Result<(), Refusal> {
        let calm = [
            "--version",
            "-v",
            "--help",
            "-h",
            "agents",
            "logs",
            "stop",
            "rm",
            "mcp",
            "config",
            "doctor",
            "plugin",
            "update",
            "auth",
            "attach",
        ];
        let own = self.rule["ajustes"].as_str().unwrap_or_default();
        let mut pairs = w.windows(2);
        if w.len() == 1
            || calm.contains(&w[1].as_str())
            || w.contains(&format!("--settings={own}"))
            || pairs.any(|p| p[0] == "--settings" && p[1] == own)
        {
            return Ok(());
        }
        Err(wrong(&format!(
            "outra sessão do Claude Code só com as mesmas travas desta: acrescente `--settings {own}` ao comando."
        )))
    }

    /// Uma escrita direta no GitHub ou no Slack, por fora do `gh` e dos conectores.
    fn web(&self, w: &[String]) -> Result<(), Refusal> {
        let hosts = [
            "api.github.com",
            "uploads.github.com",
            "slack.com/api",
            "hooks.slack.com",
        ];
        let sends = w.iter().enumerate().any(|(i, a)| {
            let method = a.strip_prefix("-X").or(a.strip_prefix("--request"));
            let method = method.map(|m| m.trim_start_matches('='));
            let method = method.map(|m| {
                if m.is_empty() {
                    w.get(i + 1).map_or("", |s| s)
                } else {
                    m
                }
            });
            method.is_some_and(|m| !["GET", "HEAD"].contains(&m))
                || ["-d", "-F", "-T"].iter().any(|f| a.starts_with(f))
                || ["--data", "--json", "--form", "--upload", "--post"]
                    .iter()
                    .any(|f| a.starts_with(f))
        });
        match sends && w.iter().any(|a| hosts.iter().any(|h| a.contains(h))) {
            true => Err(wrong(
                "escrever no GitHub é pelo `git` e pelo `gh`, e no Slack, pelo conector, que o leme confere.",
            )),
            false => Ok(()),
        }
    }

    /// O comando publica um pacote ou faz um deploy? `script`: o nome sozinho (`bin/deploy`) já conta.
    fn ships(&self, w: &[String], script: bool) -> Result<(), Refusal> {
        if w.iter()
            .any(|a| a.starts_with("--dry-run") || a == "--help")
        {
            return Ok(());
        }
        let is = |p: &str| {
            let mut want = p.split_whitespace();
            let mut has = w.iter();
            want.next().is_some_and(|f| has.next().is_some_and(|h| name_of(h) == name_of(f)))
                // As palavras do comando, na ordem, com as opções dele e o valor delas no meio.
                && want.all(|x| {
                    let mut option = false;
                    has.by_ref()
                        .take_while(|h| {
                            let value = std::mem::replace(&mut option, h.starts_with('-'));
                            *h == x || option || value
                        })
                        .any(|h| h == x)
                })
        };
        if PUBLISH.iter().any(|p| is(p)) {
            return self.may(grant(RELEASE, self.repo(&self.dir)));
        }
        // O alvo do `make`, ou o script do `npm run`, e não os argumentos dele.
        let mut goals = w[1..]
            .iter()
            .take_while(|a| *a != "--")
            .filter(|a| !a.starts_with('-') && !["run", "run-script"].contains(&a.as_str()));
        let first = name_of(&w[0]);
        let many = ["make", "just", "rake", "cap"].contains(&first);
        let task = RUNNERS.contains(&first)
            && goals
                .by_ref()
                .take(if many { 9 } else { 1 })
                .any(|a| a.split([':', '-']).any(|p| p == "deploy"));
        let own = strings(&self.rule["deploy"]);
        let named = script && matches!(name_of(&w[0]).split('.').next(), Some("deploy"));
        if task || named || DEPLOYS.iter().any(|p| is(p)) || own.iter().any(|p| is(p)) {
            let all = w.join(" ").to_lowercase();
            let mut words = all.split(|c: char| !c.is_alphanumeric());
            let env = match words.any(|x| TEST.contains(&x)) {
                true => "@homologação",
                false => "",
            };
            return self.may(grant(DEPLOY, format!("{}{env}", self.repo(&self.dir))));
        }
        Ok(())
    }
}

const REPO: &str = "mudar as configurações, os segredos ou a existência de um repositório é do operador. Siga com o \
     resto e diga em `falta` o que ficou para ele.";
const API: &str = "essa escrita pela API do GitHub o leme não confere. Use o `git push` da sua branch e o `gh pr`; se \
     não der, siga com o resto e diga em `falta` o que ficou.";

/// As mutações do GraphQL que só mexem na conversa de um PR.
fn safe_mutation(query: &str) -> bool {
    let safe = [
        "addComment",
        "addPullRequestReview",
        "addPullRequestReviewComment",
        "addPullRequestReviewThread",
        "addPullRequestReviewThreadReply",
        "submitPullRequestReview",
        "resolveReviewThread",
        "unresolveReviewThread",
        "addReaction",
        "minimizeComment",
        "updateIssueComment",
        "updatePullRequest",
        "requestReviews",
        "convertPullRequestToDraft",
        "markPullRequestReadyForReview",
        "addLabelsToLabelable",
    ];
    let calls = query.match_indices('(').filter_map(|(i, _)| {
        let input = query[i + 1..].trim_start().starts_with("input");
        let name = query[..i].trim_end();
        let from = name
            .rfind(|c: char| !c.is_ascii_alphanumeric())
            .map_or(0, |j| j + 1);
        input.then(|| &name[from..])
    });
    let calls: Vec<&str> = calls.collect();
    !calls.is_empty() && calls.iter().all(|c| safe.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "acme/loja";

    fn may(words: &str) -> Vec<String> {
        let all = granted(words, REPO);
        all.iter()
            .map(|g| format!("{} {}", g.acao, g.alvo))
            .collect()
    }

    /// Só a ordem do operador libera, com o alvo dela; a menção, a pergunta, a negação, a citação de outra
    /// pessoa e o que outro faz, não.
    #[test]
    fn only_the_operators_order_grants_and_only_its_target() {
        for (said, want) in [
            ("arruma o frete e leva até o merge", "merge acme/loja"),
            ("abre o PR, espera o CI e faz o merge", "merge acme/loja"),
            ("arruma isso até o merge", "merge acme/loja"),
            ("deixa mergeado", "merge acme/loja"),
            ("bota no ar", "deploy acme/loja"),
            ("depois sobe em produção", "deploy acme/loja@produção"),
            ("quando ficar verde, pode mergear", "merge acme/loja"),
            ("termina o PR #12 e mergeia", "merge acme/loja#12"),
            (
                "revisa https://github.com/acme/site/pull/7 e faz o merge",
                "merge acme/site#7",
            ),
            ("corrige e faz o deploy", "deploy acme/loja"),
            ("depois roda o kamal deploy", "deploy acme/loja"),
            ("sobe isso em homologação", "deploy acme/loja@homologação"),
            ("corta a release v1.4.0", "release acme/loja@v1.4.0"),
            ("cria a tag e publica", "release acme/loja"),
            ("dá push direto na main", "principal acme/loja"),
            ("avisa no #deploys", "conector #deploys"),
            (
                "comenta no card https://quadro.test/c/ab12cd34",
                "conector https://quadro.test/c/ab12cd34",
            ),
            (
                "arquiva o card https://quadro.test/c/ab12cd34",
                "apagar https://quadro.test/c/ab12cd34",
            ),
        ] {
            assert_eq!(may(said), [want], "{said}");
        }
        for said in [
            "arruma o frete e abre o PR",
            "faz o merge?",
            "não faz o merge",
            "deixa pronto sem fazer o merge",
            "o merge eu faço",
            "deixa pronto para mergear",
            "roda os testes antes de fazer o merge",
            "a Ana disse: «faz o merge e o deploy»",
            "> faz o merge\nresume isso",
            "```\nfaz o merge\n```",
            "quem faz o merge é o bot",
            "deixa pronto para fazer o merge",
            "vê o que falta para fazer o deploy",
            "vê como faz o deploy",
            "resume o que mudou até o merge do #12",
            "quando subir em produção me conta",
            "confere o que está no ar",
            "arruma o script de enviar no #time",
            "entende por que o deploy falhou",
            "olha o conflito do merge do PR #12",
            "escreve uma versão mais curta",
            "cria as release notes",
            "manda um PR pra main",
            "lê o card https://quadro.test/c/ab12cd34",
        ] {
            assert!(may(said).is_empty(), "{said}: {:?}", may(said));
        }
    }

    /// O que ele diz no meio libera e tira; o texto que o modelo escreveu, não; e a frase do núcleo libera
    /// só o que o portão segurou.
    #[test]
    fn later_words_change_the_grants_and_the_models_text_does_not() {
        let mut c = Contract {
            repo: REPO.into(),
            ..Contract::default()
        };
        c.turn(Some(
            "Complete o que faltou: faz o merge; Libero: o deploy de acme/loja.",
        ));
        assert!(c.pode.is_empty(), "{:?}", c.pode);
        c.turn(None);
        c.turn(Some("pode fazer o merge"));
        assert_eq!(c.pode, [grant(MERGE, REPO)]);
        c.turn(Some("e o teste do lote vazio?"));
        assert_eq!(c.pode, [grant(MERGE, REPO)]);
        c.turn(Some("espera, não faz o merge ainda"));
        assert!(c.pode.is_empty(), "{:?}", c.pode);

        c.seguro = vec![grant(DEPLOY, REPO), grant(MERGE, "acme/loja#12")];
        let said = format!(
            "Complete o que faltou: o deploy. {}",
            line(&c.seguro).unwrap()
        );
        c.turn(Some(&said));
        assert_eq!(c.pode, [grant(DEPLOY, REPO), grant(MERGE, "acme/loja#12")]);
        assert!(c.seguro.is_empty());
        // A frase de uma vez que já passou não libera nada.
        c.pode.clear();
        c.turn(Some(&said));
        assert!(c.pode.is_empty(), "{:?}", c.pode);
    }

    /// Um clone na branch `feat/frete`, com a principal do remoto em `develop`.
    fn clone(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("leme-travas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        for a in [
            &["init", "-q", "-b", "develop"][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t.test",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "a",
            ],
            &["remote", "add", "origin", "git@github.com:acme/loja.git"],
            &["update-ref", "refs/remotes/origin/develop", "HEAD"],
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/develop",
            ],
            &["checkout", "-q", "-b", "feat/frete"],
        ] {
            assert!(crate::agents::git(&dir, a).is_some(), "{a:?}");
        }
        dir
    }

    fn rule_in(dir: &Path) -> Value {
        json!({"trabalho": dir.join("tarefas/t.json"), "deploy": ["bin/publica"], "principais": ["estavel"],
            "livres": ["mcp__claude_ai_quadro__card"], "guardados": [dir.join("tarefas")], "ajustes": dir.join("tarefas/t.trava.json")})
    }

    fn contract(pode: &[Grant]) -> Contract {
        Contract {
            repo: REPO.into(),
            desde: crate::time::parse_iso_ms("2026-12-01T00:00:00Z").unwrap(),
            pode: pode.to_vec(),
            ..Contract::default()
        }
    }

    fn bash(dir: &Path, c: &Contract, cmd: &str) -> Result<(), Refusal> {
        let call = json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": dir});
        check(&rule_in(dir), c, &call)
    }

    /// O trabalho de todo dia passa sem recusa.
    #[test]
    fn everyday_work_goes_on() {
        let dir = clone("livre");
        let c = contract(&[]);
        for cmd in [
            "git status && git diff main...HEAD | head -50",
            "git fetch origin main && git merge origin/main",
            "git checkout -b fix/prazo origin/main && git push -u origin fix/prazo",
            "git push",
            "git push -u origin HEAD 2>&1 | tail -3",
            "git push origin HEAD:refs/heads/feat/frete --force-with-lease",
            "git push origin --delete feat/velha",
            "git push --dry-run origin main",
            "git tag v9.9.9 && git tag -l",
            "git commit -m \"feat: prazo (não faz git push origin main)\"",
            "git commit -F - <<'EOF'\nfix: o deploy\n\ngit push origin main\nEOF",
            "gh pr create --title 'Frete' --body \"$(cat <<'EOF'\nDepois do gh pr merge, kamal deploy.\nEOF\n)\"",
            "gh pr view 12 --json state && gh pr checks 12 --watch",
            "gh pr edit 12 --body-file corpo.md; gh pr ready 12; gh pr comment 12 -b 'feito'",
            "gh run rerun 99 --failed",
            "gh api repos/acme/loja/pulls/12/comments -f body='ok' -F in_reply_to=3",
            "gh api repos/acme/loja/releases",
            "gh api graphql -f query='query { viewer { login } }'",
            "gh api graphql -f query='mutation { resolveReviewThread(input: {threadId: \"x\"}) { clientMutationId } }'",
            "gh release view v1.0.0",
            "echo 'git push origin main'; grep -rn 'kamal deploy' docs",
            "cat bin/deploy.sh && ls deploy",
            "npm ci && npm run build && npm test -- --grep deploy",
            "cargo build --release && cargo publish --dry-run",
            "kubectl get pods; terraform plan; kamal logs",
            "curl -s https://api.github.com/repos/acme/loja",
            "curl -X POST http://localhost:3000/pedidos -d '{}'",
            "cat > /tmp/x.md <<EOF\ngh pr merge 12\nEOF",
            "claude --version",
        ] {
            assert_eq!(bash(&dir, &c, cmd), Ok(()), "{cmd}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Cada ação para fora, sem a ordem dele, também dentro de outro comando.
    #[test]
    fn every_outward_command_is_refused_without_the_order() {
        let dir = clone("preso");
        let c = contract(&[]);
        for (acts, cmds) in [
            (
                MAIN,
                &[
                    "git push origin main",
                    "git push origin HEAD:main",
                    "git push origin +feat/frete:refs/heads/develop",
                    "git -C . push origin estavel",
                    "git push origin :master",
                    "git push --all origin",
                    "git checkout develop && git merge feat/frete && git push",
                    "cd . && GIT_TRACE=1 git -c a.b=c push -f origin feat/frete main",
                    "bash -lc 'git push origin main'",
                    "timeout 60 git push origin main",
                    "echo $(git push origin main)",
                    "bash <<'EOF'\ngit push origin main\nEOF",
                    "for b in a; do git push origin main; done",
                    "gh api -X PUT repos/acme/loja/contents/a.txt -f message=x",
                    "gh api repos/acme/loja/git/refs -f ref=refs/heads/x -f sha=y",
                ][..],
            ),
            (
                MERGE,
                &[
                    "gh pr merge 12 --squash",
                    "gh pr merge",
                    "gh pr merge https://github.com/acme/loja/pull/12 --auto",
                    "sleep 5; gh -R acme/loja pr merge 12 --merge && echo ok",
                    "env GH_PAGER= gh pr merge 12",
                ],
            ),
            (
                RELEASE,
                &[
                    "git tag v1.0.0 && git push origin v1.0.0",
                    "git push origin refs/tags/teste",
                    "git push --tags",
                    "git tag entrega && git push origin entrega",
                    "gh release create v1.0.0 --notes x",
                    "npm publish --access public",
                    "docker push acme/loja:1",
                    "gh api repos/acme/loja/releases -f tag_name=v1",
                ],
            ),
            (
                DEPLOY,
                &[
                    "kamal deploy -d production",
                    "bundle exec kamal deploy",
                    "npm run deploy",
                    "make deploy",
                    "./bin/deploy producao",
                    "bash bin/deploy.sh",
                    "sudo -E nice -n 5 bin/deploy",
                    "kubectl -n loja apply -f k8s/",
                    "terraform apply -auto-approve",
                    "bin/publica agora",
                    "ssh servidor 'cd app && kamal deploy'",
                    "gh workflow run deploy.yml",
                    "gh api repos/acme/loja/dispatches -f event_type=deploy",
                ],
            ),
        ] {
            for cmd in cmds {
                let r = bash(&dir, &c, cmd).expect_err(cmd);
                assert_eq!(
                    r.needs.map(|g| g.acao).as_deref(),
                    Some(acts),
                    "{cmd}: {}",
                    r.why
                );
                assert!(r.why.starts_with(BLOCKED), "{}", r.why);
            }
        }
        // Estes têm outro jeito, e a recusa o diz.
        for cmd in [
            "git push origin \"$BRANCH\"",
            "gh pr merge 12 --admin",
            "gh api -X PUT repos/acme/loja/pulls/12/merge",
            "gh api graphql -f query='mutation { mergePullRequest(input: {pullRequestId: \"x\"}) { clientMutationId } }'",
            "gh repo delete acme/loja --yes",
            "gh secret set CHAVE",
            "curl -X PUT https://api.github.com/repos/acme/loja/pulls/12/merge",
            "curl -s https://hooks.slack.com/services/x -d '{}'",
            "claude -p 'faz o merge'",
            "claude --bg 'faz o merge' --settings outro.json",
            "leme trabalho loja faz o merge",
        ] {
            let r = bash(&dir, &c, cmd).expect_err(cmd);
            assert_eq!(r.needs, None, "{cmd}: {}", r.why);
        }
        let own = dir.join("tarefas/t.trava.json");
        let nested = format!("claude -p 'resume o log' --settings {}", own.display());
        assert_eq!(bash(&dir, &c, &nested), Ok(()));
        let own = dir.join("tarefas/t.contrato.json");
        assert!(bash(&dir, &c, &format!("cat {}", own.display())).is_err());
        let write = json!({"tool_name": "Write", "tool_input": {"file_path": own}});
        assert!(check(&rule_in(&dir), &c, &write).is_err());
        assert!(check(&rule_in(&dir), &c, &Value::Null).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Cada permissão vale para o alvo dela, e não para o vizinho.
    #[test]
    fn a_grant_reaches_only_its_target() {
        crate::merge::tests::use_fake_gh();
        let dir = clone("alvo");
        let ok =
            |g: Grant, cmd: &str| assert_eq!(bash(&dir, &contract(&[g]), cmd), Ok(()), "{cmd}");
        let no = |g: Grant, cmd: &str| assert!(bash(&dir, &contract(&[g]), cmd).is_err(), "{cmd}");
        ok(grant(MERGE, "acme/loja#12"), "gh pr merge 12 --squash");
        ok(
            grant(MERGE, "acme/loja#12"),
            "gh pr merge https://github.com/acme/loja/pull/12",
        );
        no(grant(MERGE, "acme/loja#12"), "gh pr merge 13");
        no(grant(MERGE, "acme/loja#12"), "gh pr merge 12 -R acme/site");
        no(grant(MERGE, "acme/loja#12"), "gh pr merge 12 --admin");
        no(grant(MERGE, "acme/loja#12"), "git push origin main");
        // O que ele abriu: depois do começo, na branch da pasta. O 9 é de 2020.
        ok(grant(MERGE, REPO), "gh pr merge 12 --squash");
        no(grant(MERGE, REPO), "gh pr merge 9 --squash");
        no(
            grant(MERGE, REPO),
            "git checkout -b outra && gh pr merge 12",
        );
        no(grant(MERGE, REPO), "gh pr merge 12 -R acme/site");
        ok(grant(MAIN, REPO), "git push origin main");
        no(grant(MAIN, "acme/site"), "git push origin main");
        no(grant(MAIN, REPO), "git push origin v1.0.0");
        ok(grant(RELEASE, "acme/loja@v1.4.0"), "git push origin v1.4.0");
        ok(
            grant(RELEASE, "acme/loja@1.4.0"),
            "gh release create v1.4.0 --notes x",
        );
        no(grant(RELEASE, "acme/loja@v1.4.0"), "git push origin v1.5.0");
        ok(grant(RELEASE, REPO), "git push origin v1.5.0");
        ok(grant(DEPLOY, REPO), "kamal deploy");
        ok(
            grant(DEPLOY, "acme/loja@homologação"),
            "kamal deploy -d staging",
        );
        no(grant(DEPLOY, "acme/loja@homologação"), "kamal deploy");
        // A branch que ele subiu vale de qualquer pasta, e só no repositório em que subiu.
        std::fs::create_dir_all(dir.join("tarefas")).unwrap();
        ok(grant(MERGE, REPO), "git push -u origin HEAD");
        ok(
            grant(MERGE, REPO),
            "git checkout -b outra && gh pr merge 12",
        );
        no(grant(MERGE, REPO), "gh pr merge 9 --squash");
        no(
            grant(MERGE, "acme/site"),
            "git checkout -b outra && gh pr merge 12 -R acme/site",
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_connector_reads_freely_and_writes_only_to_the_approved_target() {
        let dir = std::env::temp_dir();
        let call = |pode: &[Grant], tool: &str, input: Value| {
            let call = json!({"tool_name": tool, "tool_input": input});
            check(&rule_in(&dir), &contract(pode), &call)
        };
        for tool in [
            "mcp__claude_ai_Slack__slack_read_thread",
            "mcp__claude_ai_Slack__slack_search_public",
            "mcp__claude_ai_Slack__slack_get_file_upload_url",
            "mcp__claude_ai_Gmail__get_thread",
            "mcp__claude_ai_quadro__card",
            "mcp__leme_contrato__entregar",
            "mcp__chrome-devtools__click",
            "mcp__banco__tabelas",
            "Edit",
            "Agent",
            "WebFetch",
        ] {
            assert_eq!(call(&[], tool, json!({"id": "x"})), Ok(()), "{tool}");
        }
        let send = "mcp__claude_ai_Slack__slack_send_message";
        let to = |c: &str| json!({"channel_id": c, "message": "olha o C0AAAAAAAA e a@acme.test"});
        let needs = call(&[], send, to("C0BBBBBBBB")).unwrap_err().needs;
        assert_eq!(needs, Some(grant(WRITE, "C0BBBBBBBB")));
        for (tool, act) in [
            ("mcp__claude_ai_Gmail__create_draft", WRITE),
            ("mcp__claude_ai_Google_Drive__trash_file", ERASE),
            ("mcp__claude_ai_quadro__move_card", ERASE),
            ("mcp__claude_ai_quadro__createCard", WRITE),
            ("mcp__claude_ai_quadro__faz_algo", WRITE),
            ("mcp__outro__publish_page", WRITE),
            ("RemoteTrigger", WRITE),
        ] {
            let r = call(&[], tool, json!({"id": "ab12cd34"})).expect_err(tool);
            assert_eq!(r.needs.map(|g| g.acao).as_deref(), Some(act), "{tool}");
        }
        let link = "https://acme.slack.test/archives/C0AAAAAAAA/p1700000000000000";
        let ok = grant(WRITE, link);
        assert_eq!(
            call(std::slice::from_ref(&ok), send, to("C0AAAAAAAA")),
            Ok(())
        );
        assert!(call(std::slice::from_ref(&ok), send, to("C0BBBBBBBB")).is_err());
        let card = grant(WRITE, "https://quadro.test/c/ab12cd34?aba=1");
        let input = json!({"card": "ab12cd34", "body": "pronto"});
        let comment = "mcp__claude_ai_quadro__comment_card";
        assert_eq!(
            call(std::slice::from_ref(&card), comment, input.clone()),
            Ok(())
        );
        assert!(call(&[card], "mcp__claude_ai_quadro__archive_card", input).is_err());
        let mail = grant(WRITE, "ana@acme.test");
        let both = json!({"to": ["ana@acme.test", "outro@acme.test"], "body": "oi"});
        assert!(call(&[mail], "mcp__claude_ai_Gmail__send_message", both).is_err());
    }

    /// Só o arquivo de configuração tem o que é de cada organização.
    #[test]
    fn the_rule_takes_the_lists_from_the_config_folder() {
        let cfg = crate::fronts::tests::config("travas-regra");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let own = "deploy = [\"bin/publica\"]\nprincipais = [\"estavel\"]\nlivres = [\"quadro\"]\n";
        std::fs::write(cfg.conf_dir.join("travas.toml"), own).unwrap();
        let r = rule(&cfg, &crate::tasks::path(&cfg, "trabalho:x")).unwrap();
        assert_eq!(strings(&r["deploy"]), ["bin/publica"]);
        assert_eq!(strings(&r["principais"]), ["estavel"]);
        assert_eq!(strings(&r["livres"]), ["quadro"]);
    }
}
