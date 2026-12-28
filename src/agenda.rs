//! A agenda (fase 5, item 4): as ordens que se repetem e os lembretes, dados pelo operador e
//! guardados na frente. Cada uma é um arquivo `agenda/<id>.json` na pasta de dados (0600, numa pasta
//! 0700), e o motor da conversa olha a pasta a cada segundo (`tick`):
//!
//! - o **lembrete**, na hora, vira o evento `lembrete` (uma linha na conversa e o som de «precisa de
//!   você»);
//! - a **pesquisa** roda escondida, uma por vez, com o trabalhador de pesquisa de sempre (só leitura,
//!   sem memória, sem ferramenta que aja): sem novidade, fica quieta; com novidade, vira uma tarefa
//!   pronta do painel, que chega à frente no L3 como qualquer pesquisa. A ordem salva não aprova
//!   nada: o que roda na hora só lê, e o que sair para outras pessoas continua pedindo o Enter;
//! - com o leme fechado, nada roda. Ao abrir, uma linha diz o que passou, e a ordem segue da próxima
//!   vez, sem rodar o que perdeu;
//! - o custo tem teto por execução e por dia (`settings::Agenda`), e a ordem pode acabar sozinha:
//!   num horário (`até`) ou quando achar (`até achar`).

use crate::config::Config;
use crate::settings::Settings;
use crate::tasks::{self, Saved, Task};
use crate::{Res, actions, espera, research, time, worker};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Quantas ordens ativas cabem: a agenda não cresce sem teto.
pub const MAX: usize = 20;
/// O menor intervalo de uma ordem que se repete, em minutos.
pub const MIN_EVERY: i64 = 5;
/// Venceu mais que isto antes de o núcleo subir: passou com o leme fechado.
const CLOSED_GRACE_MS: i64 = 60_000;
/// Falhas seguidas (sem conclusão, teto, erro) até a ordem parar sozinha.
const FAILS: u32 = 3;
/// A de uma vez só que o teto do dia segurou volta depois disto: no dia seguinte, à mesma hora.
const TOMORROW_MS: i64 = 86_400_000;
/// Os dias da semana como o cérebro os passa, e por extenso; 0 é domingo.
pub const DAYS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sab"];
const DAY_NAMES: [&str; 7] = [
    "domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado",
];
/// Os estados de uma ordem: só a ativa roda e aparece no painel.
pub const ACTIVE: &str = "ativa";

/// Uma ordem como fica no arquivo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Order {
    /// `agenda:mj9x2k1f`
    pub id: String,
    /// `lembrete`, `pesquisa` ou `espera` (`espera.rs`).
    pub kind: String,
    /// Na espera: a coisa vigiada (o card, o protótipo), como o operador a chamou.
    pub target: String,
    /// Na espera: o `target` é um endereço que o operador escreveu (`espera::own_link`).
    pub own_link: bool,
    /// Na espera: já avisou que o conector está fora, e há quantas olhadas seguidas ele está.
    pub warned: bool,
    pub down: u32,
    /// O nome curto, como o painel o mostra e o operador o chama («a do deploy»).
    pub title: String,
    /// O texto do lembrete, ou o que a pesquisa confere e quando é novidade.
    pub text: String,
    pub ws: Option<String>,
    /// `HH:MM`, no fuso do `config.toml`.
    pub hour: Option<String>,
    /// `AAAA-MM-DD`: a data de uma ordem de uma vez só, ou o começo de uma que se repete.
    pub date: Option<String>,
    /// Os dias da semana em que se repete à `hour` (0 é domingo).
    pub days: Vec<usize>,
    /// O intervalo, em minutos, de uma que se repete a cada tanto.
    pub every: Option<i64>,
    /// A primeira vez: a grade do intervalo sai dela.
    pub start: i64,
    /// Acaba sozinha nessa hora.
    pub until: Option<i64>,
    /// Acaba sozinha quando a pesquisa achar a novidade.
    pub until_found: bool,
    pub repos: Vec<String>,
    pub web: bool,
    /// Como o `limpa` de uma tarefa (`tasks::Saved`), para a que ela cria.
    pub limpa: bool,
    /// As palavras do operador que deram a ordem, literais.
    pub ordem: String,
    /// O uuid da mensagem que a trouxe, quando se sabe (`order::asker`).
    pub from: Option<String>,
    pub created_at: i64,
    /// A próxima vez; sem ela, não roda mais.
    pub next: Option<i64>,
    /// `ativa`, `acabou`, `cancelada` ou `parou`.
    pub state: String,
    /// Por que acabou ou parou.
    pub why: Option<String>,
    pub ended_at: Option<i64>,
    /// O resumo da última resposta, para a próxima comparar; quando foi, e como foi («sem
    /// novidade», «achou novidade», «não deu para concluir»).
    pub last: Option<String>,
    pub last_at: Option<i64>,
    pub last_said: Option<String>,
    pub runs: u32,
    pub fails: u32,
    /// Vezes seguidas cortadas pelo limite de uso da conta.
    pub limits: u32,
    /// O dia (`AAAA-MM-DD`) e quanto ela gastou nele.
    pub day: String,
    pub spent: f64,
}

/// Uma ordem no painel, pronta para mostrar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Scheduled {
    pub id: String,
    /// `lembrete` ou `pesquisa`.
    pub kind: String,
    pub title: String,
    pub ws: Option<String>,
    /// «hoje às 17:30», «a cada 15 min até 18:00», «toda segunda às 09:00».
    pub when: String,
    /// «próxima às 15:45»; vazio na de uma vez só, que o `when` já diz, e na que roda agora.
    pub next: String,
    /// «15:30 · sem novidade».
    pub last: Option<String>,
    /// Roda agora.
    pub running: bool,
    /// A linha que «cancelar» manda ao núcleo.
    pub cancel: String,
    /// O uuid da mensagem do operador que a pediu. Sem ele, não se sabe qual foi.
    #[serde(default)]
    pub from: Option<String>,
}

pub fn dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("agenda")
}

pub fn path(cfg: &Config, id: &str) -> PathBuf {
    let d = dir(cfg);
    let safe = d.join(format!("{}.json", crate::platform::safe_file_name(id)));
    #[cfg(unix)]
    if !safe.exists() {
        let legacy = d.join(format!("{id}.json"));
        if legacy.exists() {
            return legacy;
        }
    }
    safe
}

/// Grava inteira, ao lado e renomeando; 0600 numa pasta 0700.
pub fn save(cfg: &Config, o: &Order) -> Res<()> {
    let d = dir(cfg);
    crate::platform::create_dir_private(&d)?;
    let path = path(cfg, &o.id);
    crate::platform::replace(&path, &serde_json::to_string(o)?, true)?;
    Ok(())
}

pub fn load(cfg: &Config, id: &str) -> Res<Order> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(format!("não há a ordem «{id}»").into());
    }
    let text =
        crate::platform::read(&path(cfg, id)).map_err(|_| format!("não há a ordem «{id}»"))?;
    Ok(serde_json::from_str(&text)?)
}

/// Todas as ordens, pelo nome do arquivo; uma que não se lê fica de fora.
pub fn all(cfg: &Config) -> Vec<Order> {
    let Ok(rd) = std::fs::read_dir(dir(cfg)) else {
        return vec![];
    };
    let mut paths: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && !p.to_string_lossy().ends_with(".andamento.json")
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|p| serde_json::from_str(&crate::platform::read(p).ok()?).ok())
        .collect()
}

/// Muda a ordem no arquivo, lida na hora: outro núcleo (ou o cérebro, que cancela) pode tê-la mudado
/// enquanto a pesquisa rodava.
fn update(cfg: &Config, id: &str, change: impl FnOnce(&mut Order)) -> Res<Order> {
    let mut o = load(cfg, id)?;
    change(&mut o);
    save(cfg, &o)?;
    Ok(o)
}

