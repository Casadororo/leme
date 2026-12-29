//! Quanto cada trabalho custou. O Claude Code grava o total dele na conversa (`cost-state`, subagentes e cache
//! incluídos) quando o processo da sessão sai, o que pode vir uma hora depois do fim. Até lá, e quando esse total
//! fica abaixo da soma das mensagens, o leme soma o uso de cada uma pelos preços publicados e diz «cerca de». A leitura segue de onde parou: `<id>.custo.json`, ao
//! lado da tarefa.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::Config;
use crate::{Res, db, tasks, time};

/// US$ por milhão de tokens: entrada, saída, leitura do cache, escrita de 5 min e de 1 h.
/// Fonte: https://platform.claude.com/docs/en/about-claude/pricing, lida em 29/12/2026. Modelo que não está aqui
/// não tem preço inventado: a ficha mostra os tokens.
fn price(model: &str) -> Option<[f64; 5]> {
    // O nome pode vir com a data no fim (`claude-haiku-4-5-20251001`).
    let name = match model.rsplit_once('-') {
        Some((name, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => model,
    };
    Some(match name {
        "claude-fable-5-2" => [8.0, 40.0, 0.2, 10.0, 16.0],
        "claude-fable-5-1" => [10.0, 50.0, 0.25, 12.5, 20.0],
        "claude-opus-5-6" | "claude-opus-5-5" => [4.0, 20.0, 0.2, 5.0, 8.0],
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6" => {
            [5.0, 25.0, 0.5, 6.25, 10.0]
        }
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => [2.0, 10.0, 0.1, 2.5, 4.0],
        "claude-sonnet-5" => [2.0, 10.0, 0.2, 2.5, 4.0],
        "claude-sonnet-4-6" => [3.0, 15.0, 0.3, 3.75, 6.0],
        // Até 100 mil tokens no pedido; acima, cinco vezes (em `message`).
        "claude-haiku-5-5" => [0.1, 0.5, 0.01, 0.125, 0.2],
        "claude-haiku-4-5" => [1.0, 5.0, 0.1, 1.25, 2.0],
        _ => return None,
    })
}

/// Uma resposta do modelo: o preço dela, quando se sabe o do modelo, e os tokens.
fn message(model: &str, usage: &Value) -> (Option<f64>, u64) {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let input = n(&usage["input_tokens"]);
    let output = n(&usage["output_tokens"]);
    let read = n(&usage["cache_read_input_tokens"]);
    let written = n(&usage["cache_creation_input_tokens"]);
    let hour = n(&usage["cache_creation"]["ephemeral_1h_input_tokens"]).min(written);
    let tokens = input + output + read + written;
    let usd = price(model).map(|p| {
        let parts = [input, output, read, written - hour, hour];
        let mut usd: f64 = parts.iter().zip(p).map(|(n, p)| *n as f64 * p).sum::<f64>() / 1e6;
        if model.starts_with("claude-haiku-5-5") && input + read + written > 100_000 {
            usd *= 5.0;
        }
        if usage["speed"] == "fast" {
            usd *= 2.0;
        }
        if usage["inference_geo"] == "us" {
            usd *= 1.1;
        }
        // A busca na web se cobra por pedido: US$ 10 por mil.
        usd + n(&usage["server_tool_use"]["web_search_requests"]) as f64 * 0.01
    });
    (usd, tokens)
}

/// O que já se leu da conversa de um trabalho.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Tally {
    /// Até onde cada arquivo já foi lido.
    read: BTreeMap<String, u64>,
    /// Por id da mensagem, que se repete a cada bloco dela e na cópia de um subagente: o preço, os tokens e a
    /// hora.
    messages: BTreeMap<String, (Option<f64>, u64, i64)>,
    /// O total do Claude Code e até que hora ele vale.
    cli: Option<(f64, i64)>,
    /// O Claude Code disse que o total dele não tem o preço de algum modelo.
    partial: bool,
    /// A hora da última linha da conversa principal.
    last: i64,
    /// Quanto deste trabalho já foi ao log do mês.
    logged: f64,
}

