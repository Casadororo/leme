//! As regras de trabalho: as que vêm com o leme (`STANDARD`) e o que o operador mudou nelas, em
//! `regras.toml` na pasta da configuração. O arquivo guarda só o que é dele, então uma versão nova do
//! leme troca o texto das padrão sem tocar no que ele mudou, e voltar ao padrão é apagar a linha.
//!
//! Quem muda é o operador: pela tela de configurações (`In::Rule`) ou pela conversa (`mudar_regra`, só
//! com as palavras dele no turno). Elas dizem como o trabalho é feito e não afrouxam nada: os níveis de
//! ação, o Enter e os portões continuam no código (`actions.rs`, `.claude/rules/seguranca.md`).
//!
//! As de `ENFORCED` o núcleo cumpre sozinho enquanto valem no texto padrão (a cópia em
//! `agents::launch`, a limpeza em `agents::sweep`). Com o texto do operador, o núcleo sai do caminho,
//! porque não sabe o que o texto novo pede, e quem segue é o trabalho, que o lê no briefing.

use crate::Res;
use crate::config::{Backend, Config};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "regras.toml";
pub const COPY: &str = "copia";
pub const CLEAN: &str = "limpeza";

/// O id, o nome e o texto de cada regra padrão. O operador as lê na tela e os trabalhos, no briefing.
pub const STANDARD: [(&str, &str, &str); 4] = [
    (
        "pr",
        "Um trabalho por PR",
        "O que termina num PR é um trabalho próprio, um por PR, do começo ao fim. Ele pode usar \
         ajudantes para procurar, ler e conferir, mas a mudança, o commit e o PR são dele.",
    ),
    (
        COPY,
        "Cada trabalho na sua cópia",
        "O trabalho roda dentro da pasta do repositório, numa cópia só dele, e nunca numa pasta \
         temporária. Se o repositório tem um jeito próprio de separar os trabalhos, vale o dele.",
    ),
    (
        "modelo",
        "O modelo de cada trabalho",
        "Todo trabalho começa com o modelo e o esforço do tipo dele, ditos na hora, e nunca com os \
         que a conta tiver por padrão. Vale também para os ajudantes.",
    ),
    (
        CLEAN,
        "O leme limpa o que abriu",
        "Quando o PR é mergeado ou fechado, ou um dia depois de um trabalho que acabou sem PR, o leme \
         encerra o trabalho e tira a cópia dele. Só o que ele mesmo abriu, e nunca uma mudança que \
         ainda não foi enviada.",
    ),
];

/// As que o núcleo cumpre sozinho no texto padrão.
const ENFORCED: [&str; 2] = [COPY, CLEAN];

/// Os tipos de trabalho (`config::TASKS`), como a tela os explica.
const KINDS: [(&str, &str, &str); 4] = [
    (
        "entender",
        "Entender",
        "Ler e explicar. A pesquisa usa este.",
    ),
    (
        "planejar",
        "Planejar",
        "Desenhar uma mudança antes de fazer.",
    ),
    (
        "implementar",
        "Implementar",
        "Mudar o código, do pedido ao PR.",
    ),
    ("revisar", "Revisar", "Conferir ou testar o PR de alguém."),
];

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// O tamanho de uma regra e quantas o operador acrescenta: tudo vai em cada trabalho.
const TEXT_MAX: usize = 600;
const OWN_MAX: usize = 20;

/// O `regras.toml`: só o que o operador mudou.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct File {
    /// O id de uma padrão com o texto dele (vazio: desligada), ou uma regra só dele (`sua-1`).
    regras: BTreeMap<String, String>,
    modelos: BTreeMap<String, Model>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Model {
    #[serde(skip_serializing_if = "Option::is_none")]
    modelo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    esforco: Option<String>,
}

/// Uma regra como a tela a mostra.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Rule {
    pub id: String,
    pub name: String,
    /// O texto que vale; vazio, o operador a desligou. Num tipo de trabalho, o que ele é.
    pub text: String,
    /// É do operador (mudada, desligada ou só dele), e não a padrão.
    pub mine: bool,
    /// O que volta com «voltar ao padrão»; sem ele, a regra é só do operador.
    pub standard: Option<String>,
    /// O que muda com o texto do operador numa regra que o núcleo cumpria.
    pub note: Option<String>,
    /// Só num tipo de trabalho: o modelo e o esforço dele.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A troca que o operador pediu. Sem `text`, `model` nem `effort`, a regra volta ao padrão (ou sai, se