fn hour_min(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches('h');
    let (h, m) = s.split_once([':', 'h']).unwrap_or((s, "0"));
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().unwrap_or(0));
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

fn hm(min: i64) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// A primeira vez da ordem, ou o erro de quando ela não tem como rodar.
fn first(o: &Order, now: i64, tz: i64) -> Res<i64> {
    let at = o
        .hour
        .as_deref()
        .map(|h| hour_min(h).ok_or_else(|| format!("hora inválida: «{h}» (use HH:MM)")));
    let at = at.transpose()?;
    let day = match o.date.as_deref() {
        Some(d) => {
            Some(time::day_of(d).ok_or_else(|| format!("data inválida: «{d}» (use AAAA-MM-DD)"))?)
        }
        None => None,
    };
    let today = time::local_day(now, tz);
    if o.every.is_some() {
        // A cada tanto: da hora pedida (se ainda vem), ou de agora.
        let start = match (day, at) {
            (d, Some(m)) => time::local_at(d.unwrap_or(today), m, tz),
            (Some(d), None) => time::local_at(d, 0, tz),
            (None, None) => now,
        };
        return Ok(start.max(now));
    }
    let at = at.ok_or("diga a hora (HH:MM)")?;
    if !o.days.is_empty() {
        return next_on_days(&o.days, at, now - 1, tz).ok_or_else(|| "nenhum dia da semana".into());
    }
    let t = match day {
        Some(d) => time::local_at(d, at, tz),
        None => {
            let t = time::local_at(today, at, tz);
            if t > now {
                t
            } else {
                time::local_at(today + 1, at, tz)
            }
        }
    };
    if t <= now {
        return Err(format!("{} já passou", time::minute(t, tz)).into());
    }
    Ok(t)
}

/// A próxima vez, depois de `after`, num dos `days` à hora `at`.
fn next_on_days(days: &[usize], at: i64, after: i64, tz: i64) -> Option<i64> {
    let d0 = time::local_day(after, tz);
    (d0..d0 + 8)
        .map(|d| (d, time::local_at(d, at, tz)))
        .find(|&(d, t)| t > after && days.contains(&time::weekday(d)))
        .map(|(_, t)| t)
}

/// A próxima vez depois de `after`, respeitando o `até`; `None` se não há mais.
pub fn after(o: &Order, after: i64, tz: i64) -> Option<i64> {
    let next = if let Some(every) = o.every {
        let step = every * 60_000;
        if after < o.start {
            o.start
        } else {
            o.start + ((after - o.start) / step + 1) * step
        }
    } else if !o.days.is_empty() {
        next_on_days(&o.days, hour_min(o.hour.as_deref()?)?, after, tz)?
    } else {
        return None;
    };
    let next = match o.kind.as_str() {
        espera::KIND => espera::working(next, tz),
        _ => next,
    };
    o.until.is_none_or(|u| next <= u).then_some(next)
}

/// O fim do dia local de `ms`.
fn end_of_day(ms: i64, tz: i64) -> i64 {
    time::local_at(time::local_day(ms, tz) + 1, 0, tz) - 1
}