#[derive(Debug, PartialEq)]
enum Total {
    /// Em dólares; `true` quando parte é conta do leme.
    Usd(f64, bool),
    Tokens(u64),
}

impl Tally {
    /// Lê as linhas inteiras que chegaram ao arquivo desde a última vez.
    fn take(&mut self, file: &Path, main: bool) {
        let key = file.display().to_string();
        let mut at = self.read.get(&key).copied().unwrap_or(0);
        let Ok(mut f) = File::open(file) else {
            return;
        };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < at {
            at = 0;
        }
        if len == at || f.seek(SeekFrom::Start(at)).is_err() {
            return;
        }
        let mut f = BufReader::new(f);
        let mut line = Vec::new();
        loop {
            line.clear();
            // A linha que ainda está sendo escrita fica para a próxima vez.
            match f.read_until(b'\n', &mut line) {
                Ok(n) if n > 0 && line.ends_with(b"\n") => at += n as u64,
                _ => break,
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&line) {
                self.line(&v, main);
            }
        }
        self.read.insert(key, at);
    }

    fn line(&mut self, v: &Value, main: bool) {
        let at = v["timestamp"].as_str().and_then(time::parse_iso_ms);
        if main && let Some(at) = at {
            self.last = self.last.max(at);
        }
        if main && v["type"] == "cost-state" {
            if let Some(usd) = v["totalCostUSD"].as_f64() {
                // Ele soma o processo inteiro, também depois de retomado.
                self.cli = Some((usd, self.last));
                self.partial = v["hasUnknownModelCost"] == true;
            }
            return;
        }
        let m = &v["message"];
        let model = m["model"].as_str().unwrap_or_default();
        // `<synthetic>`: o aviso que o CLI inventa, sem modelo nenhum.
        if v["type"] != "assistant" || !m["usage"].is_object() || model.starts_with('<') {
            return;
        }
        let Some(id) = m["id"].as_str() else {
            return;
        };
        let (usd, tokens) = message(model, &m["usage"]);
        self.messages
            .insert(id.into(), (usd, tokens, at.unwrap_or(self.last)));
    }

    fn total(&self) -> Option<Total> {
        let (base, until) = self.cli.unwrap_or((0.0, i64::MIN));
        let after = || self.messages.values().filter(move |m| m.2 > until);
        if self.cli.is_none() && self.messages.is_empty() {
            return None;
        }
        if self.partial || after().any(|m| m.0.is_none()) {
            return Some(Total::Tokens(self.messages.values().map(|m| m.1).sum()));
        }
        // Há conversa em que o total cobre só um pedaço dela (medido: US$ 2,61 onde as mensagens somam US$ 63):
        // nunca menos que a soma do que veio até ele.
        let before: f64 = self
            .messages
            .values()
            .filter(|m| m.2 <= until)
            .filter_map(|m| m.0)
            .sum();
        let short = before > base * 1.01;
        let about = self.cli.is_none() || short || after().next().is_some();
        let usd = if short { before } else { base } + after().filter_map(|m| m.0).sum::<f64>();
        Some(Total::Usd(usd, about))
    }
}