/// é só dele). `text` vazio desliga; `id` vazio cria uma regra dele.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct RuleChange {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub effort: Option<String>,
}

fn read(dir: &Path) -> Res<File> {
    let path = dir.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(s) => Ok(toml::from_str(&s).map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
        Err(e) => Err(format!("{}: {e}", path.display()).into()),
    }
}

/// O arquivo que não se lê vale como nenhum, com o aviso no stderr; `apply` não grava por cima dele.
fn load(cfg: &Config) -> File {
    read(&cfg.conf_dir).unwrap_or_else(|e| {
        eprintln!("leme: {e}; valem as regras padrão");
        File::default()
    })
}

fn kind(id: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    KINDS.iter().find(|(k, ..)| *k == id)
}

fn standard(id: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    STANDARD.iter().find(|(k, ..)| *k == id)
}

/// A regra vale no texto padrão: o núcleo a cumpre. Com um arquivo que não se lê, não: ele pode ter a
/// mudança do operador, e na dúvida o núcleo não apaga nada nem escolhe a pasta.
pub fn enforced(cfg: &Config, id: &str) -> bool {
    ENFORCED.contains(&id) && read(&cfg.conf_dir).is_ok_and(|f| !f.regras.contains_key(id))
}

/// O modelo e o esforço que o operador escolheu para um tipo de trabalho, por cima dos do
/// `config.toml`. No `agy` os nomes são outros, e o trabalho está desligado: nada.
pub fn model(cfg: &Config, kind: &str) -> (Option<String>, Option<String>) {
    if cfg.backend == Backend::Agy {
        return (None, None);
    }
    let m = load(cfg).modelos.remove(kind).unwrap_or_default();
    (m.modelo, m.esforco)
}

fn effort_word(e: &str) -> &str {
    match e {
        "low" => "baixo",
        "medium" => "médio",
        "high" => "alto",
        "xhigh" => "muito alto",
        "max" => "máximo",
        e => e,
    }
}

/// «Opus, esforço muito alto».
fn say(model: &str, effort: &str) -> String {
    let mut c = model.chars();
    let name: String = c
        .next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect());
    format!("{name}, esforço {}", effort_word(effort))
}

/// As regras que valem agora: as padrão, os tipos de trabalho e as que são só do operador.
pub fn list(cfg: &Config) -> Vec<Rule> {
    let f = load(cfg);
    let mut out: Vec<Rule> = STANDARD
        .iter()
        .map(|(id, name, text)| {
            let mine = f.regras.get(*id);
            Rule {
                id: (*id).into(),
                name: (*name).into(),
                text: mine.map_or(*text, String::as_str).into(),
                mine: mine.is_some(),
                standard: Some((*text).into()),
                note: (mine.is_some() && ENFORCED.contains(id)).then(|| {
                    "No padrão, o leme cuida disto sozinho. Com a sua mudança, não.".into()
                }),
                model: None,
                effort: None,
            }
        })
        .collect();
    if cfg.backend == Backend::Claude {
        out.extend(cfg.tasks.iter().filter_map(|(id, model, effort)| {
            let (_, name, text) = kind(id)?;
            let mine = f.modelos.get(id);
            let pick = |v: Option<&String>, base: &String| Some(v.unwrap_or(base).clone());
            Some(Rule {
                id: id.clone(),
                name: (*name).into(),
                text: (*text).into(),
                mine: mine.is_some(),
                standard: Some(say(model, effort)),
                note: None,
                model: pick(mine.and_then(|m| m.modelo.as_ref()), model),
                effort: pick(mine.and_then(|m| m.esforco.as_ref()), effort),
            })
        }));
    }
    out.extend(
        f.regras
            .iter()
            .filter(|(id, _)| standard(id).is_none())
            .map(|(id, text)| Rule {
                id: id.clone(),
                name: "Regra sua".into(),
                text: text.clone(),
                mine: true,
                standard: None,
                note: None,
                model: None,
                effort: None,
            }),
    );
    out
}

/// A linha de um tipo de trabalho: «Implementar: Opus, esforço alto».
fn kind_line(r: &Rule) -> Option<String> {
    let (m, e) = (r.model.as_deref()?, r.effort.as_deref()?);
    Some(format!("{}: {}", r.name, say(m, e)))
}