/// Cria a ordem pedida pelo cérebro (as palavras do operador já conferidas), validada, e grava.
/// Devolve a ordem e a frase que o cérebro repete.
pub fn create(cfg: &Config, args: &Value, ws: Option<String>, now: i64) -> Res<Order> {
    let tz = cfg.tz_hours;
    let s = |k: &str| {
        args[k]
            .as_str()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
    };
    let kind = s("tipo").unwrap_or_else(|| "pesquisa".into());
    if !matches!(kind.as_str(), "lembrete" | "pesquisa" | espera::KIND) {
        return Err(format!("tipo inválido: «{kind}» (lembrete, pesquisa ou espera)").into());
    }
    let waits = kind == espera::KIND;
    let text = s("texto").ok_or("falta o texto")?;
    let title = crate::context::cut(&s("nome").unwrap_or_else(|| text.clone()), 60);
    let mut days = Vec::new();
    for d in args["dias"].as_array().into_iter().flatten() {
        let d = d.as_str().unwrap_or_default().trim().to_lowercase();
        match d.as_str() {
            "todos" | "todo dia" => days.extend(0..7),
            d => days.push(
                DAYS.iter()
                    .position(|x| d.starts_with(x) || (*x == "sab" && d.starts_with("sáb")))
                    .ok_or_else(|| {
                        format!("dia inválido: «{d}» (dom, seg, ter, qua, qui, sex, sab)")
                    })?,
            ),
        }
    }
    days.sort_unstable();
    days.dedup();
    let mut every = args["cada_min"].as_i64();
    let target = s("alvo").unwrap_or_default();
    if waits {
        if espera::tools(cfg).is_empty() {
            return Err(
                "a conta não declara conector de leitura, então não dá para ficar de olho \
                        nisso: diga ao operador e ofereça um lembrete com hora"
                    .into(),
            );
        }
        if target.is_empty() {
            return Err(
                "diga em alvo o que vigiar (o número ou o link do card, do protótipo)".into(),
            );
        }
        let same = |o: &&Order| {
            o.state == ACTIVE && o.kind == kind && o.target.to_lowercase() == target.to_lowercase()
        };
        if args["outra"] != true
            && let Some(o) = all(cfg).iter().find(same)
        {
            return Err(format!(
                "já estou de olho em «{}», para avisar quando: {}. Se é o mesmo pedido, só diga isso \
                 ao operador; se é outra coisa a avisar, chame de novo com outra true.",
                o.target, o.text
            )
            .into());
        }
        every = Some(every.unwrap_or(espera::EVERY).max(espera::MIN_EVERY));
        days.clear();
    }
    if every.is_some() && !days.is_empty() {
        return Err("use cada_min ou dias, não os dois".into());
    }
    if let Some(m) = every
        && !(MIN_EVERY..=7 * 24 * 60).contains(&m)
    {
        return Err(format!("o intervalo vai de {MIN_EVERY} minutos a uma semana").into());
    }
    if every.is_none() && days.is_empty() && s("hora").is_none() {
        return Err("diga quando: hora (e data), dias e hora, ou cada_min".into());
    }
    let repos: Vec<String> = args["repos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r.as_str().map(String::from))
        .collect();
    if kind == "pesquisa" {
        // Um repositório que não existe, ou pedido junto com a web, falha agora.
        let repos: Vec<&str> = repos.iter().map(String::as_str).collect();
        research::only_one(&repos, args["web"] == true)?;
        research::dirs(cfg, &repos)?;
    }
    let active = all(cfg).iter().filter(|o| o.state == ACTIVE).count();
    if active >= MAX {
        return Err(format!("já há {MAX} ordens agendadas: cancele uma antes").into());
    }
    let mut o = Order {
        // Duas no mesmo milissegundo não dividem o arquivo.
        id: (now..)
            .map(|t| tasks::new_id("agenda", t))
            .find(|id| !path(cfg, id).exists())
            .unwrap_or_default(),
        kind,
        title,
        text: crate::context::cut(&text, 2000),
        ws,
        target,
        own_link: args["link_dele"] == true,
        hour: s("hora").filter(|_| !waits),
        date: s("data").filter(|_| !waits),
        days,
        every,
        until_found: waits || args["ate_achar"] == true,
        web: args["web"] == true && !waits,
        limpa: args["limpa"] == true,
        repos,
        ordem: s("ordem").unwrap_or_default(),
        from: s("de"),
        created_at: now,
        state: ACTIVE.into(),
        ..Order::default()
    };
    o.start = first(&o, now, tz)?;
    o.until = match s("ate") {
        Some(u) => {
            let (d, h) = u
                .rsplit_once(' ')
                .map_or((None, u.as_str()), |(d, h)| (Some(d), h));
            let m = hour_min(h)
                .ok_or_else(|| format!("«até» inválido: «{u}» (HH:MM ou AAAA-MM-DD HH:MM)"))?;
            let day = match d {
                Some(d) => {
                    time::day_of(d).ok_or_else(|| format!("data inválida no «até»: «{d}»"))?
                }
                None => time::local_day(o.start, tz),
            };
            let t = time::local_at(day, m, tz);
            if t <= now {
                return Err(format!("o «até» ({}) já passou", time::minute(t, tz)).into());
            }
            Some(t)
        }
        None if waits => Some(o.start + espera::DAYS_AHEAD * time::DAY_MS),
        // A que se repete a cada tanto, sem «até», acaba no fim do dia em que começa.
        None if o.every.is_some() => Some(end_of_day(o.start, tz)),
        None => None,
    };
    if o.until.is_some_and(|u| u < o.start) {
        return Err("o «até» vem antes da primeira vez".into());
    }
    o.next = Some(o.start);
    save(cfg, &o)?;
    Ok(o)
}

/// «hoje às 17:30», «amanhã às 09:00», «seg 22/12 às 09:00».
fn moment(ms: i64, now: i64, tz: i64) -> String {
    let at = time::minute(ms, tz)[11..].to_string();
    match time::local_day(ms, tz) - time::local_day(now, tz) {
        0 => format!("hoje às {at}"),
        1 => format!("amanhã às {at}"),
        _ => {
            let d = time::date(ms, tz);
            let wd = DAYS[time::weekday(time::local_day(ms, tz))];
            format!("{wd} {}/{} às {at}", &d[8..10], &d[5..7])
        }
    }
}

/// «toda segunda», «todo dia», «seg, qua e sex».
fn days_text(days: &[usize]) -> String {
    match days {
        d if d.len() == 7 => "todo dia".into(),
        [d] if *d == 0 || *d == 6 => format!("todo {}", DAY_NAMES[*d]),
        [d] => format!("toda {}", DAY_NAMES[*d]),
        d => {
            let names: Vec<&str> = d.iter().map(|&i| DAYS[i]).collect();
            let (last, rest) = names.split_last().unwrap_or((&"", &[]));
            format!("{} e {last}", rest.join(", "))
        }
    }
}

/// Como a ordem roda, em palavras: «hoje às 17:30», «a cada 15 min até 18:00», «toda segunda às
/// 09:00 até achar».
pub fn when(o: &Order, now: i64, tz: i64) -> String {
    let mut s = if let Some(m) = o.every {
        match m {
            m if m % 60 == 0 => format!("a cada {} h", m / 60),
            m => format!("a cada {m} min"),
        }
    } else if !o.days.is_empty() {
        format!(
            "{} às {}",
            days_text(&o.days),
            o.hour
                .as_deref()
                .and_then(hour_min)
                .map_or(String::new(), hm)
        )
    } else {
        moment(o.next.unwrap_or(o.start), now, tz)
    };
    if o.kind == espera::KIND {
        s += " no horário de trabalho";
    }
    let until = o.until.map(
        |u| match time::local_day(u, tz) - time::local_day(now, tz) {
            0 => time::minute(u, tz)[11..].to_string(),
            _ => moment(u, now, tz).replace(" às", ""),
        },
    );
    match (o.until_found, until) {
        (true, Some(u)) => s += &format!(" até achar ou {u}"),
        (true, None) => s += " até achar",
        (false, Some(u)) if o.every.is_some() || !o.days.is_empty() => s += &format!(" até {u}"),
        _ => {}
    }
    s
}

/// O `when` do recibo da mensagem que a pediu: ele se lê dias depois, então o que não é do dia dela leva a
/// data.
pub fn promised(o: &Order, tz: i64) -> String {
    let date = time::date(o.created_at + time::DAY_MS, tz);
    let tomorrow = format!("amanhã, {}/{}, ", &date[8..10], &date[5..7]);
    when(o, o.created_at, tz).replace("amanhã ", &tomorrow)
}

/// A ordem no painel.
pub fn shown(o: &Order, now: i64, tz: i64, running: bool) -> Scheduled {
    let repeats = o.every.is_some() || !o.days.is_empty();
    let next = match o.next {
        Some(n) if repeats && !running => {
            format!("próxima {}", moment(n, now, tz).trim_start_matches("hoje "))
        }
        _ => String::new(),
    };
    Scheduled {
        id: o.id.clone(),
        kind: o.kind.clone(),
        title: o.title.clone(),
        ws: o.ws.clone(),
        when: when(o, now, tz),
        next,
        last: o.last_at.map(|at| {
            format!(
                "{} · {}",
                &time::minute(at, tz)[11..],
                o.last_said.as_deref().unwrap_or("rodou")
            )
        }),
        running,
        cancel: format!("/cancelar {}", o.id),
        from: o.from.clone(),
    }
}

/// As ordens ativas no painel, a próxima primeiro.
pub fn panel(cfg: &Config, now: i64, running: Option<&str>) -> Vec<Scheduled> {
    let mut list: Vec<Order> = all(cfg).into_iter().filter(|o| o.state == ACTIVE).collect();
    list.sort_by_key(|o| o.next.unwrap_or(i64::MAX));
    list.iter()
        .map(|o| shown(o, now, cfg.tz_hours, running == Some(o.id.as_str())))
        .collect()
}

/// O `/agenda` e a ferramenta `agenda` do cérebro: uma linha por ordem ativa, com o id.
pub fn lines(cfg: &Config, now: i64) -> Vec<String> {
    let list = panel(cfg, now, None);
    let mut out = vec![match list.len() {
        0 => "nada agendado".to_string(),
        1 => "1 ordem agendada".to_string(),
        n => format!("{n} ordens agendadas"),
    }];
    for s in list {
        let mut l = format!("{} «{}» · {}", s.kind, s.title, s.when);
        if !s.next.is_empty() {
            l += &format!(" · {}", s.next);
        }
        if let Some(last) = &s.last {
            l += &format!(" · última {last}");
        }
        if let Some(ws) = &s.ws {
            l += &format!(" · {ws}");
        }
        out.push(format!("{l} · {}", s.id));
    }
    out
}

/// Cancela a ordem (o botão do painel, o `/cancelar`, a ferramenta do cérebro).
pub fn cancel(cfg: &Config, id: &str) -> Res<String> {
    let o = load(cfg, id)?;
    if o.state != ACTIVE {
        return Ok(format!("«{}» já não estava agendada", o.title));
    }
    update(cfg, id, |o| {
        o.state = "cancelada".into();
        o.next = None;
        o.ended_at = Some(time::now_ms());
    })?;
    Ok(format!("cancelei «{}»", o.title))
}

/// O que o motor faz neste segundo: a linha do que passou com o leme fechado, e a pesquisa que
/// começa agora (uma por vez).
#[derive(Default)]
pub struct Tick {
    pub missed: Option<String>,
    pub start: Option<Order>,
}

/// A vez de cada ordem ativa. `since` é quando este núcleo subiu: o que venceu antes dele (com um
/// minuto de folga) passou com o leme fechado, não roda e entra numa linha só; o que vence com ele aberto roda. O lembrete grava
/// o evento uma vez, ainda que o app e a TUI estejam abertos; a pesquisa roda no núcleo que pegar a
/// vez (`claim`), uma por vez (`busy`), com o teto do dia.
pub fn tick(cfg: &Config, c: &Connection, now: i64, since: i64, busy: bool) -> Res<Tick> {
    let tz = cfg.tz_hours;
    let mut out = Tick::default();
    let mut missed = Vec::new();
    let mut busy = busy;
    for o in all(cfg) {
        if o.state != ACTIVE {
            continue;
        }
        let Some(next) = o.next else { continue };
        if next > now {
            continue;
        }
        // Um minuto de folga: o leme que reabre logo (a atualização, o núcleo que reinicia) ainda roda
        // a vez que acabou de vencer.
        // A que o limite da conta segurou não se perde: roda ao abrir.
        // A espera também não: quem espera quer saber se aconteceu.
        if next < since - CLOSED_GRACE_MS
            && o.kind != espera::KIND
            && o.last_said.as_deref() != Some(LIMITED)
        {
            // Passou com o leme fechado: conta as vezes e segue da próxima depois de agora.
            let mut n = 0;
            let mut t = Some(next);
            while let Some(x) = t.filter(|&x| x <= now && n < 1000) {
                n += 1;
                t = after(&o, x, tz);
            }
            let ended = t.is_none() && (o.every.is_some() || !o.days.is_empty());
            missed.push(
                match (o.kind.as_str(), n) {
                    ("lembrete", 1) => {
                        format!("o lembrete «{}» era {}", o.title, moment(next, now, tz))
                    }
                    ("lembrete", n) => format!("o lembrete «{}» passou {n} vezes", o.title),
                    (_, 1) => format!("«{}» não rodou {}", o.title, moment(next, now, tz)),
                    (_, n) => format!("«{}» não rodou {n} vezes", o.title),
                } + if ended { " e acabou" } else { "" },
            );
            update(cfg, &o.id, |o| {
                o.next = t;
                if o.next.is_none() {
                    end(o, "acabou com o leme fechado", now);
                }
            })?;
            continue;
        }
        if o.kind == "lembrete" {
            let at = next;
            let line = format!("lembrete: {}", o.text);
            tasks::once(
                cfg,
                c,
                "lembrete",
                &format!("{}@{at}", o.id),
                o.ws.clone(),
                now,
                json!({"linha": line}),
            )?;
            update(cfg, &o.id, |o| {
                o.next = after(o, at.max(now), tz);
                o.runs += 1;
                o.last_at = Some(now);
                o.last_said = Some("lembrou".into());
                if o.next.is_none() {
                    end(o, "lembrou", now);
                }
            })?;
            continue;
        }
        if busy || !claim(cfg, &o.id, next)? {
            continue;
        }
        let set = crate::settings::load(&cfg.conf_dir);
        let left = set.agenda.per_day_usd - spent_today(cfg, now);
        let follow = after(&o, next.max(now), tz);
        if left < 0.01 {
            // O teto do dia: a vez passa sem rodar; a de uma vez só fica para amanhã.
            day_ceiling(cfg, c, now, set.agenda.per_day_usd)?;
            let once = o.every.is_none() && o.days.is_empty();
            let o = update(cfg, &o.id, |o| {
                o.next = if once {
                    Some(next + TOMORROW_MS)
                } else {
                    follow
                };
                o.last_at = Some(now);
                o.last_said = Some("não rodou: teto do dia".into());
                if o.next.is_none() {
                    end(o, "acabou", now);
                }
            })?;
            if o.next.is_none() {
                let line = format!("a ordem «{}» acabou: não rodou, pelo teto do dia", o.title);
                tasks::once(
                    cfg,
                    c,
                    "agenda",
                    &format!("fim:{}", o.id),
                    o.ws.clone(),
                    now,
                    json!({"linha": line}),
                )?;
            }
            continue;
        }
        let o = update(cfg, &o.id, |o| {
            o.next = follow;
            // A vez começa: o que o limite segurou já não está esperando.
            o.last_said.take_if(|said| said == LIMITED);
        })?;
        busy = true;
        out.start = Some(o);
    }
    if !missed.is_empty() {
        out.missed = Some(format!("com o leme fechado: {}", missed.join(" · ")));
    }
    Ok(out)
}

/// A linha do teto do dia, uma por dia.
fn day_ceiling(cfg: &Config, c: &Connection, now: i64, per_day: f64) -> Res<()> {
    let date = time::date(now, cfg.tz_hours);
    tasks::once(
        cfg,
        c,
        "agenda",
        &format!("teto:{date}"),
        None,
        now,
        json!({"linha": format!(
            "as ordens agendadas pararam no teto de hoje (US$ {}); nenhuma roda mais hoje. O teto \
             muda em Configurações › Agenda.",
            comma(per_day)
        )}),
    )?;
    Ok(())
}

pub(crate) fn end(o: &mut Order, why: &str, now: i64) {
    o.state = "acabou".into();
    o.why = Some(why.into());
    o.next = None;
    o.ended_at = Some(now);
}

fn comma(x: f64) -> String {
    format!("{x:.2}").replace('.', ",")
}

/// Quanto as ordens gastaram hoje.
fn spent_today(cfg: &Config, now: i64) -> f64 {
    let today = time::date(now, cfg.tz_hours);
    all(cfg)
        .iter()
        .filter(|o| o.day == today)
        .map(|o| o.spent)
        .sum()
}

/// Pega a vez `slot` da ordem para este núcleo: só um dos núcleos abertos (o app e a TUI) cria o
/// arquivo da vez. As vezes de antes da ordem saem.
fn claim(cfg: &Config, id: &str, slot: i64) -> Res<bool> {
    let d = dir(cfg);
    let safe = crate::platform::safe_file_name(id);
    let name = format!("{safe}@{slot}.vez");
    match crate::platform::open_private(
        std::fs::OpenOptions::new().write(true).create_new(true),
        &d.join(&name),
    ) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e.into()),
    }
    let prefix = format!("{safe}@");
    let legacy_prefix = format!("{id}@");
    for e in std::fs::read_dir(&d)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if (n.starts_with(&prefix) || n.starts_with(&legacy_prefix))
            && n.ends_with(".vez")
            && n != name
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(true)
}

