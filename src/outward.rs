//! As travas de um trabalho em segundo plano: o que sai para outras pessoas ou é difícil de desfazer
//! (merge, merge com bypass, branch principal, release ou tag, deploy, escrita por conector) só roda se o
//! operador o pediu para este trabalho. Quem decide é o portão (`leme portao`), a cada chamada, também a dos
//! subagentes.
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
/// O merge que passa por cima das regras do repositório (`gh pr merge --admin`). Quem o libera libera o merge.
const BYPASS: &str = "bypass";
/// Commit, push, PR, comentário e escrita pelo `gh`, no trabalho que só investiga (`Contract::investiga`).
const PUBLISH_WORK: &str = "publicar";
/// Um comando que o leme não sabe conferir: o operador libera aquele, escrito igual, uma vez.
const COMMAND: &str = "comando";
/// Acima disso ele não confere o comando num clique.
const LONG: usize = 1_000;

/// O que o operador liberou para um trabalho: a ação e o alvo dela. No merge, `dono/repo#12` é aquele PR, e
/// `dono/repo`, só o que o trabalho abrir. Depois de um `@`, o ambiente do deploy ou a versão da release.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub acao: String,
    pub alvo: String,
    /// No bypass, o que ele pula («sem a aprovação obrigatória»), só para o operador ler; no comando, o
    /// repositório em que ele roda, que faz parte do que foi liberado.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mais: String,
}

fn grant(acao: &str, alvo: impl Into<String>) -> Grant {
    Grant {
        acao: acao.into(),
        alvo: alvo.into(),
        mais: String::new(),
    }
}

/// A liberação de um já vale para o outro. O que o bypass pula muda com o PR e não conta.
fn same(a: &Grant, b: &Grant) -> bool {
    a.acao == b.acao && a.alvo == b.alvo && (a.acao != COMMAND || a.mais == b.mais)
}

/// Merge, com ou sem bypass.
pub fn merges(g: &Grant) -> bool {
    g.acao == MERGE || g.acao == BYPASS
}

impl Grant {
    fn text(&self) -> String {
        let (to, more) = match self.alvo.split_once('@') {
            Some((to, more)) if [DEPLOY, RELEASE].contains(&&*self.acao) => (to, more),
            _ => (&*self.alvo, ""),
        };
        let skips = match self.mais.is_empty() {
            true => String::new(),
            false => format!(" ({})", self.mais),
        };
        match (&*self.acao, more) {
            (BYPASS, _) if to.contains('#') => format!("o merge com bypass de {to}{skips}"),
            (BYPASS, _) => format!("o merge com bypass do PR que ele abrir em {to}{skips}"),
            (COMMAND, _) => {
                // Sem repositório no comando, o botão não diz lugar nenhum: ele aprova o que lê.
                let at = match self.mais.is_empty() {
                    true => String::new(),
                    false => format!(", em {},", self.mais),
                };
                let erases = if erases(to) { " que apaga" } else { "" };
                format!("rodar uma vez{at} o comando{erases} `{to}`")
            }
            (MERGE, _) if to.contains('#') => format!("o merge de {to}"),
            (MERGE, _) => format!("o merge do PR que ele abrir em {to}"),
            (MAIN, _) => format!("a escrita na branch principal de {to}"),
            (RELEASE, "") => format!("a release ou a tag em {to}"),
            (RELEASE, v) => format!("a release {v} em {to}"),
            (DEPLOY, "") => format!("o deploy de {to}"),
            (DEPLOY, e) => format!("o deploy de {to} em {e}"),
            (ERASE, _) => format!("apagar, mover ou arquivar em {to}"),
            (PUBLISH_WORK, _) => format!("commit, push, PR ou comentário em {to}"),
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
    match held {
        [] => None,
        [g] if g.acao == BYPASS => Some(format!("Fazer {}", g.text())),
        _ => Some(format!("Libero: {}.", list(held))),
    }
}

/// O botão do trabalho que terminou diz o que o clique faz quando ele libera um bypass ou um comando; no resto,
/// é o «Pedir o que falta».
pub fn button(held: &[Grant]) -> Option<String> {
    let says = |g: &Grant| g.acao == BYPASS || g.acao == COMMAND;
    line(held).filter(|_| held.iter().any(says))
}

/// Uma frase de [`line`]. Um parágrafo assim nunca se lê como ordem dele; o que ele escreve parecido, sim.
fn core(p: &str) -> bool {
    let bypass = p
        .strip_prefix("Fazer o merge com bypass ")
        .is_some_and(|r| {
            let (what, tail) = r.trim_end().split_once(" (").unwrap_or((r.trim_end(), ""));
            let words = what.split(' ').count();
            let pr =
                words == 2 && what.starts_with("de ") && what.contains('/') && what.contains('#');
            let own = words == 7 && what.starts_with("do PR que ele abrir em ");
            (pr || own) && (tail.is_empty() || tail.ends_with(')'))
        });
    bypass || p.starts_with("Libero: ")
}

/// O pedido de bypass no cartão de merge da conversa principal, que ainda pede o nome do PR digitado: vale
/// qualquer jeito de dizer, menos negado, perguntado ou citado.
pub fn wants_bypass(words: &str) -> bool {
    let mut said = false;
    for (l, whose) in own_words(words) {
        for (s, asks) in sentences(&l) {
            let w = bypass_words(self::words(&s, ""));
            if !w.iter().any(|x| x == "bypass" || x == SKIP) {
                continue;
            }
            if w.iter()
                .any(|x| one(DOUBT, x) || one(STOP, x) || one(SAID, x))
            {
                return false;
            }
            said |= !asks && whose == Whose::His;
        }
    }
    said
}

// ── O que o operador pediu ──────────────────────────────────────────────────────────────────────────────
//
// «Faz o deploy» é uma ordem e também uma descrição («o CI faz o deploy»), e nenhuma regra separa as duas sempre.
// Então só estas frases liberam, inteiras, e o resto não se interpreta: custa um clique no fim. Mensagem, card,
// release e tag nunca saem do texto dele, só do clique.

/// `w` está na lista (as palavras dela separadas por espaço)?
fn one(list: &str, w: &str) -> bool {
    !w.is_empty() && list.split(' ').any(|x| x == w)
}

const PROD: &str = "produção producao prod prd production";
const TEST: &str = "homologação homologacao homolog hml staging stg tst qa";
/// Com uma destas na frase, ela não libera nada.
const DOUBT: &str = "não nao n nem nunca sem se quando caso enquanto só so antes mas eu mim meu minha comigo menos ainda";
/// Estas só tiram o que havia: «esquece o frete e faz o merge» continua uma ordem.
const STOP: &str = "segura segure cancela cancele esquece tira tire nada evita evite";
/// Como a frase cita cada ação: pelo nome, que basta para tirar, ou por uma palavra que também diz outra coisa, e só
/// tira com dúvida.
const NAMES: &[(&str, &str, &str)] = &[
    (
        MERGE,
        "merge mergeia mergeie mergeio mergear mescla mescle mesclar",
        "",
    ),
    (
        DEPLOY,
        "deploy deploya deploye deployar",
        "sobe suba subir ar",
    ),
    (RELEASE, "", "release tag publica publique publicar"),
    (MAIN, "", "main master principal"),
    (
        WRITE,
        "",
        "mensagem avisa avise card comenta comente posta poste",
    ),
];
/// Quem conta o que outra pessoa disse.
const SAID: &str = "pediu pediram pede disse disseram diz dizem falou falaram escreveu escreveram comentou respondeu \
     sugeriu mandou avisou segundo";

/// De quem é uma linha: do operador; talvez dele, depois de dois-pontos ou de algo colado; ou, talvez, de outra pessoa.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    His,
    After,
    Told,
}

/// As linhas sem o que está entre aspas ou crases, num bloco de código ou depois de `>`. Depois de «a Ana disse:», ou
/// de uma linha que acaba em dois-pontos, o parágrafo pode ser de outra pessoa ou só descrever, e do resto da mensagem
/// ninguém sabe onde a colagem acaba.
fn own_words(text: &str) -> Vec<(String, Whose)> {
    let (mut out, mut pasted) = (vec![], false);
    let whose = |told: bool, pasted: bool| match (told, pasted) {
        (true, _) => Whose::Told,
        (_, true) => Whose::After,
        _ => Whose::His,
    };
    // `next`: o parágrafo que vem ainda não começou.
    let (mut code, mut until, mut told, mut next) = (false, None, false, false);
    for l in text.lines() {
        if l.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if l.trim().is_empty() {
            told = next;
            continue;
        }
        if code || l.trim_start().starts_with('>') {
            continue;
        }
        next = false;
        let mut before = ' ';
        let mut line = String::new();
        let mut it = l.chars().peekable();
        while let Some(c) = it.next() {
            match (until, c) {
                (Some(u), c) if c == u => until = None,
                (Some(_), _) => {}
                (None, '«') => until = Some('»'),
                (None, '“') => until = Some('”'),
                (None, '‘') => until = Some('’'),
                (None, '"' | '`') => until = Some(c),
                (None, '\'') if !before.is_alphanumeric() => until = Some(c),
                (None, ':') if it.peek().is_none_or(|n| n.is_whitespace()) => {
                    let from = line.rfind(['.', '!', '?']).map_or(0, |i| i + 1);
                    let said = line[from..].to_lowercase();
                    let mut said = said.split(|c: char| !c.is_alphanumeric());
                    line.push(c);
                    pasted = true;
                    if said.any(|w| one(SAID, w)) {
                        out.push((std::mem::take(&mut line), whose(told, pasted)));
                        told = true;
                    }
                }
                _ => line.push(c),
            }
            before = c;
        }
        // A aspa simples não passa da linha: pode ser só um apóstrofo.
        until = until.filter(|u| *u != '\'');
        let heads = l.trim_end_matches(['*', '_', ' ']).ends_with(':');
        out.push((line, whose(told, pasted)));
        if heads {
            (told, next, pasted) = (true, true, true);
        }
    }
    out
}

/// O que ele mesmo escreveu: sem o que está entre aspas, citado ou depois de «a Ana disse:» (`own_words`).
pub fn own_text(text: &str) -> String {
    let own = own_words(text)
        .into_iter()
        .filter(|(_, w)| *w != Whose::Told);
    own.map(|(l, _)| l).collect::<Vec<_>>().join("\n")
}

/// O trecho está numa pergunta: «dá pra arrumar o frete?» não manda arrumar.
pub fn asked_about(text: &str, quote: &str) -> bool {
    use crate::order::quotes;
    sentences(text)
        .into_iter()
        .any(|(s, asks)| asks && (quotes(&s, quote) || quotes(quote, &s)))
}

/// As perguntas em que o trecho está são todas um pedido educado: «consegue olhar…?», «dá para medir…?». «Dá para
/// saber se…?» e «vale a pena…?» continuam pergunta.
pub fn asks_politely(text: &str, quote: &str) -> bool {
    use crate::order::quotes;
    const BEFORE: [&str; 9] = ["e", "então", "aí", "ai", "oi", "ei", "leme", "você", "vc"];
    const OPEN: [&[&str]; 6] = [
        &["consegue"],
        &["pode"],
        &["poderia"],
        &["dá", "para"],
        &["dá", "pra"],
        &["tem", "como"],
    ];
    let polite = |s: &str| {
        let low = s.to_lowercase();
        let said: Vec<&str> = low
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .skip_while(|w| BEFORE.contains(w))
            .collect();
        // «será que dá para…», «será que consegue…»: conta o que vem depois.
        let said = said.strip_prefix(&["será", "que"][..]).unwrap_or(&said);
        OPEN.iter().any(|o| {
            said.strip_prefix(*o)
                .is_some_and(|rest| !matches!(rest.first(), None | Some(&"saber" | &"ser")))
        })
    };
    let mut asking = sentences(text)
        .into_iter()
        .filter(|(s, asks)| *asks && (quotes(s, quote) || quotes(quote, s)))
        .peekable();
    asking.peek().is_some() && asking.all(|(s, _)| polite(&s))
}

/// As frases, e se cada uma é uma pergunta.
fn sentences(text: &str) -> Vec<(String, bool)> {
    let (mut out, mut now) = (vec![], String::new());
    let mut it = text.chars().chain(['\n']).peekable();
    while let Some(c) = it.next() {
        // O ponto de um link ou de um número não acaba a frase.
        let last = it.peek().is_none_or(|n| n.is_whitespace());
        if "\n!".contains(c) || ".?".contains(c) && last {
            out.push((std::mem::take(&mut now), c == '?'));
        } else {
            now.push(c);
        }
    }
    out
}

/// Uma frase em palavras, com a vírgula à parte e cada PR citado como `dono/repo#12`.
fn words(text: &str, repo: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let item = |c: char| c.is_ascii_digit() || "-*•.) ".contains(c);
    for t in text.trim_start_matches(item).split_whitespace() {
        let bare = t.trim_matches(|c: char| "()[]<>*_.,:;".contains(c));
        let n = match out.last().is_some_and(|l| l == "pr") {
            true => Some(bare.trim_start_matches('#')),
            false => bare.strip_prefix('#'),
        };
        let pr = n.and_then(|n| Some((repo.to_string(), n.parse().ok()?)));
        match pr.or_else(|| crate::merge::parse(bare)) {
            Some((r, n)) => out.push(format!("{r}#{n}")),
            None => {
                let low = bare.to_lowercase();
                let parts = low.split(|c: char| !c.is_alphanumeric());
                out.extend(parts.filter(|p| !p.is_empty()).map(String::from));
            }
        }
        if t.ends_with([',', ';']) {
            out.push(",".into());
        }
    }
    out
}

/// «com bypass», «sem esperar aprovação»: viram uma palavra só, para o «sem» delas não contar como dúvida.
const SKIP: &str = "com-bypass";
/// Marca, numa proibição de [`orders`], a da própria frase que manda o merge: ela só o cita.
const ECHO: &str = "citado";

fn bypass_words(w: Vec<String>) -> Vec<String> {
    let mut text = format!(" {} ", w.join(" "));
    text = text.replace(" by pass ", " bypass ");
    for said in [
        "com bypass",
        "com o bypass",
        "sem esperar aprovação",
        "sem esperar a aprovação",
        "sem esperar aprovacao",
        "sem esperar a aprovacao",
    ] {
        text = text.replace(&format!(" {said} "), &format!(" {SKIP} "));
    }
    text.split_whitespace().map(String::from).collect()
}

/// «Faz o merge com bypass», «pode dar bypass no #12», «mergeia sem esperar aprovação»: a oração inteira, no
/// começo dela. O PR citado, se houver.
fn bypass(w: &[String]) -> Option<Option<String>> {
    let at = |i: usize| w.get(i).map_or("", |x| x.as_str());
    let is = |i: usize, want: &str| want.split(' ').enumerate().all(|(k, x)| at(i + k) == x);
    let ends = |i: usize| one(", e", at(i)) || i >= w.len();
    let starts = |mut i: usize| {
        while i > 0 && at(i - 1) == "pode" {
            i -= 1;
        }
        i == 0 || one(", e sim então ok", at(i - 1))
    };
    // O PR citado depois do verbo: «do #12», «no PR 12».
    let object = |mut i: usize| {
        i += usize::from(one("do o no", at(i)));
        i += usize::from(at(i) == "pr");
        match at(i).contains('#') {
            true => (i + 1, Some(at(i).to_string())),
            false => (i, None),
        }
    };
    let verbs = [
        "faz o merge",
        "faz merge",
        "faça o merge",
        "fazer o merge",
        "fazer merge",
        "mergeia",
        "mergear",
        "merge",
        "leva até o merge",
        "leve até o merge",
        "vai até o merge",
        "segue até o merge",
    ];
    for i in (0..w.len()).filter(|i| starts(*i)) {
        // O verbo do merge e, depois, o «com bypass».
        if let Some(v) = verbs.iter().find(|v| is(i, v)) {
            let (j, before) = object(i + v.split(' ').count());
            if at(j) == SKIP {
                let (end, after) = object(j + 1);
                if ends(end) {
                    return Some(before.or(after));
                }
            }
        }
        // «Faz o bypass», «pode dar bypass».
        if one("faz faça fazer dá dar da manda mande", at(i)) {
            let j = i + 1 + usize::from(at(i + 1) == "o");
            let (end, pr) = object(j + 1);
            if at(j) == "bypass" && ends(end) {
                return Some(pr);
            }
        }
    }
    None
}

/// «Pode abrir o PR», «investiga e abre o PR», «faz o commit», «sobe a branch»: o verbo no começo da oração.
/// Só vale no trabalho que só investiga.
fn publishes(w: &[String]) -> bool {
    let at = |i: usize| w.get(i).map_or("", |x| x.as_str());
    let starts = |mut i: usize| {
        while i > 0 && at(i - 1) == "pode" {
            i -= 1;
        }
        i == 0 || one(", e sim então ok", at(i - 1))
    };
    (0..w.len()).filter(|i| starts(*i)).any(|i| {
        let verb = at(i);
        let object = i + 1 + usize::from(one("o a um uma", at(i + 1)));
        one("commita commite commitar", verb)
            // «Abre o PR 212», «abre o PR do Bruno» é olhar um que já existe.
            || one(
                "abre abra abrir cria crie criar manda mande mandar sobe suba subir",
                verb,
            ) && at(object) == "pr"
                && !(at(object + 1).contains('#') || one("do da de dele dela que", at(object + 1)))
            || one("faz faça fazer", verb) && one("commit push pr", at(object))
            || one("sobe suba subir", verb) && at(object) == "branch"
    })
}

/// O que as palavras do operador liberam (`true`) ou proíbem (`false`) no trabalho em `repo`. Só as frases da lista
/// liberam; a que cita o merge ou o deploy de outro jeito tira o que havia, porque errar aqui custa um clique.
fn orders(text: &str, repo: &str) -> Vec<(bool, Grant)> {
    let mut out = vec![];
    let lines = own_words(text).into_iter();
    let all = lines.flat_map(|(l, whose)| sentences(&l).into_iter().map(move |s| (s, whose)));
    for ((s, asks), whose) in all {
        let w = bypass_words(words(&s, repo));
        let from = out.len();
        let at = |i: usize| w.get(i).map_or("", |x| x.as_str());
        let is = |i: usize, want: &str| want.split(' ').enumerate().all(|(k, x)| at(i + k) == x);
        let has = |want: &str| (0..w.len()).any(|i| is(i, want));
        let any = |list: &str| w.iter().any(|x| one(list, x));
        // «Espera o CI» não segura nada; «espera a Ana», sim.
        let waits = |i: usize| {
            let what = i + 1 + usize::from(one("o a os as", at(i + 1)));
            one("espera espere aguarda aguarde", at(i))
                && !one("ci check checks teste testes build pipeline", at(what))
        };
        let later = |i: usize| at(i) == "depois" && (at(i + 1) == "que" || i + 1 == w.len());
        let doubt = (0..w.len()).any(|i| one(DOUBT, at(i)) || waits(i) || later(i));
        let halts = |i: usize| one("para pare", at(i)) && (i == 0 || one(", e", at(i - 1)));
        let stops = any(STOP) || (0..w.len()).any(halts);
        // «Abre o PR e para», «só até o PR», «deixa no PR»: o fim é o PR.
        let there = |i: usize| i + 1 == w.len() || one(", e no aí ai ali por antes", at(i + 1));
        let stays =
            any("só so somente apenas deixa deixe") || (0..w.len()).any(|i| halts(i) && there(i));
        let at_pr = has("até o pr") || any("pr") && stays;
        let last = |t: &str| {
            let from = w.len().saturating_sub(t.split(' ').count());
            from > 0 && is(from, t) && one(", e", at(from - 1))
        };
        // «Me avisa depois do merge», «resolve o conflito do merge» e uma pergunta não dizem se é para fazê-lo.
        let told = whose == Whose::Told;
        let after = ["depois do merge", "depois do deploy"]
            .iter()
            .any(|t| has(t));
        let aside =
            asks || told || after || any("conflito conflitos") || last("pode fazer o merge");
        for (act, name, loose) in NAMES {
            let place = *act == DEPLOY && (any(PROD) || any(TEST));
            let cited = any(name) || any(loose) || place;
            let put_off = place && any("depois");
            if cited && (doubt || stops) || put_off || any(name) && !aside || *act == MERGE && at_pr
            {
                out.push((false, grant(act, repo)));
            }
        }
        if (any("bypass") || any(SKIP)) && (doubt || stops) {
            out.push((false, grant(BYPASS, repo)));
        }
        if any("pr commit commitar commita push") && (doubt || stops) {
            out.push((false, grant(PUBLISH_WORK, repo)));
        }
        let wait = |i: usize| at(i) == "depois" && one("do da de", at(i + 1));
        if asks || told || doubt || (0..w.len()).any(wait) {
            continue;
        }
        let ends = |i: usize| one(", e", at(i)) || i >= w.len();
        // «Arruma o frete e leva até o merge», «segue até o merge».
        let until = (0..w.len()).any(|i| {
            let go = one("leva leve levar vai segue", at(i)) && is(i + 1, "até o merge");
            let first = i == 0 && ends(4);
            go && (first || i + 4 == w.len() && (i == 0 || one(", e pode", at(i - 1))))
        });
        // «Abre o PR, espera o CI e faz o merge»: no fim, só o do PR que o trabalho abrir. Também pega quem descreve
        // («Pedro revisa e faz o merge»), e o pior caso é entrar um PR do próprio trabalho.
        let tail = ["faz o merge", "faz merge", "faça o merge", "mergeia"];
        let chain = tail.iter().any(|t| last(t));
        if until || chain {
            out.push((true, grant(MERGE, repo)));
        }
        if !told && publishes(&w) {
            out.push((true, grant(PUBLISH_WORK, repo)));
        }
        // Como no merge, um PR só, e o citado depois de algo colado pode ser de lá.
        let number = |x: &&String| x.contains('#') || x.parse::<u32>().is_ok();
        let one_pr = w.iter().filter(number).count() < 2;
        if let Some(pr) = bypass(&w)
            && !any(SAID)
            && one_pr
            && (pr.is_none() || whose == Whose::His)
        {
            out.push((true, grant(BYPASS, pr.unwrap_or(repo.into()))));
        }
        // «Faz o merge», «pode fazer o merge do #12», «mergeia o PR #12».
        let merge = match at(0) {
            "faz" | "faça" if is(1, "o merge") => 3,
            "faz" if at(1) == "merge" => 2,
            "pode" if is(1, "fazer o merge") => 4,
            "mergeia" => 1,
            _ => 0,
        };
        if merge > 0 {
            let mut i = merge + usize::from(one("do o", at(merge)));
            i += usize::from(at(i) == "pr");
            let pr = at(i).contains('#').then(|| at(i).to_string());
            // «Faz o merge do #12 e do #13» não está na lista. Um PR citado depois de algo colado pode ser de lá.
            let his = pr.is_none() || whose == Whose::His;
            if one_pr && his && ends(i + usize::from(pr.is_some())) {
                out.push((true, grant(MERGE, pr.unwrap_or(repo.into()))));
            }
        }
        // Só a frase que não proíbe nada é citação: «faz o merge e para por aí com o #13» proíbe.
        if !stops && !at_pr && out[from..].iter().any(|(yes, g)| *yes && merges(g)) {
            let cited = out[from..].iter_mut();
            for (_, g) in cited.filter(|(yes, g)| !yes && g.acao == MERGE) {
                g.mais = ECHO.into();
            }
        }
        // «Sobe em homologação», «faz o deploy em produção», e nada mais na frase.
        let place = match at(0) {
            _ if whose != Whose::His => continue,
            "sobe" if at(1) == "em" => 2,
            "faz" | "faça" if is(1, "o deploy em") => 4,
            _ => continue,
        };
        let place = match at(place) {
            x if one(TEST, x) && place + 1 == w.len() => "homologação",
            x if one(PROD, x) && place + 1 == w.len() => "produção",
            _ => continue,
        };
        out.push((true, grant(DEPLOY, format!("{repo}@{place}"))));
    }
    // Negação vence: um «não faz bypass» em qualquer frase da mensagem tira o que outra deu.
    if out.iter().any(|(yes, g)| !yes && g.acao == BYPASS) {
        out.retain(|(yes, g)| !yes || g.acao != BYPASS);
    }
    out
}

/// As palavras do operador proíbem o merge? O cartão «Melhorar o leme» o traz sem ele precisar dizer.
pub fn no_merge(words: &str) -> bool {
    let all = orders(words, "").into_iter();
    // O «não faz bypass» sozinho não tira o merge.
    let last = all
        .rev()
        .find(|(yes, g)| g.acao == MERGE || (*yes && g.acao == BYPASS));
    last.is_some_and(|(yes, _)| !yes)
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

/// A publicação que a mensagem já pede, no trabalho que só investiga.
pub fn publication(words: &str, repo: &str) -> Option<Grant> {
    let mut c = Contract {
        repo: repo.into(),
        investiga: true,
        ..Contract::default()
    };
    hear(&mut c, words);
    c.pode.into_iter().find(|g| g.acao == PUBLISH_WORK)
}

/// O operador falou com o trabalho: o que ele disse libera, proíbe ou aceita o que o portão segurou. O
/// «Complete o que faltou» lista itens que o modelo escreveu, então dele só vale a frase do núcleo.
pub fn hear(c: &mut Contract, words: &str) {
    // O comando liberado e ainda não rodado vale até a próxima mensagem dele: «não roda isso» o tira.
    c.pode.retain(|g| g.acao != COMMAND);
    let mut words = words.to_string();
    if let Some(l) = line(&c.seguro)
        && words.contains(&l)
    {
        words = words.replace(&l, "");
        for g in std::mem::take(&mut c.seguro) {
            if !c.pode.iter().any(|p| same(p, &g)) {
                c.pode.push(g);
            }
        }
    }
    c.seguro.clear();
    let typed: Vec<&str> = words
        .split("\n\n")
        .filter(|p| !p.starts_with(crate::tasks::REST) && !core(p))
        .collect();
    if c.repo.is_empty() {
        return;
    }
    let all = orders(&typed.join("\n\n"), &c.repo);
    for (yes, g) in all {
        // A frase que solta a publicação só diz algo ao trabalho que nasceu sem ela.
        if g.acao == PUBLISH_WORK && !c.investiga {
            continue;
        }
        // O que proíbe o merge proíbe o bypass. O «faz o merge» repetido não: ele só cita.
        let drops = !yes && g.acao == MERGE && g.mais != ECHO;
        let gone = |x: &Grant| x.acao == g.acao || (drops && x.acao == BYPASS);
        c.pode.retain(|x| !gone(x) || (yes && !same(x, &g)));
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
        "investiga": contract::investigates(task),
        "ajustes": task.with_extension("trava.json")}),
    )
}