/// As regras no prompt da conversa, com o id de cada uma, para ela poder mudar a certa.
pub fn for_chat(cfg: &Config) -> String {
    let mut out = String::from(
        "\n## Regras de trabalho\n\nComo o operador quer os trabalhos, as análises e as pesquisas que \
         você abre; elas já vão com cada um. Quando ele disser que muda uma («a partir de agora…», \
         «não faz mais…», «volta ao padrão»), mude com `mudar_regra` e siga a nova. Regra nenhuma \
         dispensa o Enter dele nem libera o que o leme bloqueia.\n\n",
    );
    for r in list(cfg) {
        let whose = if r.mine { "dele" } else { "padrão" };
        let text = match kind_line(&r) {
            Some(l) => l,
            None if r.text.is_empty() => format!("{}: desligada", r.name),
            None if r.standard.is_none() => r.text.clone(),
            None => format!("{}: {}", r.name, r.text),
        };
        out += &format!("- `{}` ({whose}) {text}\n", r.id);
    }
    out
}

/// As regras no briefing de um trabalho, de uma análise e de uma pesquisa (`reads`: as duas só leem),
/// sem as desligadas.
pub fn for_work(cfg: &Config, reads: bool) -> String {
    let rules = list(cfg);
    let mut out = String::from(
        "\n## Regras de trabalho do operador\n\nValem aqui. Não autorizam nada que o pedido não \
         autoriza nem passam por cima de uma recusa.",
    );
    if reads {
        out += " As que falam de PR, de cópia e de limpeza são dos trabalhos que mudam o código: aqui \
                você só segue as outras.";
    }
    out += "\n\n";
    for r in rules
        .iter()
        .filter(|r| r.model.is_none() && !r.text.is_empty())
    {
        match r.standard {
            Some(_) => out += &format!("- **{}.** {}\n", r.name, r.text),
            None => out += &format!("- {}\n", r.text),
        }
    }
    let kinds: Vec<String> = rules.iter().filter_map(kind_line).collect();
    if !kinds.is_empty() {
        out += &format!("- Os modelos por tipo: {}.\n", kinds.join("; "));
    }
    out
}

/// Confere a troca e diz, numa frase, o que ela faz. É o texto do cartão e o da resposta.
pub fn check(cfg: &Config, ch: &RuleChange) -> Res<String> {
    let rules = list(cfg);
    let back = ch.text.is_none() && ch.model.is_none() && ch.effort.is_none();
    if ch.id.is_empty() {
        let text = clean(ch.text.as_deref().unwrap_or_default())?;
        if text.is_empty() {
            return Err("falta o texto da regra nova".into());
        }
        if rules.iter().filter(|r| r.standard.is_none()).count() >= OWN_MAX {
            return Err(format!("já há {OWN_MAX} regras suas: tire uma antes").into());
        }
        return Ok(format!("Regra nova: {text}"));
    }
    let Some(r) = rules.iter().find(|r| r.id == ch.id) else {
        let known: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
        return Err(format!(
            "não há a regra «{}»; as que há: {}",
            ch.id,
            known.join(", ")
        )
        .into());
    };
    if let (Some(model), Some(effort)) = (&r.model, &r.effort) {
        if ch.text.is_some() {
            return Err(format!("«{}» só muda de modelo e de esforço", r.name).into());
        }
        if back {
            let standard = r.standard.as_deref().unwrap_or_default();
            return Ok(format!("{} volta ao padrão: {standard}", r.name));
        }
        let m = ch.model.as_deref().unwrap_or(model);
        let e = ch.effort.as_deref().unwrap_or(effort);
        // O nome vai para a linha de comando do CLI: só cara de nome de modelo.
        if m.is_empty()
            || m.len() > 60
            || !m.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !m
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._[]".contains(c))
        {
            return Err(format!("«{m}» não é um nome de modelo").into());
        }
        if !EFFORTS.contains(&e) {
            return Err(format!("o esforço é um destes: {}", EFFORTS.join(", ")).into());
        }
        return Ok(format!("{}: {}", r.name, say(m, e)));
    }
    if ch.model.is_some() || ch.effort.is_some() {
        return Err(
            "modelo e esforço mudam por tipo de trabalho: entender, planejar, implementar ou \
                    revisar"
                .into(),
        );
    }
    match (&ch.text, &r.standard) {
        (None, Some(text)) => Ok(format!("«{}» volta ao padrão: {text}", r.name)),
        (None, None) => Ok(format!("Tirar a sua regra: {}", r.text)),
        (Some(t), _) => match clean(t)?.as_str() {
            "" if r.standard.is_none() => Ok(format!("Tirar a sua regra: {}", r.text)),
            "" => Ok(format!("«{}» desligada", r.name)),
            t if r.standard.is_none() => Ok(format!("Regra sua: {t}")),
            t => Ok(format!("«{}»: {t}", r.name)),
        },
    }
}