/// O que a pesquisa de uma ordem devolveu.
pub struct Ran {
    pub id: String,
    pub started: i64,
    pub cap: f64,
    /// O `cap` era o que sobrava do dia, menor que o teto por vez.
    pub day: bool,
    pub out: Result<research::Asked, String>,
    /// O que a olhada de uma espera viu; com ele, `out` não vale.
    pub seen: Option<espera::Seen>,
}

/// A pergunta que vai à pesquisa: o que o operador pediu, a última resposta para comparar e a
/// primeira linha que diz se há novidade.
fn question(o: &Order, now: i64, tz: i64) -> String {
    let last = match (&o.last, o.last_at) {
        (Some(l), Some(at)) => format!(
            "\nDa última vez ({}), a resposta foi: {l}\n",
            time::minute(at, tz)
        ),
        _ => String::new(),
    };
    format!(
        "Esta pesquisa roda sozinha, numa ordem que o operador agendou ({}); ele não está esperando \
         a resposta agora e só fica sabendo se houver novidade.\nO que ele pediu: {}\n{last}\n\
         A primeira linha da resposta é só «Novidade: sim» ou «Novidade: não». Sim quando aconteceu \
         o que ele pediu para ser avisado, ou quando o que importa mudou desde a última vez; não \
         quando está tudo como antes ou ainda não aconteceu. Depois dela, a resposta de sempre.",
        when(o, now, tz),
        o.text
    )
}

/// Roda a pesquisa da ordem, com o teto desta vez (o menor entre o da execução e o que sobra do
/// dia). Bloqueia: o motor a chama numa thread. O andamento e o pedido de parar ficam ao lado da
/// ordem (`agenda/<id>.parar`).
pub fn run(cfg: &Config, o: &Order, settings: &Settings) -> Ran {
    let now = time::now_ms();
    let left = settings.agenda.per_day_usd - spent_today(cfg, now);
    let cap = settings.agenda.per_run_usd.min(left).max(0.01);
    let day = left < settings.agenda.per_run_usd;
    if o.kind == espera::KIND {
        return Ran {
            id: o.id.clone(),
            started: now,
            cap,
            day,
            out: Err(String::new()),
            seen: Some(espera::check(cfg, o, cap)),
        };
    }
    let mut cfg = cfg.clone();
    cfg.deep.cap_usd = cap;
    let repos: Vec<&str> = o.repos.iter().map(String::as_str).collect();
    let q = question(o, now, cfg.tz_hours);
    let out = research::ask_full(&cfg, &q, &repos, o.web, Some(&path(&cfg, &o.id)))
        .map_err(|e| e.to_string());
    Ran {
        id: o.id.clone(),
        started: now,
        cap,
        day,
        out,
        seen: None,
    }
}