/// Os transcripts dos subagentes, também os de workflow.
fn under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for path in rd.flatten().map(|e| e.path()) {
        if path.is_dir() {
            under(&path, out);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

fn line(total: &Total) -> String {
    match total {
        Total::Usd(usd, about) => format!(
            "custou {}US$ {}",
            if *about { "cerca de " } else { "" },
            format!("{usd:.2}").replace('.', ",")
        ),
        Total::Tokens(n) if *n >= 1_000_000 => format!(
            "usou {} milhões de tokens",
            format!("{:.1}", *n as f64 / 1e6).replace('.', ",")
        ),
        Total::Tokens(n) => format!("usou {} mil tokens", n.div_ceil(1000)),
    }
}

/// Atualiza o custo do trabalho: o que a ficha mostra e o que o `/custo` soma.
pub fn count(cfg: &Config, path: &Path) {
    if let Err(e) = try_count(cfg, path) {
        eprintln!("leme: não somei o custo de {}: {e}", path.display());
    }
}

/// Os trabalhos que rodam ou acabaram há pouco, contados agora (o `/custo`).
pub fn count_recent(cfg: &Config, now: i64) {
    for s in tasks::all(cfg) {
        let recent = s.task.ended_at.is_none_or(|e| now - e <= tasks::SHOWN_MS);
        if recent && s.task.kind == "trabalho" {
            count(cfg, &tasks::path(cfg, &s.task.id));
        }
    }
}

fn try_count(cfg: &Config, path: &Path) -> Res<()> {
    let s = tasks::load(path)?;
    let Some(conversa) = s.conversa.as_deref() else {
        return Ok(());
    };
    if cfg.backend != crate::config::Backend::Claude || s.task.kind != "trabalho" {
        return Ok(());
    }
    let pasta = s.pasta.as_deref().unwrap_or_default();
    let Some(main) = crate::agents::transcript(&cfg.claude_dir, pasta, conversa) else {
        return Ok(());
    };
    // O app e a TUI passam por aqui: um soma de cada vez.
    let Some(_held) = tasks::try_lock(path, "custo-trava")? else {
        return Ok(());
    };
    let kept = path.with_extension("custo.json");
    let mut tally: Tally = std::fs::read_to_string(&kept)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let before = tally.read.clone();
    tally.take(&main, true);
    let mut subagents = Vec::new();
    under(&main.with_extension("").join("subagents"), &mut subagents);
    for file in subagents {
        tally.take(&file, false);
    }
    if tally.read == before {
        return Ok(());
    }
    let Some(total) = tally.total() else {
        return tasks::replace(&kept, &serde_json::to_string(&tally)?);
    };
    let (usd, about) = match total {
        Total::Usd(usd, about) => (Some(usd), about),
        Total::Tokens(_) => (None, false),
    };
    let shown = line(&total);
    tasks::edit(path, |x| {
        x.task
            .detail
            .retain(|d| !d.starts_with("custou ") && !d.starts_with("usou "));
        x.task.detail.push(shown);
        x.task.cost = usd;
        Ok(())
    })?;
    // Ao log vai o que mudou desde a última vez, no dia da última mensagem: o trabalho de ontem não vira gasto
    // de hoje.
    if let Some(usd) = usd
        && (usd - tally.logged).abs() >= 0.001
    {
        let at = tally.messages.values().map(|m| m.2).max();
        let at = at.unwrap_or(tally.last).max(s.task.started_at);
        let mut log = db::Log::new(cfg.data_dir.join("log"));
        let record = json!({"t": "trabalho", "at": at, "ws": s.task.ws, "tarefa": s.task.id,
            "cost": usd - tally.logged, "cerca": about});
        log.append(at, &record.to_string())?;
        log.sync()?;
        tally.logged = usd;
    }
    tasks::replace(&kept, &serde_json::to_string(&tally)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::tests::config;

    fn said(id: &str, model: &str, at: &str, output: u64) -> String {
        let usage = json!({"input_tokens": 0, "output_tokens": output, "cache_read_input_tokens": 0,
            "cache_creation_input_tokens": 0});
        format!(
            "{}\n",
            json!({"type": "assistant", "timestamp": at,
                "message": {"id": id, "model": model, "usage": usage}})
        )
    }

    #[test]
    fn a_job_costs_what_the_cli_says_and_until_then_what_its_messages_add_up_to() {
        let mut cfg = config("custo-do-trabalho");
        cfg.claude_dir = cfg.data_dir.join("claude");
        let project = cfg.claude_dir.join("projects/-p");
        std::fs::create_dir_all(project.join("c1/subagents")).unwrap();
        cfg.ensure_data_dir().unwrap();
        let s = tasks::Saved {
            task: tasks::Task {
                id: "trabalho:x".into(),
                kind: "trabalho".into(),
                detail: vec!["pasta p".into()],
                ..Default::default()
            },
            conversa: Some("c1".into()),
            pasta: Some("/p".into()),
            ..Default::default()
        };
        let path = tasks::path(&cfg, &s.task.id);
        tasks::save(&path, &s).unwrap();
        let cost = || {
            let t = tasks::load(&path).unwrap().task;
            (
                t.detail.last().cloned().unwrap_or_default(),
                t.detail.len(),
                t.cost,
            )
        };
        let logged = || -> f64 {
            let dir = cfg.data_dir.join("log");
            let text = std::fs::read_to_string(dir.join("2026-12.jsonl")).unwrap();
            text.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter_map(|v| v["cost"].as_f64())
                .sum()
        };

        // Dois blocos da mesma resposta contam uma vez; o subagente soma; a linha pela metade espera.
        let main = project.join("c1.jsonl");
        let first = said("m1", "claude-sonnet-5-6", "2026-12-29T10:00:00Z", 100_000);
        let mut text = format!("{first}{first}{{\"type\":\"assist");
        std::fs::write(&main, &text).unwrap();
        std::fs::write(
            project.join("c1/subagents/agent-a.jsonl"),
            said(
                "m2",
                "claude-opus-5-6-20260101",
                "2026-12-29T09:59:59Z",
                100_000,
            ),
        )
        .unwrap();
        count(&cfg, &path);
        assert_eq!(cost().0, "custou cerca de US$ 3,00");
        assert!((logged() - 3.0).abs() < 1e-9);

        // O total do Claude Code que não cobre a conversa toda não vale: fica a soma das mensagens.
        let short =
            json!({"type": "cost-state", "totalCostUSD": 0.5, "hasUnknownModelCost": false});
        text = format!("{first}{first}{short}\n");
        std::fs::write(&main, &text).unwrap();
        count(&cfg, &path);
        assert_eq!(cost().0, "custou cerca de US$ 3,00");

        // O total do Claude Code vale mais que a conta do leme, e não é «cerca de».
        let full = json!({"type": "cost-state", "totalCostUSD": 3.5, "hasUnknownModelCost": false});
        text += &format!("{full}\n");
        std::fs::write(&main, &text).unwrap();
        count(&cfg, &path);
        assert_eq!(cost(), ("custou US$ 3,50".into(), 2, Some(3.5)));

        // Retomado, o que vem depois do total se soma a ele.
        text += &said("m3", "claude-sonnet-5-6", "2026-12-29T11:00:00Z", 50_000);
        std::fs::write(&main, &text).unwrap();
        count(&cfg, &path);
        assert_eq!(cost().0, "custou cerca de US$ 4,00");
        assert!((logged() - 4.0).abs() < 1e-9);

        // Modelo sem preço: os tokens, sem dólar inventado.
        text += &said("m4", "claude-novo-9", "2026-12-29T12:00:00Z", 1_000);
        std::fs::write(&main, &text).unwrap();
        count(&cfg, &path);
        assert_eq!(cost(), ("usou 251 mil tokens".into(), 2, None));
    }

    #[test]
    fn the_haiku_costs_more_past_a_hundred_thousand_tokens_in_the_request() {
        let usd = |read: u64| {
            let usage =
                json!({"input_tokens": 0, "output_tokens": 0, "cache_read_input_tokens": read});
            message("claude-haiku-5-5", &usage).0.unwrap()
        };
        assert!((usd(100_000) - 0.001).abs() < 1e-12);
        assert!((usd(200_000) - 0.01).abs() < 1e-12);
    }
}