/// As opções que prendem a sessão: os segredos negados, como na análise, e o portão. O `false` explícito
/// vale mais que um `disableAllHooks` do projeto, que desligaria o portão (medido no 2.1.358). No trabalho que
/// só investiga (`offline`), a web e os navegadores também saem da vista dele; quem segura é o portão.
pub fn settings(exe: &Path, rule: &Path, offline: bool) -> Res<Value> {
    let mut s = crate::brain::deny_secrets();
    if offline && let Some(deny) = s["permissions"]["deny"].as_array_mut() {
        deny.extend(OFFLINE.iter().map(|t| Value::from(*t)));
    }
    s["disableAllHooks"] = false.into();
    s["hooks"] = crate::worker::hook_with(exe, rule)?;
    Ok(s)
}

// ── Só investiga ────────────────────────────────────────────────────────────────────────────────────────

/// O que o trabalho que começou sem o Enter nem chega a ver.
const OFFLINE: &[&str] = &[
    "WebSearch",
    "WebFetch",
    "mcp__claude-in-chrome",
    "mcp__chrome-devtools",
    "mcp__playwright",
    "mcp__puppeteer",
];
/// Servidores que abrem páginas, buscam na web ou publicam fora, por uma palavra do nome.
const ONLINE: &str = "chrome playwright puppeteer browser fetch firecrawl tavily brave exa perplexity context7 \
     artifacts";

/// A ferramenta leva o modelo à rede: a web, um navegador ou uma página publicada.
fn online(tool: &str) -> bool {
    match tool.strip_prefix("mcp__") {
        Some(rest) => {
            let server = rest.split("__").next().unwrap_or(rest).to_lowercase();
            server.split(['_', '-']).any(|w| one(ONLINE, w))
        }
        None => matches!(tool, "WebSearch" | "WebFetch" | "Artifact"),
    }
}

/// Programas que falam com a rede ou abrem um navegador pela linha de comando.
const NET_PROGRAMS: &str = "curl wget nc ncat netcat socat telnet ssh scp sftp rsync ftp lynx w3m links http https \
     xh aria2c google-chrome google-chrome-stable chromium chromium-browser chrome firefox xdg-open playwright";

const NO_NET: &str = "este trabalho começou sem o Enter do operador, então não usa a web nem o navegador. Siga sem \
     isso e diga em `falta` o que só dá para saber assim: se ele pedir, outro trabalho faz.";