/// Pede à pesquisa da ordem que pare (o leme fechando, o `/parar`).
pub fn stop(cfg: &Config, id: &str) {
    let _ = std::fs::write(path(cfg, id).with_extension("parar"), "");
}

/// Tira a linha «Novidade: …» do texto e diz o que ela dizia; sem ela, conta como novidade (melhor
/// avisar à toa que esconder).
pub fn news(text: &str) -> (bool, String) {
    let mut found = None;
    let mut kept = Vec::new();
    for l in text.lines() {
        let t = l
            .trim()
            .trim_start_matches(['#', '*', '>', ' '])
            .replace("**", "");
        let low = t.to_lowercase();
        if found.is_none() && low.starts_with("novidade:") {
            let v = low["novidade:".len()..].trim().to_string();
            found = Some(!(v.starts_with("não") || v.starts_with("nao")));
            continue;
        }
        kept.push(l);
    }
    (found.unwrap_or(true), kept.join("\n").trim().to_string())
}

/// O fim da pesquisa de uma ordem, no núcleo que a rodou: grava a vez na ordem (o custo do dia, a
/// resposta para a próxima comparar); com novidade, a tarefa pronta do painel (cuja linha e cujo L3
/// saem do fim de tarefa de sempre); sem, nada. Cortada no limite de gasto, o que achou vira uma
/// tarefa «sem conclusão» que diz a causa, e a ordem que passou do teto por vez para: repetir só
/// gastaria de novo. Falhou três vezes seguidas, ou a de uma vez só, a ordem para com uma linha. A que acabou diz isso numa linha, a menos que a novidade já tenha dito.
pub fn finish(cfg: &Config, c: &Connection, r: Ran) -> Res<()> {
    let now = time::now_ms();
    let tz = cfg.tz_hours;
    let today = time::date(now, tz);
    let mut o = load(cfg, &r.id)?;
    let _ = std::fs::remove_file(path(cfg, &r.id).with_extension("parar"));
    let _ = std::fs::remove_file(path(cfg, &r.id).with_extension("andamento.json"));
    let asked = r.out.as_ref().ok();
    let (cost, mut line) = (
        r.seen.as_ref().map_or_else(
            || asked.map_or(0.0, |a| a.1["cost"].as_f64().unwrap_or(0.0)),
            |s| s.cost,
        ),
        None,
    );
    // Cancelada enquanto olhava: só o gasto conta.
    let seen = r.seen.map(|s| (o.state == ACTIVE).then_some(s.answer));
    let out = match seen {
        None => Some(r.out),
        Some(answer) => {
            if let Some(a) = answer {
                espera::settle(cfg, c, &mut o, a, now)?;
            }
            None
        }
    };
    if o.day != today {
        o.day = today;
        o.spent = 0.0;
    }
    o.spent += cost;
    o.runs += 1;
    o.last_at = Some(now);
    let repeats = o.every.is_some() || !o.days.is_empty();
    let per_day = crate::settings::load(&cfg.conf_dir).agenda.per_day_usd;
    let failed = match out {
        None => None,
        Some(Err(e)) => Some(e),
        Some(Ok((text, mut step, mut plan, sources))) => {
            step["at"] = now.into();
            step["ws"] = o.ws.clone().into();
            step["agenda"] = o.id.clone().into();
            actions::record_step(cfg, &step)?;
            let (found, text) = news(&text);
            let summary = tasks::summary(&text);
            if step["stopped"] == true {
                o.last_said = Some("parou no meio".into());
                None
            } else if step["limit"] == true {
                // Nem feita, nem novidade, nem falha: roda de novo quando o limite voltar.
                let limit = worker::Limit {
                    at: now,
                    resets: step["resets_at"].as_i64(),
                };
                worker::say_limit(cfg, c, limit)?;
                o.last_said = Some(LIMITED.into());
                o.next = Some(limit.retry());
                o.limits += 1;
                if o.limits >= worker::MAX_LIMITS {
                    let why = format!("o limite de uso da conta a cortou {} vezes", o.limits);
                    line = Some(format!("a ordem «{}» parou: {why}", o.title));
                    o.state = "parou".into();
                    o.why = Some(why);
                    o.next = None;
                    o.ended_at = Some(now);
                }
                if !text.is_empty() {
                    tasks::finish(&mut plan, false);
                    let summary =
                        format!("Parou no limite de uso da conta e está incompleta. {summary}");
                    let cut = Some(format!(
                        "a ordem «{}»: o que achou está incompleto.",
                        o.title
                    ));
                    found_task(
                        cfg, &o, r.started, now, cut, text, summary, &step, plan, sources,
                    )?;
                }
                None
            } else if step["capped"] == true {
                let limit = if r.day {
                    format!("no teto de hoje (US$ {})", comma(per_day))
                } else {
                    format!("no limite de US$ {} por vez", comma(r.cap))
                };
                // Pelo teto por vez, a ordem para; pelo do dia, a de uma vez só fica para amanhã.
                if !r.day {
                    o.state = "parou".into();
                    o.why = Some(format!("parou {limit}"));
                    o.next = None;
                    o.ended_at = Some(now);
                } else if !repeats {
                    o.next = Some(r.started + TOMORROW_MS);
                }
                // A causa do teto do dia vai na linha dele (`day_ceiling`), e não nesta.
                let why = match (r.day, o.next) {
                    (false, _) => format!(
                        "a ordem «{}» parou {limit} e não roda mais. O que achou está incompleto. O \
                         limite muda em Configurações › Agenda.",
                        o.title
                    ),
                    (true, Some(_)) => {
                        format!("a ordem «{}»: o que achou está incompleto.", o.title)
                    }
                    (true, None) => format!(
                        "a ordem «{}»: o que achou está incompleto, e ela não roda mais.",
                        o.title
                    ),
                };
                o.last_said = Some(CUT.into());
                tasks::finish(&mut plan, false);
                let summary = format!("Parou {limit} e está incompleta. {summary}");
                let cut = Some(why);
                found_task(
                    cfg, &o, r.started, now, cut, text, summary, &step, plan, sources,
                )?;
                None
            } else if summary.starts_with(tasks::INCONCLUSIVE) {
                Some(summary)
            } else {
                (o.fails, o.limits) = (0, 0);
                o.last = Some(summary.clone());
                o.last_said = Some(
                    if found {
                        "achou novidade"
                    } else {
                        "sem novidade"
                    }
                    .into(),
                );
                if found {
                    tasks::finish(&mut plan, true);
                    found_task(
                        cfg, &o, r.started, now, None, text, summary, &step, plan, sources,
                    )?;
                    if o.until_found {
                        end(&mut o, "achou", now);
                    }
                }
                None
            }
        }
    };
    if let Some(why) = failed {
        o.fails += 1;
        o.last_said = Some("não deu para concluir".into());
        if o.fails >= FAILS || !repeats {
            line = Some(match repeats {
                true => format!(
                    "a ordem «{}» parou depois de {FAILS} vezes sem conclusão: {why}",
                    o.title
                ),
                false => format!("a ordem «{}» não concluiu: {why}", o.title),
            });
            o.state = "parou".into();
            o.why = Some(why);
            o.next = None;
            o.ended_at = Some(now);
        }
    }
    if o.state == ACTIVE && o.next.is_none() {
        end(&mut o, "acabou", now);
        if !matches!(o.last_said.as_deref(), Some("achou novidade" | CUT)) {
            line = Some(format!(
                "a ordem «{}» acabou: {}",
                o.title,
                o.last_said.as_deref().unwrap_or("rodou")
            ));
        }
    }
    save(cfg, &o)?;
    // Chegou ao teto do dia nesta vez: o aviso sai agora, sem esperar a próxima. Vale o gasto de
    // hoje, e não o `r.day`: a vez que atravessa a meia-noite não gasta o dia novo.
    if per_day - spent_today(cfg, now) < 0.01 {
        day_ceiling(cfg, c, now, per_day)?;
    }
    if let Some(l) = line {
        tasks::once(
            cfg,
            c,
            "agenda",
            &format!("fim:{}", o.id),
            o.ws.clone(),
            now,
            json!({"linha": l}),
        )?;
    }
    Ok(())
}