/// Os argumentos da proposta de uma troca: ela, o nome da regra e a frase que o cartão mostra.
pub fn proposal(cfg: &Config, ch: &RuleChange) -> Res<serde_json::Value> {
    let said = check(cfg, ch)?;
    let name = list(cfg)
        .into_iter()
        .find(|r| r.id == ch.id)
        .map_or("Regra nova".into(), |r| r.name);
    Ok(serde_json::json!({"mudanca": ch, "regra": name, "texto": said}))
}

/// Executa a proposta aprovada.
pub fn run(cfg: &Config, args: &serde_json::Value) -> Res<crate::actions::Done> {
    let ch: RuleChange = serde_json::from_value(args["mudanca"].clone())?;
    Ok(crate::actions::Done::new(apply(cfg, &ch)?, None))
}

/// O texto de uma regra numa linha só, redigido e dentro do limite.
fn clean(text: &str) -> Res<String> {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > TEXT_MAX {
        return Err(format!("a regra tem mais de {TEXT_MAX} caracteres: diga o essencial").into());
    }
    Ok(crate::redact::redact(&one).into_owned())
}

/// Faz a troca e devolve a frase de `check`.
// ponytail: ler, mudar e gravar sem trava; a tela e a conversa mudarem uma regra no mesmo milissegundo
// perderia uma das duas. Uma trava de arquivo resolve, se um dia acontecer.
pub fn apply(cfg: &Config, ch: &RuleChange) -> Res<String> {
    let said = check(cfg, ch)?;
    let mut f = read(&cfg.conf_dir)?;
    let text = ch.text.as_deref().map(clean).transpose()?;
    if kind(&ch.id).is_some() {
        if ch.model.is_none() && ch.effort.is_none() {
            f.modelos.remove(&ch.id);
        } else {
            let m = f.modelos.entry(ch.id.clone()).or_default();
            m.modelo = ch.model.clone().or(m.modelo.take());
            m.esforco = ch.effort.clone().or(m.esforco.take());
        }
    } else if ch.id.is_empty() {
        let id = (1..)
            .map(|n| format!("sua-{n}"))
            .find(|id| !f.regras.contains_key(id))
            .expect("sempre há um número livre");
        f.regras.insert(id, text.unwrap_or_default());
    } else {
        // Salvar o texto padrão como ele é não faz dele uma regra do operador.
        let same = standard(&ch.id).is_some_and(|(_, _, t)| text.as_deref() == Some(*t));
        let gone = standard(&ch.id).is_none() && text.as_deref() == Some("");
        match text {
            Some(t) if !same && !gone => f.regras.insert(ch.id.clone(), t),
            _ => f.regras.remove(&ch.id),
        };
    }
    save(&cfg.conf_dir, &f)?;
    Ok(said)
}