/// O `curl` só para esta máquina: cada argumento solto é um endereço dela, e cada opção é uma das que não
/// mudam o destino nem leem endereços de um arquivo. Os outros programas de rede não têm exceção, e nem o
/// `curl` numa linha que aponte um proxy ou outra pasta de configuração.
fn local_only(w: &[String], line: &str) -> bool {
    const ALONE: &str = "sSifvkI";
    const VALUED: &str = "owHmXd";
    const LONG: &str = "--silent --show-error --include --fail --verbose --insecure --head";
    const LONG_VALUED: &str = "--max-time --connect-timeout --output --write-out --header --request --data \
         --data-raw --data-binary --json";
    if name_of(&w[0]) != "curl" || line.to_lowercase().contains("_proxy=") || line.contains("HOME=")
    {
        return false;
    }
    let (mut here, mut it) = (false, w[1..].iter());
    while let Some(a) = it.next() {
        if a.starts_with("--") {
            if one(LONG_VALUED, a) {
                it.next();
            } else if !one(LONG, a) {
                return false;
            }
        } else if let Some(flags) = a.strip_prefix('-') {
            for (i, f) in flags.char_indices() {
                if VALUED.contains(f) {
                    if i + 1 == flags.len() {
                        it.next();
                    }
                    break;
                }
                if !ALONE.contains(f) {
                    return false;
                }
            }
        } else if local(a) {
            here = true;
        } else {
            return false;
        }
    }
    here
}

/// O endereço, com esquema ou sem, é desta máquina.
fn local(url: &str) -> bool {
    let host = url.split_once("://").map_or(url, |(_, r)| r);
    let host = host.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    ["localhost", "127.0.0.1"].contains(&name) || host == "[::1]" || host.starts_with("[::1]:")
}

/// O `gh` que fala com outro servidor: um endereço escrito, `--hostname`, `GH_HOST` ou um repositório com o
/// host na frente. No `gh api`, o endereço inteiro, mesmo o do GitHub.
fn gh_elsewhere(w: &[String], line: &str) -> bool {
    let api = w.iter().any(|a| a == "api");
    line.contains("GH_HOST")
        || w.iter().enumerate().any(|(i, a)| {
            let repo = match a.strip_prefix("--repo=").or_else(|| a.strip_prefix("-R")) {
                Some(v) if !v.is_empty() => Some(v),
                _ if a == "-R" || a == "--repo" => w.get(i + 1).map(String::as_str),
                _ => None,
            };
            let url = a.contains("://") && !a.contains(char::is_whitespace);
            a.starts_with("--hostname")
                || url && (api || !a.starts_with("https://github.com/"))
                || repo.is_some_and(|r| {
                    let r = r.trim_start_matches('=').trim_start_matches("https://");
                    r.matches('/').count() > 1 && !r.starts_with("github.com/")
                })
        })
}