/// O que a ordem cortada no limite de gasto diz no painel.
const CUT: &str = "parou no limite de gasto";
/// O que a ordem diz da vez que o limite de uso da conta cortou.
pub(crate) const LIMITED: &str = "parou no limite da conta";

/// A novidade vira uma tarefa pronta do painel; com `cut` (a causa do corte, a frase da conversa),
/// o que ela achou vira uma «sem conclusão»: a linha da conversa e o resultado no L3 da frente
/// saem do fim de tarefa de sempre (`tasks::record_end`).
#[allow(clippy::too_many_arguments)]
fn found_task(
    cfg: &Config,
    o: &Order,
    started: i64,
    now: i64,
    cut: Option<String>,
    text: String,
    summary: String,
    step: &Value,
    plan: Vec<tasks::Step>,
    sources: Vec<tasks::Source>,
) -> Res<()> {
    let id = tasks::new_id("pesquisa", now);
    let mut s = Saved {
        task: Task {
            id: id.clone(),
            kind: "pesquisa".into(),
            title: o.title.clone(),
            ws: o.ws.clone(),
            state: "pronto".into(),
            place: if o.repos.is_empty() {
                "todos os repositórios".into()
            } else {
                o.repos.join(", ")
            },
            started_at: started,
            ended_at: Some(now),
            summary: Some(summary),
            text: Some(text),
            plan,
            sources,
            cost: step["cost"].as_f64(),
            detail: vec![
                format!(
                    "da ordem agendada «{}» · {}",
                    o.title,
                    when(o, now, cfg.tz_hours)
                ),
                format!(
                    "{} · custou US$ {} em {} s",
                    step["model"].as_str().unwrap_or("?"),
                    comma(step["cost"].as_f64().unwrap_or(0.0)),
                    step["secs"].as_f64().unwrap_or(0.0).round()
                ),
            ],
            agenda: Some(o.id.clone()),
            ..Task::default()
        },
        pergunta: Some(o.text.clone()),
        repos: o.repos.clone(),
        web: step["web"] == true || step["terceiros"] == true,
        limpa: o.limpa,
        ..Saved::default()
    };
    if let Some(why) = cut {
        s.task.state = tasks::OPEN.into();
        // A última linha do detalhe é a que vai à conversa (`tasks::record_end`).
        s.task.detail.push(why);
    }
    tasks::save(&tasks::path(cfg, &id), &s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    /// 16/12/2026 (uma quarta) às 15:00 em UTC-3.
    const NOW: i64 = 1_797_444_000_000;

    fn cfg(name: &str) -> Config {
        let mut c = config(name);
        c.tz_hours = -3;
        c
    }

    fn at(day: &str, hour: &str) -> i64 {
        time::local_at(time::day_of(day).unwrap(), hour_min(hour).unwrap(), -3)
    }

    #[test]
    fn the_clock_reads_the_local_day() {
        assert_eq!(time::minute(NOW, -3), "2026-12-16 15:00");
        assert_eq!(DAYS[time::weekday(time::local_day(NOW, -3))], "qua");
    }

    /// A de uma vez só cai hoje se a hora ainda vem, senão amanhã; a data que passou é recusada.
    #[test]
    fn a_reminder_lands_today_tomorrow_or_is_refused() {
        let c = cfg("agenda-uma-vez");
        let o = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "conferir a versão no ar", "hora": "17:30"}),
            None,
            NOW,
        )
        .unwrap();
        assert_eq!(o.next, Some(at("2026-12-16", "17:30")));
        assert_eq!(when(&o, NOW, -3), "hoje às 17:30");
        assert_eq!(after(&o, o.start, -3), None);
        let o = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "x", "hora": "09:00"}),
            None,
            NOW,
        )
        .unwrap();
        assert_eq!(o.next, Some(at("2026-12-17", "09:00")));
        assert_eq!(when(&o, NOW, -3), "amanhã às 09:00");
        let e = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "x", "hora": "09:00", "data": "2026-12-15"}),
            None,
            NOW,
        );
        assert!(e.unwrap_err().to_string().contains("já passou"));
        assert!(create(&c, &json!({"tipo": "lembrete", "texto": "x"}), None, NOW).is_err());
        assert_eq!(all(&c).len(), 2);
    }

    /// A cada 15 min começa agora, segue a grade e acaba no «até»; sem «até», no fim do dia.
    #[test]
    fn an_interval_follows_its_grid_and_ends_by_itself() {
        let c = cfg("agenda-intervalo");
        let o = create(&c, &json!({"texto": "a versão no ar subiu?", "nome": "deploy de hoje", "cada_min": 15, "ate": "16:00", "ate_achar": true}), Some("deploy".into()), NOW).unwrap();
        assert_eq!(o.next, Some(NOW));
        assert_eq!(after(&o, NOW, -3), Some(NOW + 15 * 60_000));
        assert_eq!(after(&o, NOW + 7 * 60_000, -3), Some(NOW + 15 * 60_000));
        assert_eq!(after(&o, NOW + 45 * 60_000, -3), Some(NOW + 60 * 60_000));
        assert_eq!(after(&o, NOW + 60 * 60_000, -3), None);
        assert_eq!(when(&o, NOW, -3), "a cada 15 min até achar ou 16:00");
        // No recibo, que se lê dias depois, o «amanhã» leva a data, também o do prazo.
        let mut late = o.clone();
        (late.until_found, late.until) = (false, Some(at("2026-12-17", "18:00")));
        assert_eq!(
            promised(&late, -3),
            "a cada 15 min até amanhã, 17/12, 18:00"
        );
        let o = create(&c, &json!({"texto": "x", "cada_min": 60}), None, NOW).unwrap();
        assert_eq!(o.until, Some(at("2026-12-17", "00:00") - 1));
        assert_eq!(when(&o, NOW, -3), "a cada 1 h até 23:59");
        assert!(create(&c, &json!({"texto": "x", "cada_min": 2}), None, NOW).is_err());
        assert!(
            create(
                &c,
                &json!({"texto": "x", "cada_min": 15, "ate": "14:00"}),
                None,
                NOW
            )
            .is_err()
        );
    }

    /// Toda segunda às 9h: a próxima segunda, e a de depois.
    #[test]
    fn a_weekly_order_comes_back_on_its_days() {
        let c = cfg("agenda-semana");
        let o = create(&c, &json!({"texto": "os meus PRs abertos há mais de 3 dias", "nome": "PRs parados", "dias": ["seg"], "hora": "09:00"}), None, NOW).unwrap();
        assert_eq!(o.next, Some(at("2026-12-21", "09:00")));
        assert_eq!(after(&o, o.start, -3), Some(at("2026-12-28", "09:00")));
        assert_eq!(when(&o, NOW, -3), "toda segunda às 09:00");
        let s = shown(&o, NOW, -3, false);
        assert_eq!(s.next, "próxima seg 21/12 às 09:00");
        assert_eq!(s.cancel, format!("/cancelar {}", o.id));
        let o = create(
            &c,
            &json!({"texto": "x", "dias": ["qua", "seg", "sex"], "hora": "16:00"}),
            None,
            NOW,
        )
        .unwrap();
        assert_eq!(o.next, Some(at("2026-12-16", "16:00")));
        assert_eq!(when(&o, NOW, -3), "seg, qua e sex às 16:00");
        assert_eq!(days_text(&[0, 1, 2, 3, 4, 5, 6]), "todo dia");
        assert_eq!(days_text(&[6]), "todo sábado");
    }

    #[test]
    fn the_news_line_is_read_and_taken_out() {
        assert_eq!(
            news("Novidade: não\n\n## Resposta direta\n\nAinda 1.4.2."),
            (false, "## Resposta direta\n\nAinda 1.4.2.".into())
        );
        assert_eq!(
            news("[a resposta usou a web]\n\n**Novidade: sim**\nSubiu."),
            (true, "[a resposta usou a web]\n\nSubiu.".into())
        );
        assert!(news("sem a linha").0);
    }

    /// Cancelar tira do painel; a agenda não passa do teto de ordens ativas.
    #[test]
    fn cancel_and_the_ceiling() {
        let c = cfg("agenda-cancelar");
        let o = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "x", "hora": "17:30"}),
            None,
            NOW,
        )
        .unwrap();
        assert_eq!(panel(&c, NOW, None).len(), 1);
        assert_eq!(cancel(&c, &o.id).unwrap(), "cancelei «x»");
        assert!(panel(&c, NOW, None).is_empty());
        assert!(cancel(&c, "../fora").is_err());
        for _ in 0..MAX {
            let mut o = o.clone();
            o.id = format!("agenda:{}", all(&c).len());
            o.state = ACTIVE.into();
            save(&c, &o).unwrap();
        }
        let e = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "x", "hora": "17:30"}),
            None,
            NOW,
        );
        assert!(e.unwrap_err().to_string().contains("cancele uma"));
    }

    /// Com o leme fechado nada roda: ao abrir, uma linha diz o que passou, e a ordem segue da próxima
    /// vez; o lembrete que vence com o leme aberto grava o evento uma vez só.
    #[test]
    fn what_passed_closed_is_said_once_and_the_due_reminder_fires_once() {
        let c = cfg("agenda-perdeu");
        c.ensure_data_dir().unwrap();
        let db = crate::db::open(&c.db_path()).unwrap();
        let before = NOW - 3 * 3_600_000;
        let rem = create(&c, &json!({"tipo": "lembrete", "texto": "conferir a versão", "nome": "conferir a versão", "hora": "13:30"}), None, before).unwrap();
        let deploy = create(
            &c,
            &json!({"texto": "x", "nome": "deploy", "cada_min": 30, "ate": "14:00"}),
            None,
            before,
        )
        .unwrap();
        let weekly = create(
            &c,
            &json!({"texto": "x", "nome": "PRs", "dias": ["qua"], "hora": "14:00"}),
            None,
            before,
        )
        .unwrap();
        let t = tick(&c, &db, NOW, NOW - 1000, false).unwrap();
        assert!(t.start.is_none());
        let line = t.missed.unwrap();
        assert!(
            line.contains("o lembrete «conferir a versão» era hoje às 13:30"),
            "{line}"
        );
        assert!(
            line.contains("«deploy» não rodou 5 vezes e acabou"),
            "{line}"
        );
        assert!(line.contains("«PRs» não rodou hoje às 14:00"), "{line}");
        assert_eq!(load(&c, &rem.id).unwrap().state, "acabou");
        assert_eq!(load(&c, &deploy.id).unwrap().state, "acabou");
        assert_eq!(
            load(&c, &weekly.id).unwrap().next,
            Some(at("2026-12-23", "14:00"))
        );
        // De novo, nada: o que passou já foi dito.
        assert!(
            tick(&c, &db, NOW, NOW - 1000, false)
                .unwrap()
                .missed
                .is_none()
        );
        // O lembrete que vence agora, com dois núcleos abertos: um evento só.
        let soon = create(
            &c,
            &json!({"tipo": "lembrete", "texto": "beber água", "hora": "15:01"}),
            Some("geral".into()),
            NOW,
        )
        .unwrap();
        let due = soon.next.unwrap();
        for _ in 0..2 {
            let mut o = load(&c, &soon.id).unwrap();
            o.next = Some(due);
            save(&c, &o).unwrap();
            tick(&c, &db, due + 500, NOW - 1000, false).unwrap();
        }
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM event WHERE kind = 'lembrete'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(load(&c, &soon.id).unwrap().state, "acabou");
    }

    /// A pesquisa que vence pega a vez num núcleo só, uma por vez; no teto do dia, não roda e avisa
    /// uma vez.
    #[test]
    fn one_core_takes_the_run_and_the_day_ceiling_holds() {
        let c = cfg("agenda-vez");
        c.ensure_data_dir().unwrap();
        let db = crate::db::open(&c.db_path()).unwrap();
        let a = create(
            &c,
            &json!({"texto": "x", "nome": "a", "cada_min": 15}),
            None,
            NOW,
        )
        .unwrap();
        create(
            &c,
            &json!({"texto": "y", "nome": "b", "cada_min": 15}),
            None,
            NOW,
        )
        .unwrap();
        let t = tick(&c, &db, NOW + 100, NOW - 1000, false).unwrap();
        assert_eq!(t.start.as_ref().map(|o| o.id.clone()), Some(a.id.clone()));
        assert_eq!(load(&c, &a.id).unwrap().next, Some(NOW + 15 * 60_000));
        // O outro núcleo (ou este, ocupado) não pega a mesma vez nem outra ao mesmo tempo.
        let mut back = load(&c, &a.id).unwrap();
        back.next = Some(NOW);
        save(&c, &back).unwrap();
        let t = tick(&c, &db, NOW + 100, NOW - 1000, true).unwrap();
        assert!(t.start.is_none());
        let t = tick(&c, &db, NOW + 100, NOW - 1000, false).unwrap();
        assert_eq!(t.start.map(|o| o.title), Some("b".into()));
        // O dia gasto: a vez passa sem rodar e o aviso sai uma vez.
        let mut spent = load(&c, &a.id).unwrap();
        spent.day = time::date(NOW, -3);
        spent.spent = 9.0;
        spent.next = Some(NOW + 15 * 60_000);
        save(&c, &spent).unwrap();
        for _ in 0..2 {
            let t = tick(&c, &db, NOW + 15 * 60_000 + 100, NOW - 1000, false).unwrap();
            assert!(t.start.is_none());
        }
        let n: i64 = db
            .query_row(
                "SELECT count(*) FROM event WHERE kind = 'agenda' AND ref LIKE 'teto:%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            load(&c, &a.id).unwrap().last_said.as_deref(),
            Some("não rodou: teto do dia")
        );
    }

    /// O fim de uma vez cortada no limite, sem modelo: o que a pesquisa devolveria.
    fn cut_run(id: &str, cap: f64, day: bool) -> Ran {
        let step = json!({"t": "fundo", "model": "sonnet", "secs": 40.0, "cost": cap,
            "capped": true, "stopped": false});
        Ran {
            id: id.into(),
            started: time::now_ms(),
            cap,
            day,
            out: Ok(("achei metade".into(), step, Vec::new(), Vec::new())),
            seen: None,
        }
    }

    fn lines(db: &Connection, kind: &str) -> Vec<String> {
        let mut q = db
            .prepare("SELECT payload FROM event WHERE kind = ?1 ORDER BY id")
            .unwrap();
        q.query_map([kind], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|p| {
                let v: Value = serde_json::from_str(&p.unwrap()).unwrap();
                v["linha"].as_str().unwrap().to_string()
            })
            .collect()
    }

    /// A única tarefa que a vez deixou no painel.
    fn only_task(c: &Config) -> Saved {
        let mut found: Vec<_> = std::fs::read_dir(c.data_dir.join("tarefas"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .map(|e| tasks::load(&e.path()).unwrap())
            .collect();
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    fn every(c: &Config) -> Order {
        create(
            c,
            &json!({"texto": "x", "nome": "deploy", "cada_min": 15}),
            None,
            time::now_ms(),
        )
        .unwrap()
    }

    /// Uma ordem de 15 em 15 min cuja primeira vez o teto por vez cortou.
    fn cut_once(name: &str) -> (Config, Connection, Order) {
        let c = cfg(name);
        c.ensure_data_dir().unwrap();
        let db = crate::db::open(&c.db_path()).unwrap();
        let o = every(&c);
        finish(&c, &db, cut_run(&o.id, 0.3, false)).unwrap();
        (c, db, o)
    }

    /// Já na primeira vez, uma linha só, com o nome, o limite e onde ele muda.
    #[test]
    fn a_cut_run_says_why_the_first_time() {
        let (c, db, _) = cut_once("agenda-corte-causa");
        tasks::record_end(&c, &db, &only_task(&c)).unwrap();
        assert_eq!(
            lines(&db, "tarefa"),
            [
                "a ordem «deploy» parou no limite de US$ 0,30 por vez e não roda mais. O que achou \
                 está incompleto. O limite muda em Configurações › Agenda."
            ]
        );
        assert!(lines(&db, "agenda").is_empty(), "uma linha só");
    }

    /// O que ela achou fica, marcado como incompleto: nunca «pronto».
    #[test]
    fn a_cut_run_keeps_what_it_found_as_incomplete() {
        let (c, ..) = cut_once("agenda-corte-parcial");
        let s = only_task(&c);
        assert_eq!(s.task.state, tasks::OPEN);
        assert_eq!(
            s.task.summary.as_deref(),
            Some("Parou no limite de US$ 0,30 por vez e está incompleta. achei metade")
        );
        assert_eq!(s.task.text.as_deref(), Some("achei metade"));
    }

    /// Repetir só gastaria de novo: a ordem para na primeira vez.
    #[test]
    fn a_cut_order_does_not_run_again() {
        let (c, db, o) = cut_once("agenda-corte-repete");
        let after = load(&c, &o.id).unwrap();
        assert_eq!((after.state.as_str(), after.next), ("parou", None));
        let t = tick(&c, &db, o.next.unwrap() + 60 * 60_000, 0, false).unwrap();
        assert!(t.start.is_none());
    }

    /// Uma ordem com o dia já gasto em `spent`, que vence agora: de uma vez só ou de 15 em 15 min.
    fn due(name: &str, once: bool, spent: f64) -> (Config, Connection, Order, i64) {
        let c = cfg(name);
        c.ensure_data_dir().unwrap();
        let db = crate::db::open(&c.db_path()).unwrap();
        let mut o = every(&c);
        let now = time::now_ms();
        (o.day, o.spent, o.next) = (time::date(now, -3), spent, Some(now));
        if once {
            (o.every, o.until) = (None, None);
        }
        save(&c, &o).unwrap();
        (c, db, o, now)
    }

    fn starts(c: &Config, db: &Connection, now: i64) -> bool {
        tick(c, db, now, now - 1000, false).unwrap().start.is_some()
    }

    /// Cortada porque o dia acabou: o teto do dia é dito na hora, a linha da ordem não repete a
    /// causa, e a de uma vez só roda no dia seguinte.
    #[test]
    fn reaching_the_day_ceiling_is_said_at_once() {
        let (c, db, o, now) = due("agenda-teto-do-dia", true, 2.9);
        assert!(starts(&c, &db, now));
        finish(&c, &db, cut_run(&o.id, 0.1, true)).unwrap();
        let said = lines(&db, "agenda");
        assert_eq!(
            said,
            [
                "as ordens agendadas pararam no teto de hoje (US$ 3,00); nenhuma roda mais hoje. O \
                 teto muda em Configurações › Agenda."
            ]
        );
        tasks::record_end(&c, &db, &only_task(&c)).unwrap();
        assert_eq!(
            lines(&db, "tarefa"),
            ["a ordem «deploy»: o que achou está incompleto."]
        );
        let after = load(&c, &o.id).unwrap();
        assert_eq!(after.state, ACTIVE);
        let morning = after.next.unwrap();
        assert!(morning >= now + TOMORROW_MS);
        assert!(starts(&c, &db, morning + 100));
    }

    /// A de uma vez só que vence com o teto já cheio não se perde: roda no dia seguinte.
    #[test]
    fn a_single_run_held_by_the_day_ceiling_runs_the_next_day() {
        let (c, db, o, now) = due("agenda-teto-cheio", true, 3.0);
        assert!(!starts(&c, &db, now));
        let after = load(&c, &o.id).unwrap();
        assert_eq!(
            (after.state.as_str(), after.next),
            (ACTIVE, Some(now + TOMORROW_MS))
        );
        assert!(starts(&c, &db, now + TOMORROW_MS + 100));
    }

    /// Cortada pelo dia na última vez dela: a linha diz que não roda mais.
    #[test]
    fn a_day_cut_without_a_next_time_says_it_does_not_run_again() {
        let (c, db, mut o, now) = due("agenda-teto-ultima", false, 2.9);
        o.until = Some(now + 1000);
        save(&c, &o).unwrap();
        assert!(starts(&c, &db, now));
        finish(&c, &db, cut_run(&o.id, 0.1, true)).unwrap();
        tasks::record_end(&c, &db, &only_task(&c)).unwrap();
        assert_eq!(
            lines(&db, "tarefa"),
            ["a ordem «deploy»: o que achou está incompleto, e ela não roda mais."]
        );
        assert_eq!(load(&c, &o.id).unwrap().state, "acabou");
    }

    /// Cortada pelo limite da conta: nem feita, nem novidade, nem falha; a de uma vez só roda de
    /// novo quando o limite volta.
    #[test]
    fn a_run_cut_by_the_account_limit_runs_again_when_it_returns() {
        crate::brain::tests::use_fake_claude();
        let (mut c, db, mut o, now) = due("agenda-limite", true, 0.0);
        let repo = c.data_dir.join("loja");
        std::fs::create_dir_all(&repo).unwrap();
        c.repos = vec![("acme/loja".into(), repo)];
        (o.text, o.repos) = ("LIMITE: a versão subiu?".into(), vec!["acme/loja".into()]);
        save(&c, &o).unwrap();
        assert!(starts(&c, &db, now));
        // Pela saída do CLI, do worker ao fim da vez.
        let set = crate::settings::load(&c.conf_dir);
        finish(&c, &db, run(&c, &load(&c, &o.id).unwrap(), &set)).unwrap();
        let after = load(&c, &o.id).unwrap();
        assert_eq!(
            (after.state.as_str(), after.fails, after.limits),
            (ACTIVE, 0, 1)
        );
        assert_eq!(after.last_said.as_deref(), Some(LIMITED));
        assert_eq!(lines(&db, "limite").len(), 1);
        assert!(lines(&db, "agenda").is_empty());
        tasks::record_end(&c, &db, &only_task(&c)).unwrap();
        assert_eq!(
            lines(&db, "tarefa"),
            ["a ordem «deploy»: o que achou está incompleto."]
        );
        // O leme fechado na hora da volta não a perde: roda ao abrir.
        let back = after.next.unwrap();
        let later = back + 3_600_000;
        assert!(tick(&c, &db, later, later, false).unwrap().start.is_some());
    }

    /// A vez que termina inteira e gasta o que faltava do dia também avisa.
    #[test]
    fn a_whole_run_that_spends_the_day_says_so() {
        let (c, db, o, now) = due("agenda-teto-inteira", false, 0.0);
        assert!(starts(&c, &db, now));
        let mut r = cut_run(&o.id, 3.0, false);
        if let Ok((_, step, ..)) = &mut r.out {
            step["capped"] = false.into();
        }
        finish(&c, &db, r).unwrap();
        assert_eq!(lines(&db, "agenda").len(), 1);
    }
}