/// Por um arquivo ao lado e um `rename`, 0600: nunca fica pela metade.
fn save(dir: &Path, f: &File) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
    let mut out = crate::platform::open_private(
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true),
        &tmp,
    )?;
    out.write_all(toml::to_string(f)?.as_bytes())?;
    out.sync_all()?;
    std::fs::rename(&tmp, dir.join(FILE))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    fn change(id: &str) -> RuleChange {
        RuleChange {
            id: id.into(),
            ..Default::default()
        }
    }

    fn text(id: &str, text: &str) -> RuleChange {
        RuleChange {
            text: Some(text.into()),
            ..change(id)
        }
    }

    fn rule(cfg: &Config, id: &str) -> Rule {
        list(cfg).into_iter().find(|r| r.id == id).unwrap()
    }

    /// Sem arquivo, valem as padrão, na conversa e nos trabalhos. O que o operador muda vale na
    /// leitura seguinte, o arquivo guarda só isso (uma versão nova troca as outras) e voltar ao
    /// padrão apaga.
    #[test]
    fn the_file_keeps_only_what_the_operator_changed() {
        let cfg = config("regras-arquivo");
        for (_, name, t) in STANDARD {
            assert!(for_chat(&cfg).contains(&format!("(padrão) {name}: {t}")));
            assert!(for_work(&cfg, false).contains(&format!("- **{name}.** {t}\n")));
        }
        assert!(list(&cfg).iter().all(|r| !r.mine));
        assert!(enforced(&cfg, COPY) && enforced(&cfg, CLEAN));

        apply(&cfg, &text(COPY, "Trabalhe direto na pasta,\n  sem cópia.")).unwrap();
        apply(&cfg, &text("pr", "")).unwrap();
        apply(&cfg, &text("", "Responda em inglês no PR.")).unwrap();
        let r = rule(&cfg, COPY);
        assert_eq!(
            (r.text.as_str(), r.mine),
            ("Trabalhe direto na pasta, sem cópia.", true)
        );
        assert!(r.note.is_some() && !enforced(&cfg, COPY) && enforced(&cfg, CLEAN));
        let (chat, work) = (for_chat(&cfg), for_work(&cfg, false));
        assert!(chat.contains("`copia` (dele)") && chat.contains("Um trabalho por PR: desligada"));
        assert!(
            !work.contains("Um trabalho por PR") && work.contains("- Responda em inglês no PR.\n")
        );

        let file = std::fs::read_to_string(cfg.conf_dir.join(FILE)).unwrap();
        for (id, _, t) in STANDARD {
            assert!(!file.contains(t), "{id} padrão gravada: {file}");
        }
        assert!(!file.contains(CLEAN) && !file.contains("opus"), "{file}");

        // Voltar ao padrão, tirar a dele, e salvar o texto padrão como ele é: nada dele sobra.
        apply(&cfg, &change(COPY)).unwrap();
        apply(&cfg, &change("sua-1")).unwrap();
        apply(&cfg, &text("pr", STANDARD[0].2)).unwrap();
        assert!(list(&cfg).iter().all(|r| !r.mine), "{:#?}", list(&cfg));
        assert!(enforced(&cfg, COPY));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O modelo de um tipo: só o que o operador disse muda, e o que vai para a linha de comando tem
    /// cara de nome de modelo e de esforço.
    #[test]
    fn a_kind_changes_only_its_model_and_effort() {
        let cfg = config("regras-modelo");
        let standard = rule(&cfg, "implementar");
        let pick = |model: Option<&str>, effort: Option<&str>| RuleChange {
            model: model.map(String::from),
            effort: effort.map(String::from),
            ..change("implementar")
        };
        let said = apply(&cfg, &pick(Some("opus"), None)).unwrap();
        assert!(said.starts_with("Implementar: Opus, esforço "), "{said}");
        let r = rule(&cfg, "implementar");
        assert_eq!(
            (r.model.as_deref(), &r.effort),
            (Some("opus"), &standard.effort)
        );
        assert_eq!(model(&cfg, "implementar"), (Some("opus".into()), None));
        assert_eq!(model(&cfg, "revisar"), (None, None));
        apply(&cfg, &pick(None, Some("max"))).unwrap();
        assert_eq!(
            model(&cfg, "implementar"),
            (Some("opus".into()), Some("max".into()))
        );

        for bad in ["--dangerously-skip-permissions", "opus --x", "", "a/b"] {
            assert!(apply(&cfg, &pick(Some(bad), None)).is_err(), "{bad}");
        }
        assert!(apply(&cfg, &pick(None, Some("altíssimo"))).is_err());
        assert!(apply(&cfg, &text("implementar", "x")).is_err());
        assert!(
            apply(
                &cfg,
                &RuleChange {
                    model: Some("opus".into()),
                    ..change("pr")
                }
            )
            .is_err()
        );

        // A pesquisa no Opus que ele escolheu ganha o teto do Opus.
        let cap = || cfg.for_research(false).deep.cap_usd;
        assert_eq!(cap(), cfg.deep.cap_usd);
        let opus = RuleChange {
            model: Some("opus".into()),
            ..change("entender")
        };
        apply(&cfg, &opus).unwrap();
        assert_eq!(cap(), cfg.deep.complex_cap_usd);

        apply(&cfg, &change("implementar")).unwrap();
        assert_eq!(rule(&cfg, "implementar"), standard);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um arquivo que não se lê: valem as padrão, o núcleo não age por elas (a mudança do operador pode
    /// estar lá), e nenhuma troca grava por cima.
    #[test]
    fn a_broken_file_is_never_overwritten() {
        let cfg = config("regras-quebrado");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let path = cfg.conf_dir.join(FILE);
        std::fs::write(&path, "[regras\ncopia = ").unwrap();
        assert!(list(&cfg).iter().all(|r| !r.mine));
        assert!(!enforced(&cfg, COPY) && !enforced(&cfg, CLEAN));
        assert!(apply(&cfg, &text("pr", "x")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[regras\ncopia = ");
        assert!(check(&cfg, &text("pr", &"a".repeat(TEXT_MAX + 1))).is_err());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