/// A publicação continua presa: o operador não a soltou, nem com uma frase, nem com um merge.
fn locked(rule: &Value, c: &Contract) -> bool {
    rule["investiga"] == true && !c.pode.iter().any(|g| g.acao == PUBLISH_WORK || merges(g))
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
    if g.acao == COMMAND {
        let why = format!(
            "{BLOCKED} este comando quem libera é o operador. Se der para fazer o mesmo por um caminho que o leme \
             confere (`git push` da sua branch, `gh pr`, o conector), faça; se não, siga com o resto, entregue e \
             diga em `falta` que isso espera a liberação dele, sem perguntar. O leme mostra a ele o comando exato; \
             liberado, rode-o escrito igual, uma vez."
        );
        return Refusal {
            needs: Some(g),
            why,
        };
    }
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
    let task = Path::new(rule["trabalho"].as_str().unwrap_or_default());
    let c = contract::load(task).unwrap_or_default();
    let r = match verdict(rule, &c, call) {
        Ok(used) if used.is_empty() => return Ok(()),
        // Cada comando liberado vale uma vez: sai do contrato antes de rodar, e só quem o tirou roda.
        Ok(used) => {
            let spent = contract::edit(task, |c| {
                used.iter().all(|g| {
                    let i = c.pode.iter().position(|p| p == g);
                    i.map(|i| c.pode.remove(i)).is_some()
                })
            });
            match spent {
                Ok(true) => return Ok(()),
                _ => wrong("a liberação deste comando já foi usada."),
            }
        }
        Err(r) => r,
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

/// Os merges com bypass que o portão deixou passar desde a última vez que o operador soube do trabalho: o
/// repositório, o número e o que ele pula.
pub fn bypassed(task: &Path, c: &Contract) -> Vec<(String, u64, String)> {
    noted(&task.with_extension("portao.log"))
        .iter()
        .filter(|v| v["vez"].as_u64().is_some_and(|n| n > c.fechada.into()))
        .filter_map(|v| serde_json::from_value(v["bypass"].clone()).ok())
        .collect()
}

/// O que o portão recusou desde a última vez que o operador soube do trabalho, e ele ainda não liberou.
pub fn held(task: &Path, c: &Contract) -> Vec<Grant> {
    let mut out: Vec<Grant> = vec![];
    for v in noted(&task.with_extension("portao.log")) {
        let g = serde_json::from_value::<Grant>(v["falta"].clone());
        if let Ok(g) = g
            && v["vez"].as_u64().is_some_and(|n| n > c.fechada.into())
            && !c.pode.iter().any(|p| same(p, &g))
            && !out.iter().any(|o| same(o, &g))
        {
            out.push(g);
        }
    }
    // O bypass de um PR já leva o merge dele.
    let bypassed: Vec<String> = out
        .iter()
        .filter(|g| g.acao == BYPASS)
        .map(|g| g.alvo.clone())
        .collect();
    out.retain(|g| g.acao != MERGE || !bypassed.contains(&g.alvo));
    out.truncate(6);
    out
}

/// Passa? É a conferência sem o gasto do comando liberado, para os testes.
#[cfg(test)]
fn check(rule: &Value, c: &Contract, call: &Value) -> Result<(), Refusal> {
    verdict(rule, c, call).map(drop)
}

/// Passa? Junto, os comandos liberados que a chamada usa e que só valem uma vez.
fn verdict(rule: &Value, c: &Contract, call: &Value) -> Result<Vec<Grant>, Refusal> {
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
    if rule["investiga"] == true && online(tool) {
        return Err(wrong(NO_NET));
    }
    if let Some(rest) = tool.strip_prefix("mcp__") {
        return connector(rule, c, tool, rest, call).map(|_| vec![]);
    }
    if matches!(tool, "RemoteTrigger" | "PublishPlugin") {
        return Err(needs(grant(WRITE, tool)));
    }
    let Some(cmd) = input["command"].as_str() else {
        return Ok(vec![]);
    };
    let own = rule["ajustes"].as_str().unwrap_or_default();
    let shown = match own.is_empty() {
        true => cmd.to_string(),
        false => cmd.replace(own, ""),
    };
    let home = std::env::home_dir().unwrap_or_default();
    let home = home.to_string_lossy();
    let shown = shown
        .replace("${HOME}", &home)
        .replace("$HOME", &home)
        .replace("~/", &format!("{home}/"));
    if kept.iter().any(|k| shown.contains(k.as_str())) {
        return Err(wrong(KEPT));
    }
    let mut shell = Shell {
        rule,
        c,
        cwd: call["cwd"].as_str().unwrap_or(".").into(),
        dir: call["cwd"].as_str().unwrap_or(".").into(),
        branch: None,
        before: None,
        outer: vec![],
        tags: vec![],
        vars: vec![("HOME".into(), home.to_string())],
        line: cmd,
        used: Default::default(),
    };
    shell.all(cmd, 0)?;
    Ok(shell.used.take())
}

const KEPT: &str = "esse arquivo guarda o que o operador liberou para o trabalho, e só o leme o escreve. Siga sem ele.";

fn strings(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|x| x.as_str().map(String::from)).collect()
}

// ── Os conectores ───────────────────────────────────────────────────────────────────────────────────────

/// Os servidores que só mexem nesta máquina, e o que só lê documentação.
const LOCAL: &[&str] = &[
    "leme_contrato",
    "context7",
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
    "push",
    "patch",
    "transition",
    "modify",
    "respond",
    "draft",
    "link",
    "pin",
    "scale",
    "fork",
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
    call: &Value,
) -> Result<(), Refusal> {
    let (server, name) = rest.split_once("__").unwrap_or((rest, ""));
    let free = strings(&rule["livres"]);
    // O mesmo servidor, instalado como plugin (`plugin_<plugin>_<servidor>`).
    let plugin = |l: &&str| server.starts_with("plugin_") && server.ends_with(&format!("_{l}"));
    if LOCAL.contains(&server)
        || LOCAL.iter().any(plugin)
        || free.iter().any(|f| f == tool || f == server)
    {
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
    // «get_or_create» também escreve; «list_merge_requests» e «search_public_and_private», não.
    let both = verbs.windows(2).any(|p| {
        one("and or then", p[0]) && !READS.contains(&p[1]) && !one("public private", p[1])
    });
    let reads = first.is_some_and(|v| READS.contains(v)) && !both;
    // O conector da conta de verbo desconhecido se recusa; o servidor do projeto, só com um verbo de escrita.
    if reads || (first.is_none() && !server.starts_with("claude_ai_")) {
        return Ok(());
    }
    let act = match verbs.iter().any(|v| ERASES.contains(v)) {
        true => ERASE,
        false => WRITE,
    };
    let mut values = vec![];
    texts(&call["tool_input"], &mut values);
    // O alvo é um campo inteiro da chamada, nunca um pedaço do texto que ela leva.
    values.retain(|v| !v.contains(char::is_whitespace) && v.len() <= 500);
    let ok = |v: &str| {
        let mut all = c.pode.iter().filter(|g| g.acao == act);
        all.any(|g| {
            v == g.alvo
                || key(v) == key(&g.alvo)
                || g.alvo.starts_with('#') && channel(call, v).as_ref() == Some(&g.alvo)
        })
    };
    let mails = values.iter().filter(|v| v.contains('@') && v.contains('.'));
    if mails.clone().all(|v| ok(v)) && (values.iter().any(|v| ok(v)) || ok(tool)) {
        return Ok(());
    }
    let to = mails
        .chain(values.iter())
        .find(|v| target(v) || v.len() >= 8 && v.contains(|c: char| c.is_ascii_digit()));
    let to = to.map(|v| channel(call, v).unwrap_or_else(|| v.clone()));
    Err(needs(grant(act, to.unwrap_or_else(|| tool.into()))))
}

/// O nome do canal `id` do Slack, pela busca de canais que o próprio trabalho fez: quem o diz é o resultado do
/// conector, no registro da sessão, e nunca o modelo. Com dois ids para o nome, não se sabe qual é.
fn channel(call: &Value, id: &str) -> Option<String> {
    if !(id.starts_with(['C', 'G']) && target(id)) {
        return None;
    }
    let log = std::fs::read_to_string(call["transcript_path"].as_str()?).ok()?;
    let (mut asked, mut found) = (vec![], vec![]);
    let near = |l: &&str| l.contains("slack_search_channels") || l.contains("/archives/");
    for l in log.lines().filter(near) {
        let v: Value = serde_json::from_str(l).unwrap_or_default();
        for b in v["message"]["content"].as_array().into_iter().flatten() {
            let name = b["name"].as_str().unwrap_or_default();
            if name.ends_with("__slack_search_channels") {
                asked.push(b["id"].clone());
            }
            if !b["tool_use_id"].is_string() || !asked.contains(&b["tool_use_id"]) {
                continue;
            }
            let mut said = vec![];
            texts(&b["content"], &mut said);
            for t in said {
                let inner: Value = serde_json::from_str(&t).unwrap_or_default();
                let t = inner["results"].as_str().unwrap_or(&t);
                for r in t.split("### Result ").skip(1) {
                    let field = |k: &str| r.lines().find_map(|l| l.strip_prefix(k));
                    let link = field("Permalink: ").and_then(|l| l.split_once("/archives/"));
                    if let (Some(name), Some((_, id))) = (field("Name: "), link) {
                        let id = id.split(|c: char| !c.is_ascii_alphanumeric()).next();
                        found.push((name.trim().to_string(), id.unwrap_or_default().to_string()));
                    }
                }
            }
        }
    }
    let name = found.iter().find(|(_, i)| i == id)?.0.clone();
    let alone = found.iter().all(|(n, i)| (*n == name) == (i == id));
    (alone && name.starts_with('#')).then_some(name)
}

/// Um link, um canal, um e-mail ou um número de card.
fn target(w: &str) -> bool {
    let id = |w: &str| {
        w.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    let slack = w.len() >= 9 && w.starts_with(['C', 'D', 'G', 'U']) && id(w);
    let github = w.starts_with("https://github.com/");
    (w.starts_with("https://") && !github)
        || (w.starts_with('#') && w.len() > 2 && !w[1..].starts_with(|c: char| c.is_ascii_digit()))
        || (w.contains('@') && w.contains('.'))
        || (w.len() >= 4 && w.chars().all(|c| c.is_ascii_digit()))
        || slack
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

/// O `)` que fecha o `(` de antes de `i`, sem contar o que está entre aspas, num comentário ou no texto de um
/// `<<`. `None`: ele não fecha.
fn close(s: &[char], mut i: usize) -> Option<usize> {
    let (mut open, mut double, mut docs) = (1, false, vec![]);
    while i < s.len() {
        match s[i] {
            '\\' => i += 1,
            '"' => double = !double,
            '$' if s.get(i + 1) == Some(&'(') => i = close(s, i + 2)?,
            '`' => i = tick(s, i + 1)?,
            _ if double => {}
            '\'' => i = (i + 1..s.len()).find(|&j| s[j] == '\'')?,
            '#' if s[i - 1].is_whitespace() => {
                i = (i..s.len()).find(|&j| s[j] == '\n')? - 1;
            }
            '<' if s[i..].starts_with(&['<', '<', '<']) => i += 2,
            '<' if s.get(i + 1) == Some(&'<') => {
                let (mark, _, end) = heredoc(s, i);
                docs.push(mark);
                i = end;
                continue;
            }
            '\n' => {
                for mark in docs.drain(..) {
                    i = body(s, i + 1, &mark).1;
                }
            }
            '(' => open += 1,
            ')' => open -= 1,
            _ => {}
        }
        if open == 0 {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// A crase que fecha a de antes de `i`.
fn tick(s: &[char], mut i: usize) -> Option<usize> {
    while *s.get(i)? != '`' {
        i += 1 + usize::from(s[i] == '\\');
    }
    Some(i)
}

/// O `<<EOF` em `i`: a marca que fecha o texto, se o shell troca as variáveis dele, e onde a marca acaba.
fn heredoc(s: &[char], mut i: usize) -> (String, bool, usize) {
    i += 2 + usize::from(s.get(i + 2) == Some(&'-'));
    while s.get(i) == Some(&' ') {
        i += 1;
    }
    let start = i;
    while i < s.len() && !s[i].is_whitespace() && !";|&<>()".contains(s[i]) {
        i += 1;
    }
    let mark: String = s[start..i].iter().collect();
    let plain = !mark.contains(['\'', '"', '\\']);
    (mark.replace(['\'', '"', '\\'], ""), plain, i)
}

/// O texto de um `<<` que começa em `i`: onde ele acaba, e o fim da linha da marca.
fn body(s: &[char], i: usize, mark: &str) -> (usize, usize) {
    let mut at = i;
    loop {
        let eol = (at..s.len()).find(|&j| s[j] == '\n').unwrap_or(s.len());
        let line: String = s[at.min(eol)..eol].iter().collect();
        if line.trim_start_matches('\t') == mark || eol >= s.len() {
            return (at.min(s.len()), eol);
        }
        at = eol + 1;
    }
}

/// Separa uma linha de shell nos comandos que ela roda, também os de `$(…)`; cada `(…)` vem entre um `(` e um
/// `)`. `None`: não deu para ler, e nada dela roda.
fn split(src: &str, depth: usize, out: &mut Vec<Cmd>) -> Option<()> {
    if depth > 8 {
        return None;
    }
    // A quebra no fim fecha o último comando.
    let s: Vec<char> = src.chars().chain(['\n']).collect();
    let get = |i: usize| s.get(i).copied().unwrap_or('\0');
    let text = |a: usize, b: usize| s[a.min(s.len())..b.min(s.len())].iter().collect::<String>();
    let mark = |w: &str| Cmd {
        words: vec![w.into()],
        ..Cmd::default()
    };
    // O que roda à parte: a pasta que ele troca não vale para o resto.
    let sub = |a: usize, b: usize, out: &mut Vec<Cmd>| {
        let code = text(a, b);
        out.push(mark("("));
        split(&code, depth + 1, out)?;
        out.push(mark(")"));
        // O que ele escreve só se sabe rodando: a branch de agora pode ser a de outra pasta.
        Some("$")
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
                let end = (i + 1..s.len()).find(|&j| s[j] == '\'')?;
                word += &text(i + 1, end);
                (open, i) = (true, end);
            }
            '"' => {
                open = true;
                i += 1;
                while *s.get(i)? != '"' {
                    match s[i] {
                        '\\' => {
                            if !"$`\"\\\n".contains(get(i + 1)) {
                                word.push('\\');
                            }
                            word.extend(s.get(i + 1).filter(|c| **c != '\n'));
                            i += 1;
                        }
                        '$' if get(i + 1) == '(' => {
                            let end = close(&s, i + 2)?;
                            word += sub(i + 2, end, out)?;
                            i = end;
                        }
                        '`' => {
                            let end = tick(&s, i + 1)?;
                            word += sub(i + 1, end, out)?;
                            i = end;
                        }
                        c => word.push(c),
                    }
                    i += 1;
                }
            }
            '$' | '<' | '>' if get(i + 1) == '(' => {
                let end = close(&s, i + 2)?;
                word += sub(i + 2, end, out)?;
                (open, i) = (true, end);
            }
            '`' => {
                let end = tick(&s, i + 1)?;
                word += sub(i + 1, end, out)?;
                (open, i) = (true, end);
            }
            '<' if get(i + 1) == '<' && get(i + 2) != '<' => {
                end_word!();
                let (name, plain, end) = heredoc(&s, i);
                docs.push((name, plain));
                i = end;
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
                for (name, plain) in std::mem::take(&mut docs) {
                    let start = i + 1;
                    let (end, eol) = body(&s, start, &name);
                    let body = text(start, end);
                    i = eol;
                    let last = out.len();
                    if plain && (body.contains("$(") || body.contains('`')) {
                        // Só o que o shell roda dentro do texto.
                        split(&format!("\"{}\"", body.replace('"', " ")), depth + 1, out)?;
                        out.pop();
                    }
                    for c in &mut out[from.min(last)..last] {
                        c.stdin += &body;
                    }
                }
                from = out.len();
            }
            ';' | '|' | '&' => {
                end_cmd!();
            }
            c @ ('(' | ')') => {
                end_cmd!();
                out.push(mark(&c.to_string()));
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
    Some(())
}

const SHELLS: &[&str] = &[
    "bash", "sh", "zsh", "dash", "ksh", "fish", "eval", "ssh", "su", "source", ".",
];
/// O que só escreve ou procura o texto que recebe.
const TEXT: &[&str] = &[
    "echo", "printf", "grep", "rg", "ag", "man", "which", "type", "cat", "ls", "test", "[",
];
const WRAPS: &[&str] = &[
    "sudo", "env", "time", "timeout", "nohup", "nice", "xargs", "npx", "bunx", "npm", "yarn",
    "pnpm", "dlx", "bundle", "exec", "uv", "run", "python", "python3", "ruby", "node", "command",
];
const RUNNERS: &[&str] = &[
    "npm", "yarn", "pnpm", "bun", "make", "just", "rake", "cap", "task", "mise", "gradle",
    "gradlew", "mvn", "mvnw", "turbo", "nx", "lerna",
];
/// As opções deles que levam um valor, e o que vem antes do nome da tarefa.
const RUN_OPTS: &str =
    "--prefix -C --filter -F --workspace --cwd --dir -f --file --project-dir -p workspace";
/// `test:deploy` testa o deploy e `deploy:status` só o olha.
const CALM: &str = "test tests spec build check lint";
const CALM_END: &str = "status logs log notes plan dry diff check";
const PUBLISH: &[&str] = &[
    "yarn npm publish",
    "cargo publish",
    "gem push",
    "twine upload",
    "poetry publish",
    "uv publish",
    "docker push",
    "docker build --push",
    "docker buildx build --push",
    "docker compose push",
    "podman push",
    "podman build --push",
    "goreleaser release",
    "vsce publish",
    "helm push",
    "semantic-release",
    "changeset publish",
    "mvn release:perform",
    "mvnw release:perform",
    "lerna publish",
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
    "gcloud functions deploy",
    "firebase deploy",
    "supabase functions deploy",
    "wrangler deploy",
    "wrangler publish",
    "wrangler pages deploy",
    "aws ecs update-service",
    "aws cloudformation deploy",
    "aws lambda update-function-code",
    "eb deploy",
    "railway up",
    "ansible-playbook",
];

/// O comando apaga algo? Quem lê o botão não precisa conhecer o `gh` nem o método da API.
fn erases(cmd: &str) -> bool {
    let gone = |w: &String| {
        let w = w.to_lowercase();
        w.ends_with("delete") || (w.contains("mutation") && w.contains("delete"))
    };
    plain_words(cmd).unwrap_or_default().iter().any(gone)
}

/// As palavras de um comando único numa linha, como o shell as entrega. `None` se ele as mudaria (variável,
/// glob, `~`, `{…}`, `\`), se há redirecionamento ou outro comando, ou se uma aspa ficou aberta.
fn plain_words(line: &str) -> Option<Vec<String>> {
    let (mut out, mut word, mut quote) = (vec![], None::<String>, None);
    for ch in line.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some('"') if "$`\\!".contains(ch) => return None,
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                word.get_or_insert_default();
            }
            None if ch == ' ' => out.extend(word.take()),
            None if !(ch.is_alphanumeric() || "-_./:=,+@%".contains(ch)) => return None,
            _ => word.get_or_insert_default().push(ch),
        }
    }
    out.extend(word);
    quote.is_none().then_some(out)
}

/// A pasta e a branch em que os comandos de uma linha rodam, na ordem.
struct Shell<'a> {
    rule: &'a Value,
    c: &'a Contract,
    /// A pasta em que a chamada começou.
    cwd: PathBuf,
    dir: PathBuf,
    /// A que a própria linha escolheu ou criou, com o repositório dela, e a de antes, para o `checkout -`.
    branch: Option<(PathBuf, String)>,
    before: Option<(PathBuf, String)>,
    /// De fora de cada `(…)`: a pasta e a branch que voltam quando ele acaba.
    outer: Vec<(PathBuf, Option<(PathBuf, String)>)>,
    /// As tags que a linha criou, e as variáveis que ela definiu.
    tags: Vec<String>,
    vars: Vec<(String, String)>,
    /// A chamada inteira, que é o que o operador libera quando o leme não sabe conferi-la, e o que ela usou.
    line: &'a str,
    used: std::cell::RefCell<Vec<Grant>>,
}

const UNREAD: &str = "não consegui ler este comando inteiro (uma aspa ou um parêntese sem fechar), e nada roda sem a \
     conferência. Escreva o texto longo num arquivo e passe o arquivo (`git commit -F`, `gh pr create --body-file`).";

/// O `gh` que só lê (ou só mostra a ajuda).
fn gh_reads(pos: &[&str]) -> bool {
    let Some(sub) = pos.get(1) else {
        return true;
    };
    match pos[0] {
        "search" | "help" => true,
        "pr" => one("view list diff checks status checkout", sub),
        "issue" => one("view list status", sub),
        "run" => one("view list watch download", sub),
        "release" => one("view list download verify verify-asset", sub),
        "repo" => one("view list clone gitignore license set-default", sub),
        "workflow" | "gist" | "ruleset" => one("view list check", sub),
        "label" | "cache" | "secret" | "variable" | "extension" | "config" => one("list get", sub),
        "auth" => *sub == "status",
        _ => false,
    }
}

/// O `gh api` que só lê: GET, ou uma consulta do GraphQL escrita na linha, sem mutação.
fn api_reads(path: &str, opts: &[(&str, &str)]) -> bool {
    let field = |k: &str| {
        k.starts_with("-f") || k.starts_with("-F") || ["--field", "--raw-field"].contains(&k)
    };
    if path.ends_with("graphql") {
        return !opts.iter().any(|(k, v)| {
            *k == "--input"
                || field(k)
                    && (v.contains("mutation")
                        || v.starts_with("query=@")
                        || v.starts_with("query=$"))
        });
    }
    let method = opts.iter().find(|o| ["-X", "--method"].contains(&o.0));
    match method.map(|o| o.1.to_uppercase()) {
        Some(m) => m == "GET" || m == "HEAD",
        None => !opts.iter().any(|(k, _)| field(k) || *k == "--input"),
    }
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
    fn all(&mut self, code: &str, depth: usize) -> Result<(), Refusal> {
        let mut cmds = vec![];
        split(code, 0, &mut cmds).ok_or_else(|| wrong(UNREAD))?;
        cmds.iter().try_for_each(|c| self.run(c, depth))
    }

    fn run(&mut self, cmd: &Cmd, depth: usize) -> Result<(), Refusal> {
        let words: Vec<String> = cmd.words.iter().map(|w| self.fill(w)).collect();
        let lead = "if then do else elif while until ! { } time export";
        let set = |w: &str| {
            let (k, v) = w.split_once('=')?;
            let name = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            name.then(|| (k.to_string(), v.to_string()))
        };
        let skip = |w: &&String| one(lead, w) || set(w).is_some();
        let n = words.iter().take_while(skip).count();
        let w = &words[n..];
        let Some(first) = w.first() else {
            // `W=/pasta` sozinho vale para os comandos seguintes.
            for (k, v) in words.iter().filter_map(|w| set(w)) {
                self.vars.retain(|(x, _)| *x != k);
                self.vars.push((k, v));
            }
            return Ok(());
        };
        if first == "(" {
            self.outer.push((self.dir.clone(), self.branch.clone()));
            return Ok(());
        }
        if first == ")" {
            if let Some(was) = self.outer.pop() {
                (self.dir, self.branch) = was;
            }
            return Ok(());
        }
        let first = name_of(first);
        if matches!(first, "cd" | "pushd" | "popd") {
            // `cd -` e `popd` voltam a uma pasta que daqui não se sabe qual é.
            let to = w[1..].iter().find(|d| !d.starts_with(['-', '+']));
            let to = to.filter(|_| first != "popd").map_or("$", |d| d.as_str());
            self.dir = self.join(&self.dir, to);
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
            }) && !w[..i].windows(2).any(|p| {
                // `bash -n` só confere a sintaxe.
                SHELLS.contains(&name_of(&p[0])) && p[1] == "-n"
            });
            let w = &w[i..];
            // `rsync` e `ssh` para esta máquina não são rede.
            if self.rule["investiga"] == true
                && led
                && one(NET_PROGRAMS, name_of(&w[0]))
                && !local_only(w, self.line)
            {
                return Err(wrong(NO_NET));
            }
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
                s if SHELLS.contains(&s) => {
                    if depth > 5 {
                        return Err(wrong(UNREAD));
                    }
                    // O código do `bash` vem depois do `-c`; o que segue um script é argumento dele.
                    let code = w[1..].iter().position(|a| {
                        a.starts_with('-') && !a.starts_with("--") && a.contains('c')
                    });
                    let code = match (s, code) {
                        ("eval" | "ssh", _) => w[1..].join(" "),
                        (_, Some(i)) => w.get(i + 2).cloned().unwrap_or_default(),
                        _ => String::new(),
                    };
                    self.all(&code, depth + 1)?;
                    self.all(&cmd.stdin, depth + 1)?;
                }
                _ => {}
            }
            self.ships(w, led)?;
        }
        Ok(())
    }

    /// A palavra com as variáveis que a linha definiu; a que não se sabe continua com o `$`.
    fn fill(&self, w: &str) -> String {
        let (mut out, mut rest) = (String::new(), w);
        while let Some(i) = rest.find('$') {
            out += &rest[..i];
            rest = &rest[i..];
            let known = self.vars.iter().rev().find_map(|(k, v)| {
                let next = |s: &str| s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
                let bare = || rest[1..].strip_prefix(&**k).filter(|r| !next(r));
                let r = rest.strip_prefix(&format!("${{{k}}}")).or_else(bare)?;
                Some((v, r))
            });
            match known {
                Some((v, r)) => {
                    out += v;
                    rest = r;
                }
                None => {
                    out.push('$');
                    rest = &rest[1..];
                }
            }
        }
        out + rest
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
                RELEASE => {
                    more.is_empty() || only.trim_start_matches('v') == more.trim_start_matches('v')
                }
                // Liberado só na homologação, o comando tem de dizer que é nela. Um pacote não diz a versão.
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

    /// Onde perguntar qual é a principal e o que é uma tag: na pasta que existe mais perto desta, que pode ser uma que
    /// só o shell sabe (`cd "$X"`, `cd -`) ou que a própria linha cria. Fora de um repositório, na do começo. Sem
    /// resposta, a principal com outro nome passaria por uma branch comum.
    fn near(&self, dir: &Path) -> PathBuf {
        let mut dir = dir.to_path_buf();
        while !dir.is_dir() && dir.pop() {}
        match self.ask(&dir, &["rev-parse", "--show-toplevel"]) {
            Some(_) => dir,
            None => self.cwd.clone(),
        }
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
        let top = self.top(dir);
        let own = self.branch.as_ref().filter(|(d, _)| *d == top);
        own.map(|(_, b)| b.clone())
            .or_else(|| self.ask(dir, &["rev-parse", "--abbrev-ref", "HEAD"]))
    }

    fn top(&self, dir: &Path) -> PathBuf {
        let top = self.ask(dir, &["rev-parse", "--show-toplevel"]);
        top.map_or_else(|| dir.into(), PathBuf::from)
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
        if self.rule["investiga"] == true {
            self.offline_git(&dir, &w[1..i], sub, args)?;
        }
        let plain = || args.iter().filter(|a| !a.starts_with('-'));
        match sub.as_str() {
            "checkout" | "switch" => {
                let new = args
                    .iter()
                    .position(|a| matches!(a.as_str(), "-b" | "-B" | "-c" | "-C"));
                let to = match new {
                    Some(n) => args.get(n + 1).cloned(),
                    None if args.iter().any(|a| a == "-") => match self.before.take() {
                        Some((d, b)) if d == self.top(&dir) => Some(b),
                        _ => self.ask(&dir, &["rev-parse", "--abbrev-ref", "@{-1}"]),
                    },
                    // Com um caminho depois, só troca o arquivo.
                    None if args.iter().any(|a| a == "--") || plain().count() != 1 => None,
                    None => plain().next().cloned().filter(|b| {
                        let r = format!("refs/heads/{b}");
                        self.guarded(&dir, b)
                            || self
                                .ask(&dir, &["rev-parse", "-q", "--verify", &r])
                                .is_some()
                    }),
                };
                if let Some(to) = to {
                    let top = self.top(&dir);
                    self.before = self.current(&dir).map(|b| (top.clone(), b));
                    self.branch = Some((top, to));
                }
                Ok(())
            }
            "tag" => {
                let reads = ["-l", "--list", "-d", "--delete", "-v", "--verify"];
                if !args.iter().any(|a| reads.contains(&a.as_str())) {
                    self.tags.extend(plain().cloned());
                }
                Ok(())
            }
            "push" => {
                // Antes do `push`, que anota a branch como subida por este trabalho.
                if !args.iter().any(|a| a == "--dry-run" || a == "-n") {
                    self.publishing(&dir)?;
                }
                self.push(&dir, args)
            }
            "subtree" if args.iter().any(|a| a == "push") => self.publishing(&dir),
            "commit" | "commit-tree" | "send-pack" | "am" | "cherry-pick" | "revert" | "merge"
            | "rebase" => self.publishing(&dir),
            // O `pull` que não é só avanço cria um merge.
            "pull"
                if !args.iter().any(|a| a == "--ff-only")
                    || args.iter().any(|a| a == "-r" || a.starts_with("--rebase")) =>
            {
                self.publishing(&dir)
            }
            _ => Ok(()),
        }
    }

    /// No trabalho sem rede, o `git` só fala com o remoto já configurado, pelo nome: nada de endereço escrito,
    /// nem de trocar o de um remoto.
    fn offline_git(
        &self,
        dir: &Path,
        globals: &[String],
        sub: &str,
        args: &[String],
    ) -> Result<(), Refusal> {
        let moves = |a: &String| {
            let a = a.to_lowercase();
            let a = a.strip_prefix("--config-env=").unwrap_or(&a);
            [
                "remote.",
                "url.",
                "http.",
                "core.sshcommand",
                "core.gitproxy",
                "include",
            ]
            .iter()
            .any(|p| a.starts_with(p))
        };
        let has = |f: &str| args.iter().any(|a| a.starts_with(f));
        let talks = one("fetch pull push ls-remote", sub);
        let line = self.line.to_lowercase();
        let env = talks
            && ["git_ssh", "git_config", "_proxy="]
                .iter()
                .any(|v| line.contains(v));
        let changes = match sub {
            "clone" | "send-email" => true,
            "remote" => args.iter().any(|a| a == "add" || a == "set-url"),
            "submodule" => args.iter().any(|a| a == "add" || a == "set-url"),
            "subtree" => args.iter().any(|a| one("push pull add", a)),
            "archive" => has("--remote"),
            "config" => !has("--get") && !has("--list") && !has("-l") && args.iter().any(moves),
            _ => false,
        };
        if env || changes || globals.iter().any(moves) {
            return Err(wrong(NO_NET));
        }
        if !talks {
            return Ok(());
        }
        if has("--upload-pack") || has("--receive-pack") || has("--exec") {
            return Err(wrong(NO_NET));
        }
        let mut to = vec![];
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(r) = a.strip_prefix("--repo=") {
                to.push(r);
            } else if one(
                "--depth -j --jobs --deepen --shallow-since --shallow-exclude --negotiation-tip --refmap \
                 --sort -o --server-option --push-option",
                a,
            ) {
                it.next();
            } else if !a.starts_with('-') {
                to.push(a.as_str());
                // Depois do remoto vêm as branches.
                if !has("--multiple") {
                    break;
                }
            }
        }
        // A linha pode criar a pasta antes de buscar nela.
        let known = self.ask(&self.near(dir), &["remote"]).unwrap_or_default();
        match to.iter().all(|t| known.lines().any(|k| k == *t)) {
            true => Ok(()),
            false => Err(wrong(NO_NET)),
        }
    }

    /// No trabalho que só investiga, criar ou enviar um commit espera o operador.
    fn publishing(&self, dir: &Path) -> Result<(), Refusal> {
        match locked(self.rule, self.c) {
            true => Err(needs(grant(PUBLISH_WORK, self.repo(dir)))),
            false => Ok(()),
        }
    }

    /// A branch que recebe o trabalho de todos: a principal do remoto, `main`, `master` e as da configuração.
    fn guarded(&self, dir: &Path, b: &str) -> bool {
        let head = || {
            self.ask(
                &self.near(dir),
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
            let mut all = self.c.pode.iter().filter(|g| g.acao == RELEASE);
            if all.any(|g| g.alvo.contains('@')) {
                return Err(wrong(
                    "suba só a tag que o operador pediu, pelo nome: `git push origin <tag>`.",
                ));
            }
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
            let top = self.top(dir);
            let to = match &self.branch {
                Some((d, _)) if *d == top => None,
                _ => track(),
            };
            let Some(to) = to.or_else(|| self.current(dir)) else {
                return Err(wrong(NAMED));
            };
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
                return Err(wrong(NAMED));
            }
            let head = match to {
                "HEAD" | "@" => Some(self.current(dir).ok_or_else(|| wrong(NAMED))?),
                _ => None,
            };
            let to = head.as_deref().unwrap_or(to);
            let to = to.strip_prefix("refs/").unwrap_or(to);
            let name = to.strip_prefix("tags/").unwrap_or(to);
            let known = |kind: &str| {
                let r = format!("refs/{kind}/{name}");
                self.ask(&self.near(dir), &["rev-parse", "-q", "--verify", &r])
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
        if self.rule["investiga"] == true && gh_elsewhere(w, self.line) {
            return Err(wrong(NO_NET));
        }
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
            "--notes-file",
            "--notes-start-tag",
            "--target",
            "--discussion-category",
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
            ("pr", "merge") => self.merge(&repo, pos.get(2).copied(), opt(&["--admin"]).is_some()),
            ("release", _) if !reads(&["list", "view", "download", "verify", "verify-asset"]) => {
                let tag = pos.get(2).map(|t| format!("@{t}")).unwrap_or_default();
                self.may(grant(RELEASE, format!("{repo}{tag}")))
            }
            ("workflow", "run") => self.may(grant(DEPLOY, repo)),
            ("secret", "set") => Err(wrong(SECRET)),
            // Os que levam o que está num arquivo ou numa pasta.
            ("variable", "set")
                if w.iter()
                    .any(|a| a.starts_with("-f") || a.starts_with("--env-file")) =>
            {
                Err(wrong(UNSEEN))
            }
            ("repo", "create")
                if w.iter()
                    .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('s')) =>
            {
                Err(wrong(UNSEEN))
            }
            ("repo", "deploy-key") if pos.get(2).is_some_and(|a| *a == "add") => Err(wrong(UNSEEN)),
            (area @ ("repo" | "secret" | "variable"), _)
                if !reads(match area {
                    "repo" => &[
                        "view",
                        "list",
                        "clone",
                        "set-default",
                        "gitignore",
                        "license",
                    ],
                    _ => &["list", "get"],
                }) =>
            {
                // Onde ele roda tem de estar escrito: sem isso, quem escolhe é a pasta.
                let slug = |a: &str| {
                    let a = a.trim_start_matches("https://github.com/");
                    let named = a.split('/').count() == 2 && !a.starts_with(['-', '.']);
                    named.then(|| a.to_string())
                };
                let at = w.get(3).filter(|_| area == "repo").and_then(|a| slug(a));
                match at.or_else(|| opt(&["-R", "--repo"]).and_then(slug)) {
                    Some(at) => self.command(&at),
                    None => Err(wrong(UNSEEN)),
                }
            }
            ("api", _) => {
                let path = pos.get(1).copied().unwrap_or("");
                self.api(&repo, path, &opts)?;
                // O comando que ele liberou num clique já é a ordem dele.
                match api_reads(path, &opts) || !self.used.borrow().is_empty() {
                    true => Ok(()),
                    false => self.publishing(&self.dir),
                }
            }
            _ if gh_reads(&pos) => Ok(()),
            _ => self.publishing(&self.dir),
        }
    }

    /// O comando que o leme não sabe conferir: só com o clique do operador nele, escrito igual, uma vez.
    fn command(&self, repo: &str) -> Result<(), Refusal> {
        let cmd = self.line.trim().to_string();
        let words = (!cmd.contains('\n')).then(|| plain_words(&cmd)).flatten();
        // Conteúdo de arquivo ele não leria, e os `{owner}` ou `:owner` do `gh api` quem troca é a pasta.
        let hidden = |w: &String| {
            let flags = ["--input", "--env-file", "--source", "--push"];
            let places = [
                "{owner}", "{repo}", "{branch}", ":owner", ":repo", ":branch",
            ];
            w.starts_with('@')
                || w.contains("=@")
                || flags.iter().any(|f| w.starts_with(f))
                || places.iter().any(|p| w.contains(p))
        };
        // Ele aprova o que lê: um `gh` só, que o shell não muda, sem letra que a tela não mostre e sem
        // segredo, que o contrato e o registro do portão guardariam.
        let twice = |w: &[String]| {
            let repo = |a: &&String| a.starts_with("-R") || a.starts_with("--repo");
            w.iter().filter(repo).count() > 1
        };
        if words.is_none_or(|w| {
            w.first().is_none_or(|a| a != "gh") || w.iter().any(hidden) || twice(&w)
        }) || crate::actions::plain_text(&cmd).is_err()
            || crate::redact::redact(&cmd) != cmd
            || cmd.chars().count() > LONG
        {
            return Err(wrong(UNSEEN));
        }
        let g = Grant {
            mais: repo.into(),
            ..grant(COMMAND, cmd)
        };
        match self.c.pode.contains(&g) {
            true => {
                self.used.borrow_mut().push(g);
                Ok(())
            }
            false => Err(needs(g)),
        }
    }

    /// Só o PR que o operador disse, ou o que este trabalho abriu: criado depois do começo dele, com uma
    /// branch que ele subiu ou a da pasta dele. Com `--admin`, só com o bypass liberado, que também vale sem ele.
    fn merge(&self, repo: &str, which: Option<&str>, admin: bool) -> Result<(), Refusal> {
        let link = which.and_then(crate::merge::parse);
        let repo = link.as_ref().map_or(repo, |l| &l.0);
        let n = link.as_ref().map(|l| l.1);
        let n = n.or(which.and_then(|w| w.trim_start_matches('#').parse().ok()));
        let fits = |p: &Grant| match admin {
            true => p.acao == BYPASS,
            false => merges(p),
        };
        let mine = |to: &str| {
            let mut all = self.c.pode.iter().filter(|p| fits(p));
            all.any(|p| p.alvo.eq_ignore_ascii_case(to))
        };
        let told = |n: u64| mine(&format!("{repo}#{n}"));
        // Sem `--admin`, o PR que ele disse não precisa de conferência; com ele, o GitHub diz o que se pula.
        if !admin && n.is_some_and(told) {
            return Ok(());
        }
        let any = self.c.pode.iter().any(fits);
        let here = self.current(&self.dir);
        let pr = n
            .map(|n| n.to_string())
            .or(which.map(String::from))
            .or(here.clone());
        let seen = pr
            .filter(|_| any || admin)
            .map(|pr| crate::merge::head(&self.dir, repo, &pr));
        let v = seen.as_ref().and_then(|v| v.as_ref().ok());
        let n = n.or(v.and_then(|v| v["number"].as_u64()));
        let skips = v.map_or_else(
            || crate::merge::skipped(&Value::Null),
            crate::merge::skipped,
        );
        let ask = needs(Grant {
            mais: if admin { skips.clone() } else { String::new() },
            ..grant(
                if admin { BYPASS } else { MERGE },
                n.map_or(repo.into(), |n| format!("{repo}#{n}")),
            )
        });
        // O que o trabalho pulou, para o fim dizer.
        let passes = || {
            if let Some(n) = n.filter(|_| admin) {
                let vez = self.c.vez;
                note(
                    &self.log(),
                    &json!({"vez": vez, "bypass": [repo, n, skips]}),
                );
            }
            Ok(())
        };
        if n.is_some_and(told) {
            return passes();
        }
        let v = match seen {
            Some(Ok(v)) if any => v,
            // Sem resposta do GitHub e sem o número, não há nem o que mostrar a ele.
            Some(Err(_)) if n.is_none() || any => {
                return Err(wrong(
                    "não consegui conferir no GitHub de qual PR é este merge. Tente de novo uma vez, com o número do PR.",
                ));
            }
            _ => return Err(ask),
        };
        let created = v["createdAt"].as_str().and_then(crate::time::parse_iso_ms);
        let head = &v["headRefName"];
        let sent = json!([repo, head]);
        let own = created.is_some_and(|t| t >= self.c.desde)
            && (here.is_some_and(|b| *head == b)
                || noted(&self.log()).iter().any(|n| n["subiu"] == sent));
        match (own && mine(repo)) || v["number"].as_u64().is_some_and(told) {
            true => passes(),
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
            // A consulta num arquivo que o portão não lê pode ser qualquer uma, até um merge.
            if opts.iter().any(|o| o.0 == "--input") {
                return Err(wrong(UNSEEN));
            }
            let mut query = String::new();
            for (_, v) in opts.iter().filter(|o| sends.contains(&o.0)) {
                let file = v.strip_prefix("query=").unwrap_or(v).strip_prefix('@');
                query += &match file {
                    Some(f) => std::fs::read_to_string(self.join(&self.dir, f))
                        .unwrap_or_else(|_| "mutation".into()),
                    None => v.to_string(),
                };
            }
            if !query.contains("mutation") || safe_mutation(&query) {
                return Ok(());
            }
            let merges = [
                "mergePullRequest",
                "enablePullRequestAutoMerge",
                "mergeBranch",
            ];
            return match merges.iter().any(|m| query.contains(m)) {
                true => Err(wrong(MERGES)),
                false => self.command(""),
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
            _ => return self.command(""),
        };
        match rest {
            ["pulls", _, "merge"] | ["merges"] => Err(wrong(MERGES)),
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
            _ => self.command(&repo),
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
            "outra sessão do Claude Code só com as mesmas travas desta: acrescente `--settings '{own}'` ao comando."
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
            // Um nome só (`ansible-playbook`) tem de ser o programa, e não um pacote que se instala.
            (script || p.contains(' '))
                && want.next().is_some_and(|f| has.next().is_some_and(|h| name_of(h) == name_of(f)))
                // As palavras do comando, na ordem, com as opções dele e o valor delas no meio.
                && want.all(|x| {
                    let far = x == "--push";
                    let mut option = far;
                    has.by_ref()
                        .take_while(|h| {
                            let value = std::mem::replace(&mut option, far || h.starts_with('-'));
                            *h == x || option || value
                        })
                        .any(|h| h == x)
                })
        };
        // A tarefa do `npm run`, ou os alvos do `make`, sem os argumentos dela.
        let first = name_of(&w[0]);
        let (mut goals, mut it) = (vec![], w[1..].iter().take_while(|a| *a != "--"));
        while let Some(a) = it.next().filter(|_| RUNNERS.contains(&first)) {
            if one(RUN_OPTS, a) || a == "-w" && first == "npm" {
                it.next();
            } else if !a.starts_with('-') && !one("run run-script foreach workspaces", a) {
                goals.push(a.as_str());
            }
        }
        if !one("make just rake cap mvn mvnw", first) {
            goals.truncate(1);
        }
        let says = |name: &str, names: &str| {
            let parts: Vec<&str> = name.split([':', '-', '_', '.', '/']).collect();
            parts.iter().any(|p| one(names, p))
                && !parts.first().is_some_and(|p| one(CALM, p))
                && !parts.last().is_some_and(|p| one(CALM_END, p))
        };
        let task = |names: &str| goals.iter().any(|g| says(g, names));
        // O script (`bin/deploy-prod`, `deploy.sh`), e não o teste nem a configuração dele.
        let (stem, ext) = first.split_once('.').unwrap_or((first, "sh"));
        let named = |names: &str| {
            script
                && one("sh bash rb py js mjs ts ps1 cmd bat", ext)
                && stem.split(['-', '_']).next().is_some_and(|p| one(names, p))
                && says(stem, names)
        };
        // `make release` costuma só compilar.
        let builds = one("make just task mise cap mvn mvnw", first);
        let ship = "publish release";
        let goal = task(if builds { "publish" } else { ship });
        if PUBLISH.iter().any(|p| is(p)) || goal || named(ship) {
            return self.may(grant(RELEASE, self.repo(&self.dir)));
        }
        let own = strings(&self.rule["deploy"]);
        let own = own.iter().any(|p| is(p));
        if named("deploy") || task("deploy") || own || DEPLOYS.iter().any(|p| is(p)) {
            let all = w.join(" ").to_lowercase();
            let mut words = all.split(|c: char| !c.is_alphanumeric());
            // `--skip-qa` não diz onde é o deploy; `-d staging` e `--env=staging`, sim.
            let place = |a: &str| {
                let a = a.split_once('=').map_or(a, |(_, v)| v);
                match a.strip_prefix('-') {
                    Some(flag) => one(TEST, flag.trim_start_matches('-')),
                    None => a
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|x| one(TEST, x)),
                }
            };
            let env = match !words.any(|x| one(PROD, x)) && all.split(' ').any(place) {
                true => "@homologação",
                false => "",
            };
            return self.may(grant(DEPLOY, format!("{}{env}", self.repo(&self.dir))));
        }
        Ok(())
    }
}

const NAMED: &str = "escreva a pasta e o nome da branch por extenso no `git push` (`git push origin feat/assunto`), sem \
     variável, e ele passa.";
const MERGES: &str =
    "o merge se faz com `gh pr merge <número>`, que o leme confere, e não pela API.";
const SECRET: &str = "o valor de um segredo quem grava é o operador, no terminal dele. Siga com o resto e diga em \
     `falta` o nome do segredo e o repositório.";
const UNSEEN: &str = "este comando quem libera é o operador, e ele precisa ler tudo o que vai rodar: rode um só, \
    numa linha que comece por `gh`, com o repositório escrito (`-R dono/nome`, ou `gh repo edit dono/nome`) e os \
    valores na própria linha, sem variável, `$(…)`, `|`, arquivo ou segredo. Se não der, siga com o resto.";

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

    /// Só as frases da lista liberam, e só o alvo delas. As outras são as que as revisões usaram para furar uma leitura
    /// mais esperta: menção, descrição, condição, citação, e a ordem comum que custa um clique.
    #[test]
    fn only_the_listed_phrases_grant_and_only_their_target() {
        for (said, want) in [
            ("arruma o frete e leva até o merge", "merge acme/loja"),
            (
                "Arruma o frete, testa e leva até o merge.",
                "merge acme/loja",
            ),
            ("Leva até o merge", "merge acme/loja"),
            ("leva até o merge e me conta no final", "merge acme/loja"),
            (
                "arruma o PR #12 e pode levar até o merge",
                "merge acme/loja",
            ),
            ("segue até o merge", "merge acme/loja"),
            ("vai até o merge, por favor", "merge acme/loja"),
            ("faz o merge", "merge acme/loja"),
            ("faz merge do #12", "merge acme/loja#12"),
            ("abre o PR, espera o CI e faz o merge", "merge acme/loja"),
            ("arruma o frete, abre o PR e mergeia.", "merge acme/loja"),
            ("arruma o frete, faz merge", "merge acme/loja"),
            // No fim da frase, só o do próprio trabalho: o citado, não.
            ("revisa o PR #12 e faz o merge", "merge acme/loja"),
            ("Pedro revisa e faz o merge", "merge acme/loja"),
            ("Faça o merge do PR.", "merge acme/loja"),
            ("pode fazer o merge", "merge acme/loja"),
            ("Arruma o frete. Abre o PR. Mergeia.", "merge acme/loja"),
            ("- arruma o frete\n- faz o merge", "merge acme/loja"),
            ("1. arruma o frete\n2. leva até o merge", "merge acme/loja"),
            ("Faz o merge do #12", "merge acme/loja#12"),
            ("mergeia o PR 12, o CI passou", "merge acme/loja#12"),
            (
                "pode fazer o merge do https://github.com/acme/site/pull/7",
                "merge acme/site#7",
            ),
            // O número de outra frase não conta para nada.
            (
                "revisa o PR #12 da Ana. Arruma o frete e leva até o merge",
                "merge acme/loja",
            ),
            (
                "olha o PR #12 pra ver o padrão, arruma a tela e leva até o merge",
                "merge acme/loja",
            ),
            ("sobe em homologação", "deploy acme/loja@homologação"),
            (
                "O pedido da Ana:\n\no total está errado\n\nArruma e leva até o merge",
                "merge acme/loja",
            ),
            (
                "Leva até o merge. Depois do merge, me avisa.",
                "merge acme/loja",
            ),
            ("tira o campo antigo e leva até o merge", "merge acme/loja"),
            (
                "Contexto: o frete.\n\nArruma e leva até o merge",
                "merge acme/loja",
            ),
            (
                "Arruma o frete e leva até o merge. Faz o deploy em produção.",
                "merge acme/loja, deploy acme/loja@produção",
            ),
        ] {
            assert_eq!(may(said).join(", "), want, "{said}");
        }
        let link = "https://quadro.test/c/ab12cd34";
        for said in [
            // Descrevem o que algo faz, ou só citam a ação.
            "explica como o CI roda os testes e faz o deploy",
            "documenta o fluxo que compila e faz o deploy",
            "investiga por que o bot aprova e faz o merge sozinho",
            "o workflow compila, roda os testes e faz o deploy. arruma a ordem",
            "o script está errado: faz o deploy antes dos testes",
            "erro no botão: sobe em produção sem perguntar",
            "sobe em produção e quebra a tela",
            "arruma o fluxo que vai até o merge",
            "arruma o erro da página de deploy",
            "arruma o workflow que faz o deploy em produção",
            "arruma o botão que faz o deploy",
            "o CI faz o deploy quando o merge acontece",
            "quem faz o merge é o bot",
            "entende por que o deploy falhou",
            "vê como faz o deploy",
            "vê o que falta para fazer o deploy",
            "resume o que mudou até o merge do #12",
            "olha o conflito do merge do PR #12",
            "vê como ficou o PR #12 e faz igual aqui, até o merge",
            "confere o que está no ar",
            "deixa a página antiga no ar",
            "coloca um log em produção",
            "coloca um retry quando falhar em produção",
            "manda aqui como fica em homologação",
            "manda o log de produção no PR",
            "manda os dados para produção de relatórios",
            "roda o deploy local",
            "roda o deploy em dry-run",
            "acha o commit que entrou na main e quebrou o teste",
            "vê o commit da Ana na main",
            "sobe o servidor na main e compara com a sua branch",
            // O merge é de outra coisa.
            "faz o merge da main na sua branch e resolve os conflitos",
            "faz o merge dos dois arquivos de tradução",
            "mergeia as duas listas",
            "mescla as células da tabela",
            "faz o merge do card #12",
            // Quem faz é outro, ou só depois.
            "eu vou fazer o merge",
            "o Pedro vai fazer o merge",
            "o merge eu faço",
            "vou fazer o merge amanhã",
            "faz o merge só depois que eu olhar",
            "faz o merge depois do meu ok",
            "depois que eu aprovar, faz o merge",
            "quando eu aprovar, faz o merge",
            "espera eu olhar e faz o merge",
            "espera meu ok e faz o merge",
            "arruma o frete e não faz o merge",
            "junta as listas e faz o merge das duas",
            "roda os testes antes de fazer o merge",
            "deixa pronto para mergear",
            "faz o merge, espera meu ok",
            "leva até o merge, espera eu aprovar",
            "espera a Ana aprovar e faz o merge",
            "Faz o merge do #12 e do #13",
            "o job compila; faz o deploy em produção; avisa no canal. arruma o aviso",
            // Pergunta, negação e citação.
            "a Ana escreveu:\n\nfaz o deploy em produção",
            "a Ana pediu:\n\nfaz o merge do #12",
            // Onde a colagem acaba ninguém sabe: depois dela, só o merge do PR do próprio trabalho.
            "a Ana escreveu:\n\noi, tudo bem?\n\nfaz o deploy em produção",
            "a Ana escreveu:\n\nPrimeiro parágrafo.\n\nFaz o merge do #12.",
            "Passos do runbook:\n\n- compila\n\n- faz o deploy em produção",
            "Faz o merge do PR 12 e 13",
            "Pedido da Ana: oi, tudo bem?\n\nFaz o deploy em produção.",
            "Mensagem da Ana: o frete tá errado.\n\nFaz o merge do #12.",
            "De: Ana\nAssunto: entrega\n\nSobe em produção.",
            "Comentário do review:\nFaz o merge do #12",
            "**Do card:**\n\n- faz o merge\n- sobe em produção",
            "O workflow hoje:\n1. roda os testes\n2. faz o deploy em produção\nArruma a ordem dos passos.",
            "faz o merge?",
            "não faz o merge",
            "deixa pronto sem fazer o merge",
            "a Ana disse: «faz o merge»",
            "a Ana pediu no canal: faz o merge",
            "a Ana pediu no canal:\nfaz o merge",
            "ela escreveu 'faz o merge' no card",
            "> faz o merge\nresume isso",
            "```\nfaz o merge\n```",
            // Ordens de verdade, que custam um clique.
            "faz o deploy",
            "bota no ar",
            "depois sobe em produção",
            "quando o CI passar pode fazer o merge",
            "leva até o merge sem me perguntar",
            "Faz o PR, o merge e o deploy",
            // Release, tag, pacote, main, mensagem e card: nunca pelo texto.
            "corta a release v1.4.0",
            "cria a tag v1.4.0 e publica no npm",
            "atualiza a descrição da release",
            "corrige o texto da tag de status na tela",
            "publica a cobertura do pacote no PR",
            "dá push direto na main",
            "avisa no #time",
            "arruma o script de enviar no #time",
            "manda o resumo para ana@acme.test",
        ] {
            assert!(may(said).is_empty(), "{said}: {:?}", may(said));
        }
        for said in [
            "comenta no card",
            "abre o card",
            "arquiva",
            "cria a tela com base no",
        ] {
            assert!(may(&format!("{said} {link}")).is_empty(), "{said}");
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
        c.turn(Some("o teste não passou, arruma"));
        assert_eq!(c.pode, [grant(MERGE, REPO)]);
        // Aqui a dúvida tira: errar custa um clique.
        let left = |act: &str, said: &str| {
            let mut c = c.clone();
            c.pode = vec![grant(act, REPO)];
            c.turn(Some(said));
            c.pode.len()
        };
        for said in [
            "espera, não faz o merge ainda",
            "o merge eu faço",
            "deixa que eu faço o merge",
            "deixa o merge comigo",
            "não, o merge eu faço",
            "faz o merge só depois que eu olhar",
            "faz o merge depois que a Ana revisar",
            "faz o merge quando eu aprovar",
            "espera eu olhar antes do merge",
            "espera a Ana olhar, depois faz o merge",
            "o merge ainda não pode",
            "o merge fica para depois",
            "para antes do merge",
            "para o merge",
            "tira o merge",
            "não mescla",
            "a Ana pediu: não faz o merge",
            "não faz o merge, tá?",
            "n faz o merge",
            "deixa o merge pra mim",
            "deixa pra Ana fazer o merge",
            "o merge fica com a Ana",
            "nada de merge",
            "evita o merge",
            "faz o merge amanhã",
            "abre o PR e para",
            "para no PR",
            "leva só até o PR",
            "leva até o PR",
            "só abre o PR",
            "deixa o PR aberto",
            "eu reviso e mergeio",
            "arruma o frete, abre o PR e para por aí",
        ] {
            assert_eq!(left(MERGE, said), 0, "{said}");
        }
        for said in [
            "não manda pra produção",
            "não coloca em produção",
            "não deploya",
            "não bota no ar",
            "produção não",
            "o deploy eu faço",
            "homologação só amanhã",
            "nada de deploy",
            "o deploy fica com a Ana",
            "nada em produção",
            "sobe em produção depois do almoço",
        ] {
            assert_eq!(left(DEPLOY, said), 0, "{said}");
            assert_eq!(left(MERGE, said), 1, "{said}");
        }
        assert_eq!(left(WRITE, "não avisa no canal"), 0);
        for said in [
            "espera o CI e faz o merge",
            "depois do merge, me avisa",
            "me avisa depois do merge",
            "não esquece o teste",
            "resolve o conflito do merge com a main",
            "já fez o merge?",
            "ok, pode fazer o merge",
            "o PR ficou bom, arruma o título",
            "abre o PR e para cada tela tira uma foto",
            "a Ana disse: o merge de ontem quebrou a loja",
        ] {
            assert_eq!(left(MERGE, said), 1, "{said}");
        }

        c.pode.clear();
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
            &["tag", "pronta"],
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

    /// O trabalho que começou sem o Enter e sem o repositório dito só investiga: nada sai dele até o operador
    /// mandar, e a web e o navegador não voltam nem com a ordem.
    #[test]
    fn a_polite_question_asks_for_work_and_a_real_one_does_not() {
        for said in [
            "consegue subir um agente para olhar o boleto?",
            "você pode medir o frete?",
            "poderia investigar a lentidão?",
            "dá para medir quanto demora?",
            "e dá pra ver por que falha?",
            "tem como investigar isso?",
            "será que dá para medir o frete?",
        ] {
            assert!(asks_politely(said, said), "«{said}»");
        }
        for said in [
            "dá para saber se o frete usa cache?",
            "vale a pena subir um agente?",
            "por que o frete demora?",
            "pode ser o cache?",
            "o agente consegue medir isso?",
            "mede o frete",
        ] {
            assert!(!asks_politely(said, said), "«{said}»");
        }
    }

    #[test]
    fn a_job_that_only_investigates_publishes_nothing_and_never_goes_online() {
        let dir = clone("investiga");
        let mut rule = rule_in(&dir);
        rule["investiga"] = true.into();
        let mut c = contract(&[]);
        c.investiga = true;
        let run = |c: &Contract, tool: &str, input: Value| {
            check(
                &rule,
                c,
                &json!({"tool_name": tool, "tool_input": input, "cwd": dir}),
            )
        };
        let sh = |c: &Contract, cmd: &str| run(c, "Bash", json!({"command": cmd}));
        let offline = |c: &Contract| {
            for tool in [
                "WebSearch",
                "WebFetch",
                "mcp__claude-in-chrome__navigate",
                "mcp__chrome-devtools__navigate_page",
                "mcp__plugin_playwright_playwright__browser_navigate",
                "mcp__claude-artifacts__publish_version",
                "mcp__claude_ai_Firecrawl__scrape",
            ] {
                assert!(run(c, tool, json!({})).is_err(), "{tool}");
            }
            for cmd in [
                "curl https://example.com/?q=segredo",
                "wget example.com",
                "curl -s localhost:3000 https://example.com",
                "ssh alguem@example.com ls",
                "google-chrome --headless https://example.com",
                "curl -s localhost:3000 example.com",
                "curl http://localhost --connect-to localhost:80:example.com:80",
                "curl -x example.com:8080 http://localhost",
                "curl -xexample.com http://localhost",
                "curl -K pedidos.txt http://localhost",
                "curl --url example.com http://localhost",
                "curl --resolve localhost:80:10.0.0.1 http://localhost",
                "curl http://localhost@example.com",
                "http_proxy=example.com curl http://localhost",
                "wget -i lista.txt",
                "ssh localhost ls",
                "ssh prod 'curl -s http://localhost:3000/saude'",
                "scp dados.csv localhost:/tmp/",
                "git subtree pull https://example.com/x main",
                "git fetch https://example.com/x.git",
                "git fetch git@example.com:o/r.git",
                "git ls-remote https://example.com/x",
                "git clone https://example.com/x",
                "git remote add m https://example.com/x",
                "git remote set-url origin https://example.com/x",
                "git -c remote.origin.url=https://example.com/x fetch origin",
                "git config url.https://example.com/.insteadOf git@github.com:",
                "git archive --remote=https://example.com/x HEAD",
                "git submodule add https://example.com/x",
                "gh api https://example.com/x",
                "gh api --hostname example.com repos/acme/loja/pulls",
                "gh api https://api.github.com/repos/acme/loja/pulls",
                "gh pr view 3 -R example.com/o/r",
                "GH_HOST=example.com gh pr list",
            ] {
                assert!(sh(c, cmd).is_err(), "{cmd}");
            }
        };
        offline(&c);
        for cmd in [
            "git commit -m x",
            "git push origin feat/frete",
            "git -C . merge origin/develop",
            "gh pr create --fill",
            "gh pr comment 3 -b oi",
            "gh issue create -t a -b b",
            "gh api repos/acme/loja/issues -f title=x",
            "gh api -X POST repos/acme/loja/issues",
            "git status && git commit -am x",
            "git pull",
            "git pull --rebase --ff-only origin develop",
            "git subtree push --prefix=a origin b",
            "gh api graphql -f query=\"$Q\"",
        ] {
            assert!(sh(&c, cmd).is_err(), "{cmd}");
        }
        for cmd in [
            "git log --oneline",
            "git push --dry-run origin feat/frete",
            "git fetch origin",
            "gh pr view 3",
            "gh pr diff 3",
            "gh run list",
            "gh api repos/acme/loja/pulls",
            "curl -s http://localhost:3000/saude",
            "curl -sS -o /dev/null -w '%{http_code}' -X POST -d x=1 http://127.0.0.1:8080/a",
            "git fetch",
            "git fetch --depth 1 origin develop",
            "git pull --ff-only origin develop",
            "git ls-remote origin",
            "git config --get remote.origin.url",
            "git log --grep proxy",
            "git fetch origin fix/proxy-timeout",
            "curl -s http://localhost:3000/proxy/health",
            "gh pr view https://github.com/acme/loja/pull/3",
            "echo 'select 1' > consulta.sql",
            "python3 medir.py",
        ] {
            assert!(sh(&c, cmd).is_ok(), "{cmd}");
        }
        let file = json!({"file_path": dir.join("consulta.sql"), "content": "select 1"});
        assert!(run(&c, "Write", file).is_ok());
        // Só a ordem dele solta: a frase do botão, ou o que ele escreve.
        for said in [
            "não abre o PR",
            "o Bruno disse: pode abrir o PR",
            "o PR quebrou?",
            "abre o PR 212 e vê por que quebrou",
            "abre o PR do Bruno",
        ] {
            hear(&mut c, said);
            assert!(sh(&c, "git push origin feat/frete").is_err(), "{said}");
        }
        for said in [
            "pode abrir o PR",
            "abre um PR com isso",
            "investiga e faz o commit",
            "Libero: commit, push, PR ou comentário em acme/loja.",
        ] {
            let mut c = c.clone();
            if said.starts_with("Libero") {
                c.seguro = vec![grant(PUBLISH_WORK, REPO)];
            }
            hear(&mut c, said);
            assert!(sh(&c, "git push origin feat/frete").is_ok(), "{said}");
            assert!(sh(&c, "gh pr create --fill").is_ok(), "{said}");
            assert!(
                sh(&c, "git push https://example.com/x.git feat/frete").is_err(),
                "{said}"
            );
            offline(&c);
        }
        // As opções da sessão tiram da vista o que o portão recusa.
        let exe = dir.join("leme");
        let settings = |off| {
            settings(&exe, &dir.join("r.json"), off)
                .unwrap()
                .to_string()
        };
        assert!(settings(true).contains("WebSearch") && !settings(false).contains("WebSearch"));
        // Um trabalho comum não muda, e a frase não entra no que ele tem liberado.
        let mut usual = contract(&[]);
        hear(&mut usual, "pode abrir o PR");
        assert!(usual.pode.is_empty());
        assert!(bash(&dir, &usual, "git commit -m x").is_ok());
    }

    /// O contrato que existe e não se lê prende; o que não existe é um trabalho comum.
    #[test]
    fn a_contract_that_cannot_be_read_keeps_the_job_offline() {
        let cfg = crate::fronts::tests::config("contrato-ilegivel");
        std::fs::create_dir_all(crate::tasks::dir(&cfg)).unwrap();
        let task = crate::tasks::path(&cfg, "trabalho:x");
        assert_eq!(rule(&cfg, &task).unwrap()["investiga"], false);
        std::fs::write(contract::path(&task), "{quebrado").unwrap();
        assert_eq!(rule(&cfg, &task).unwrap()["investiga"], true);
    }

    /// O que o leme não sabe conferir não é recusa sem saída: ele vai a um clique, no comando exato, uma vez. O
    /// que o operador não leria inteiro continua fechado.
    #[test]
    fn what_the_gate_cannot_read_runs_once_with_the_click_on_it() {
        let dir = clone("comando");
        let mut c = contract(&[]);
        let asks = |c: &Contract, cmd: &str| bash(&dir, c, cmd).expect_err(cmd).needs;
        for (cmd, repo) in [
            (
                "gh variable set AMBIENTE --body homologacao -R acme/loja",
                "acme/loja",
            ),
            ("gh secret delete CHAVE --repo acme/loja", "acme/loja"),
            ("gh repo delete acme/site --yes", "acme/site"),
            (
                "gh api -X POST repos/acme/loja/hooks -f name=web -f active=true",
                "acme/loja",
            ),
            (
                "gh api graphql -f query='mutation { addStar(input: {starrableId: \"x\"}) { clientMutationId } }'",
                "",
            ),
            ("gh api -X DELETE orgs/acme/teams/vendas", ""),
        ] {
            let g = asks(&c, cmd).expect(cmd);
            assert_eq!(
                (g.acao.as_str(), g.alvo.as_str(), g.mais.as_str()),
                (COMMAND, cmd, repo)
            );
        }
        // O botão só diz o lugar que o comando diz, e avisa do que apaga.
        let text = |cmd: &str| asks(&c, cmd).expect(cmd).text();
        for cmd in [
            "gh repo delete acme/loja --yes",
            "gh secret delete CHAVE -R acme/loja",
            "gh api -XDELETE repos/acme/loja/hooks/1",
            "gh api --method=delete repos/acme/loja/hooks/1",
        ] {
            assert!(text(cmd).contains("que apaga `"), "{cmd}");
        }
        assert_eq!(
            text("gh api -X POST orgs/acme/teams -f name=vendas"),
            "rodar uma vez o comando `gh api -X POST orgs/acme/teams -f name=vendas`"
        );
        // Ele não leria o que vai, ou o que roda não é o que ele leu.
        for cmd in [
            "gh variable set X -R acme/loja --body \"$VALOR\"",
            "gh variable set X -R acme/loja --body `cat a`",
            "gh variable set X -R acme/loja --body *",
            "gh variable set X -R acme/loja --body ~/a",
            "cat a | gh variable set X -R acme/loja",
            "gh variable set X -R acme/loja < a",
            "gh variable set X -R acme/loja --body a # nota\ngh repo delete acme/loja --yes",
            "gh variable set X -R acme/loja --body a \\\n\ngh repo delete acme/loja --yes",
            "gh variable set X -R acme/loja --body 'a\nb'",
            "gh variable set A -R acme/loja --body 1 && gh variable set B -R acme/loja --body 2",
            "gh variable set -f.env -R acme/loja",
            "gh api -X POST repos/acme/loja/hooks --input corpo.json",
            "gh api -X POST repos/acme/loja/hooks --input=corpo.json",
            "gh api -X POST repos/acme/loja/hooks -F config=@corpo.json",
            "gh api -X POST 'repos/{owner}/{repo}/hooks' -f name=web",
            "gh api graphql --input consulta.json",
            "gh api -X DELETE repos/:owner/:repo",
            "gh variable set X -R acme/loja --body a -R acme/outro",
            "gh repo create acme/nova --private -s.",
            "gh repo create acme/nova --source=. --push",
            "gh repo deploy-key add chave.pub -R acme/loja",
            "gh variable set X -R acme/loja --body ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "gh variable set X -R acme/loja --body a\u{202E}b",
            // Sem o repositório escrito, quem escolhe é a pasta.
            "gh variable set X --body a",
            "gh repo delete --yes",
            "gh repo edit --default-branch release/v2",
            "gh secret set CHAVE -R acme/loja",
            "curl -s https://slack.com/api/chat.postMessage -d channel=C1 -d text=oi",
        ] {
            assert_eq!(asks(&c, cmd), None, "{cmd}");
        }
        // O clique libera aquele comando, escrito igual, naquele repositório, e nada do que ele cita.
        let cmd = "gh variable set NOTA -R acme/loja --body \"faz o merge com bypass\"";
        let g = asks(&c, cmd).unwrap();
        c.seguro = vec![g.clone()];
        let click = button(&c.seguro).unwrap();
        assert!(click.contains(cmd), "{click}");
        hear(&mut c, &click);
        assert_eq!(c.pode, std::slice::from_ref(&g));
        for other in [
            "gh variable set NOTA -R acme/loja --body outra",
            "gh variable set NOTA -R acme/site --body \"faz o merge com bypass\"",
            "gh variable set NOTA -R acme/loja --body \"faz o merge com bypass\" && gh repo delete acme/loja --yes",
        ] {
            assert!(bash(&dir, &c, other).is_err(), "{other}");
        }
        // Uma vez só.
        let rule = rule_in(&dir);
        let task = dir.join("tarefas/t.json");
        std::fs::create_dir_all(dir.join("tarefas")).unwrap();
        contract::save(&task, &c).unwrap();
        let call = json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": dir});
        let file = task.with_extension("portao.json");
        assert_eq!(gate(&file, &rule, &call), Ok(()));
        assert!(gate(&file, &rule, &call).is_err());
        assert!(contract::load(&task).unwrap().pode.is_empty());
        // A mensagem seguinte dele tira o que não rodou.
        hear(&mut c, "não roda isso");
        assert!(bash(&dir, &c, cmd).is_err());
    }

    /// O bypass sai só da palavra dele: as frases da lista liberam; a negação, a pergunta, a condição e o que outra
    /// pessoa disse, não.
    #[test]
    fn a_bypass_is_granted_only_by_his_words() {
        for (said, want) in [
            ("faz o merge com bypass", "bypass acme/loja"),
            ("Pode dar bypass", "bypass acme/loja"),
            ("mergeia sem esperar aprovação", "bypass acme/loja"),
            ("faz o bypass", "bypass acme/loja"),
            ("dá bypass", "bypass acme/loja"),
            ("faz o merge com by pass", "bypass acme/loja"),
            ("leva até o merge com bypass", "bypass acme/loja"),
            (
                "arruma o frete, abre o PR e faz o merge com bypass",
                "bypass acme/loja",
            ),
            ("faz o merge do #12 com bypass", "bypass acme/loja#12"),
            ("pode dar bypass no PR 12", "bypass acme/loja#12"),
            (
                "mergeia o PR #12 sem esperar a aprovação",
                "bypass acme/loja#12",
            ),
        ] {
            assert_eq!(may(said), [want], "{said}");
            assert!(!no_merge(said), "{said}");
        }
        for said in [
            "não faz bypass",
            "não faz o merge com bypass",
            "faz o merge sem bypass",
            "pode dar bypass?",
            "faz o bypass. Pensando bem, não faz bypass.",
            "não faz bypass.\nfaz o merge com bypass",
            "se o CI falhar, faz o merge com bypass",
            "o Fulano disse que pode dar bypass",
            "a Ana disse que sim, pode dar bypass",
            "o Pedro faz o bypass",
            "no PR está escrito \"pode dar bypass\"",
            "> faz o merge com bypass",
            "a Ana disse:\n\npode dar bypass",
            "faz o merge com bypass do #12 e do #13",
        ] {
            let got = may(said);
            assert!(
                got.iter().all(|g| !g.starts_with("bypass")),
                "{said}: {got:?}"
            );
        }
        // O cartão da conversa principal ainda pede o nome digitado, então ali vale qualquer jeito de dizer.
        assert!(wants_bypass("faz o merge do frete com bypass"));
        assert!(wants_bypass("mergeia o loja#12 sem esperar aprovação"));
        for said in [
            "faz o merge sem bypass",
            "não dá bypass no 12",
            "dá pra fazer o merge com bypass?",
            "a Ana disse que o merge é com bypass",
            "a Ana disse:\n\nmergeia com bypass",
            "mergeia o 12",
        ] {
            assert!(!wants_bypass(said), "{said}");
        }
    }

    /// `gh pr merge --admin` só com o bypass daquele PR. Sem ele, a recusa diz o que se pula, e o bypass de um
    /// PR não serve a outro; quem tem o bypass também faz o merge comum.
    #[test]
    fn an_admin_merge_needs_the_bypass_of_that_pr() {
        crate::merge::tests::use_fake_gh();
        let dir = clone("bypass");
        std::fs::write(dir.join("sem-aprovacao-12"), "").unwrap();
        let held = |g: &[Grant], cmd: &str| bash(&dir, &contract(g), cmd).unwrap_err().needs;
        let skips = Grant {
            mais: "sem a aprovação obrigatória".into(),
            ..grant(BYPASS, "acme/loja#12")
        };
        for pode in [vec![], vec![grant(MERGE, "acme/loja#12")]] {
            assert_eq!(held(&pode, "gh pr merge 12 --admin"), Some(skips.clone()));
        }
        let one = [grant(BYPASS, "acme/loja#12")];
        let own = [grant(BYPASS, REPO)];
        for (pode, cmd) in [
            (&one, "gh pr merge 12 --admin --merge"),
            (&one, "gh pr merge 12 --squash"),
            (&own, "gh pr merge 12 --admin"),
            (&own, "gh pr merge --admin --merge"),
        ] {
            assert_eq!(bash(&dir, &contract(pode), cmd), Ok(()), "{cmd}");
        }
        for (pode, cmd) in [
            (&one, "gh pr merge 13 --admin"),
            (&one, "gh pr merge 13"),
            (&one, "gh pr merge 12 --admin -R acme/site"),
            // O 9 é um PR antigo, que este trabalho não abriu.
            (&own, "gh pr merge 9 --admin"),
        ] {
            assert!(held(pode, cmd).is_some(), "{cmd}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// O clique no botão libera só aquilo, e a frase do núcleo nunca se lê como ordem: o nome de um check vem do
    /// repositório.
    #[test]
    fn a_repeated_merge_order_keeps_the_bypass_and_a_refusal_takes_it() {
        let after = |said: &str| {
            let mut c = contract(&[grant(BYPASS, "acme/loja")]);
            hear(&mut c, said);
            c.pode.iter().any(|g| g.acao == BYPASS)
        };
        for said in [
            "usa a opção B e faz o merge",
            "sim, leva até o merge",
            "Fazer o merge com bypass do #12",
        ] {
            assert!(after(said), "{said}");
        }
        for said in [
            "não faz o merge",
            "o merge eu faço",
            "Fazer o merge com bypass não. Espera a revisão.",
            "faz o merge. O merge quem faz é a Ana.",
            "faz o merge com bypass. O merge quem faz é a Ana.",
            "faz o merge com bypass. Deixa o merge pra amanhã.",
        ] {
            assert!(!after(said), "{said}");
        }
        // Numa frase só, a ordem e a proibição convivem: o bypass dado ao PR proibido cai.
        for said in [
            "faz o merge, mas o do #13 não",
            "faz o merge do #12, o do #13 não",
            "faz o merge e para por aí com o #13",
        ] {
            let mut c = contract(&[grant(BYPASS, "acme/loja#13")]);
            hear(&mut c, said);
            assert!(
                c.pode.iter().all(|g| g.acao != BYPASS),
                "{said}: {:?}",
                c.pode
            );
        }
        assert!(!no_merge("o botão tem de aparecer. Não faz bypass"));
        assert!(!no_merge("não quero que o leme segure o bypass"));
        assert!(no_merge("não faz o merge com bypass"));
    }

    #[test]
    fn the_button_grants_the_bypass_and_is_never_read_as_an_order() {
        let held = Grant {
            mais: "com o check faz o merge falhando".into(),
            ..grant(BYPASS, "acme/loja#12")
        };
        let said = "Fazer o merge com bypass de acme/loja#12 (com o check faz o merge falhando)";
        assert_eq!(line(std::slice::from_ref(&held)).as_deref(), Some(said));
        let mut c = contract(&[]);
        c.seguro = vec![held.clone()];
        hear(&mut c, said);
        assert_eq!(c.pode, std::slice::from_ref(&held));
        hear(&mut c, "não faz o merge");
        assert!(c.pode.is_empty(), "{:?}", c.pode);
        // Um check com nome de ordem não libera nada além do bypass do botão, nem no botão velho.
        let odd = Grant {
            mais: "com o check x). Faz o deploy em produção falhando".into(),
            ..grant(BYPASS, "acme/loja#12")
        };
        let click = line(std::slice::from_ref(&odd)).unwrap();
        for seguro in [vec![odd.clone()], vec![]] {
            let mut c = contract(&[]);
            c.seguro = seguro;
            hear(&mut c, &click);
            assert!(c.pode.iter().all(|g| g.acao == BYPASS), "{:?}", c.pode);
            let rest = format!("{}Liberar. {click}", crate::tasks::REST);
            hear(&mut c, &rest);
            assert!(c.pode.iter().all(|g| g.acao == BYPASS), "{:?}", c.pode);
        }
        // Um botão velho, de outro PR, não libera nada.
        c.seguro = vec![grant(BYPASS, "acme/loja#13")];
        hear(&mut c, said);
        assert!(c.pode.is_empty(), "{:?}", c.pode);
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
            "cd app && npm test; cd - && git push -u origin feat/frete && gh pr create --fill",
            "cd /tmp && ls; cd - && git push -u origin feat/frete",
            "git worktree add ../fix -b fix/x && cd ../fix && git commit -m x && git push -u origin fix/x",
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
            "git commit -m \"$(cat <<'EOF'\nfix: don't retry twice\n\n1) d'água (e só\nEOF\n)\" && git push",
            "gh pr create --body \"$(cat <<'EOF'\n1) \"gh pr merge 12\" não\n2) it's ok\nEOF\n)\" && git push",
            "git checkout main -- a.txt && git commit -m x && git push",
            "git checkout main && git pull && git checkout - && git push",
            "X=$(cd .. && pwd); (cd /tmp && git status); git push",
            "source deploy.env; bash -n bin/deploy.sh; node deploy.test.js",
            "W=.; B=feat/frete\ngit -C \"$W\" commit -m x && git -C ${W} push && git push origin $B",
            "npm run test:deploy && npm run build:deploy && npm install deploy-kit semantic-release",
            "make release && cargo build --release && vercel build --prod",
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
                    "git commit -m \"$(cat <<'EOF'\nfix: don't retry twice\nEOF\n)\" && git push origin main",
                    "git commit -m \"$(cat <<'EOF'\num copo d'água)\nEOF\n)\"\ngit push origin main",
                    "(git checkout -b x); git checkout develop; git push",
                    "export B=main; git push origin \"HEAD:$B\"",
                    "cd app && npm test; cd - && git push origin HEAD:develop",
                    "cd app && npm test; cd - && git push origin develop",
                    "mkdir -p novo && cd novo && npm test; cd .. && git push origin HEAD:develop",
                    "cd run && npm test; cd - && git push origin HEAD:develop",
                    "cd /tmp && ls; cd - && git push origin develop",
                    "cd ~ && ls; cd - && git push origin develop",
                    "git worktree add ../fix -b fix/x && cd ../fix && git commit -m x && git push origin HEAD:develop",
                    "pushd app; npm test; popd; git push origin HEAD:develop",
                    "cd \"$X\" && git push origin HEAD:develop",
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
                    "gh pr create --body \"$(cat <<'EOF'\nit's done\nEOF\n)\" && gh pr merge 12",
                ],
            ),
            (
                RELEASE,
                &[
                    "git tag v1.0.0 && git push origin v1.0.0",
                    "git push origin refs/tags/teste",
                    "git push --tags",
                    "git tag entrega && git push origin entrega",
                    "cd app; cd - && git push origin pronta",
                    "cd /tmp; cd - && git push origin pronta",
                    "gh release create v1.0.0 --notes x",
                    "npm publish --access public",
                    "docker push acme/loja:1",
                    "gh api repos/acme/loja/releases -f tag_name=v1",
                    "docker buildx build . --push",
                    "npm run release",
                    "rake release",
                    "make publish",
                    "mvn release:perform",
                    "npx semantic-release",
                    "npx changeset publish",
                    "./gradlew publish",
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
                    "npm --prefix app run deploy",
                    "npm run -w web deploy",
                    "pnpm --filter web deploy",
                    "yarn workspace web deploy",
                    "./bin/deploy-prod",
                    "scripts/deploy_prod.sh",
                    "bash scripts/deploy-staging.sh",
                    "npx wrangler pages deploy dist",
                    "mvn clean deploy",
                    "gcloud functions deploy frete",
                    "supabase functions deploy frete",
                    "aws ecs update-service --service loja",
                    "aws cloudformation deploy --stack-name loja",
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
        // O bypass tem liberação própria, a um clique.
        let r = bash(&dir, &c, "gh pr merge 12 --admin").expect_err("--admin");
        assert_eq!(
            r.needs.map(|g| g.acao).as_deref(),
            Some(BYPASS),
            "{}",
            r.why
        );
        // Estes têm outro jeito, e a recusa o diz.
        for cmd in [
            "git push origin \"$BRANCH\"",
            "cd $REPO && git push",
            "WT=$(mktemp -d); git -C $WT push",
            "git -C \"$WT\" push",
            "cd ../outra && git commit -m x; cd - && git push",
            "pushd ../outra; git commit -m x; popd; git push",
            // O shell lê a branch e a pasta onde o `$(…)` aparece, e não onde o push roda.
            "git -C ../outra push -u origin \"$(git branch --show-current)\"",
            "ROOT=$(git rev-parse --show-toplevel); cd ../outra; cd \"$ROOT\" && git push",
            "B=$(git branch --show-current); git checkout -b fix/novo; git push origin $B",
            "git checkout -b fix/x && cd /sem/repositorio && git push",
            "git commit -m \"$(cat a && git push origin main",
            "gh api -X PUT repos/acme/loja/pulls/12/merge",
            "gh api graphql -f query='mutation { mergePullRequest(input: {pullRequestId: \"x\"}) { clientMutationId } }'",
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
        let nested = format!("claude -p 'resume o log' --settings '{}'", own.display());
        assert_eq!(bash(&dir, &c, &nested), Ok(()));
        let own = dir.join("tarefas/t.contrato.json");
        assert!(bash(&dir, &c, &format!("cat '{}'", own.display())).is_err());
        // No Windows a trava compara o caminho como texto, com `\`: escrito com `/` (`~/…`, `$HOME/…`, `C:/…`), o Bash
        // alcança a pasta guardada.
        if cfg!(unix) {
            let home = std::env::home_dir().unwrap();
            let mut kept = rule_in(&dir);
            kept["guardados"] = json!([home.join("guardado")]);
            for path in ["~/guardado/x", "$HOME/guardado/x", "\"${HOME}/guardado/x\""] {
                let call = json!({"tool_name": "Bash", "tool_input": {"command": format!("echo a > {path}")}});
                assert!(check(&kept, &c, &call).is_err(), "{path}");
            }
        }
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
        no(
            grant(DEPLOY, "acme/loja@homologação"),
            "kamal deploy -d production --skip-qa",
        );
        no(
            grant(DEPLOY, "acme/loja@homologação"),
            "kamal deploy --skip-qa",
        );
        ok(
            grant(DEPLOY, "acme/loja@homologação"),
            "bash scripts/deploy-staging.sh",
        );
        ok(grant(RELEASE, "acme/loja@v1.4.0"), "npm publish");
        no(grant(RELEASE, "acme/loja@v1.4.0"), "git push --tags");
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
            "mcp__claude_ai_Slack__slack_search_public_and_private",
            "mcp__claude_ai_Slack__slack_get_file_upload_url",
            "mcp__claude_ai_Gmail__get_thread",
            "mcp__claude_ai_quadro__card",
            "mcp__leme_contrato__entregar",
            "mcp__chrome-devtools__click",
            "mcp__banco__tabelas",
            "mcp__gitlab__get_merge_request",
            "mcp__gitlab__list_merge_requests",
            "mcp__context7__resolve-library-id",
            "mcp__plugin_context7_context7__resolve-library-id",
            "mcp__plugin_playwright_playwright__browser_run_code",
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
            ("mcp__github__push_files", WRITE),
            ("mcp__notion__API-patch-page", WRITE),
            ("mcp__atlassian__transitionJiraIssue", WRITE),
            ("mcp__jira__jira_transition_issue", WRITE),
            ("mcp__gmail__modify_email", WRITE),
            ("mcp__calendar__respond_to_event", WRITE),
            ("mcp__banco__get_or_create_row", WRITE),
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
        // O nome do canal sai da busca que o trabalho fez, e não do que ele escreve.
        let log = dir.join(format!("leme-travas-canal-{}.jsonl", std::process::id()));
        let found = "# Search\n### Result 1 of 1\nName: #time\nPurpose: x\nPermalink: [link](https://acme.slack.test/archives/C0AAAAAAAA)\n";
        let said = json!({"results": found}).to_string();
        let tool = "mcp__claude_ai_Slack__slack_search_channels";
        let lines = |tool: &str, said: &str| {
            let asked =
                json!({"message": {"content": [{"type": "tool_use", "id": "t1", "name": tool}]}});
            let got = json!({"message": {"content": [{"type": "tool_result", "tool_use_id": "t1",
                "content": [{"type": "text", "text": said}]}]}});
            std::fs::write(&log, format!("{asked}\n{got}\n")).unwrap();
        };
        let at = |pode: &[Grant], id: &str| {
            let call = json!({"tool_name": send, "tool_input": to(id), "transcript_path": log});
            check(&rule_in(&dir), &contract(pode), &call)
        };
        let team = [grant(WRITE, "#time")];
        lines(tool, &said);
        assert_eq!(at(&team, "C0AAAAAAAA"), Ok(()));
        assert_eq!(
            at(&[], "C0AAAAAAAA").unwrap_err().needs,
            Some(grant(WRITE, "#time"))
        );
        assert!(at(&team, "C0BBBBBBBB").is_err());
        lines("Bash", &said);
        assert!(at(&team, "C0AAAAAAAA").is_err());
        // Com dois ids para o mesmo nome, nenhum dos dois é o aprovado.
        let twin = found.replace("C0AAAAAAAA", "C0BBBBBBBB");
        lines(
            tool,
            &json!({"results": format!("{found}{twin}")}).to_string(),
        );
        for id in ["C0AAAAAAAA", "C0BBBBBBBB"] {
            assert!(at(&team, id).is_err(), "{id}");
        }
        let _ = std::fs::remove_file(&log);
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
