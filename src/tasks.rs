//! As tarefas do painel da direita: um tipo de item só para tudo o que trabalha fora da conversa
//! (uma sessão do Claude Code, um agente que o leme subiu, a pesquisa, o card). Cada fonte manda ao
//! painel só o que mudou desde a leitura anterior (`Seen`): `Out::Task` para a tarefa nova ou
//! mudada, `Out::TaskGone` para a que sumiu.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Os estados do painel, na ordem em que aparecem: o que pede o operador primeiro. Os sete do
/// desenho e `pronto`, a tarefa que terminou com um resultado ainda não aberto.
pub const STATES: [&str; 8] = [
    "atenção",
    "pronto",
    "rodando",
    "esperando",
    "falhou",
    "feito",
    "cancelado",
    "inativo",
];

/// Um item do painel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Task {
    /// Único entre os tipos: `sessao:<id da sessão>`, …
    pub id: String,
    /// `sessão`, `agente`, `pesquisa` ou `card`.
    pub kind: String,
    pub title: String,
    /// A frente, quando se sabe.
    pub ws: Option<String>,
    /// Um dos `STATES`.
    pub state: String,
    /// Onde: o repositório ou a pasta.
    pub place: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub started_at: i64,
    #[cfg_attr(test, ts(type = "number | null"))]
    pub ended_at: Option<i64>,
    /// `há 12 min`, desde o começo.
    pub since: String,
    /// A linha ao vivo de quem está rodando.
    pub progress: Option<String>,
    /// O resultado em até duas linhas, à vista sem abrir.
    pub summary: Option<String>,
    /// O que o clique mostra antes do texto: a pasta, o estado como veio da fonte, o id.
    pub detail: Vec<String>,
    /// O texto longo que o clique mostra: a última mensagem, a resposta.
    pub text: Option<String>,
    /// A linha que «abrir» manda ao núcleo, como se o operador a digitasse; sem ela, não há «abrir».
    pub open: Option<String>,
}

/// O que uma fonte já mandou ao painel.
#[derive(Default)]
pub struct Seen(HashMap<String, Task>);

impl Seen {
    /// As tarefas novas ou mudadas desde a leitura anterior, e os ids das que sumiram.
    pub fn diff(&mut self, now: Vec<Task>) -> (Vec<Task>, Vec<String>) {
        let ids: std::collections::HashSet<&str> = now.iter().map(|t| t.id.as_str()).collect();
        let mut gone: Vec<String> = self
            .0
            .keys()
            .filter(|k| !ids.contains(k.as_str()))
            .cloned()
            .collect();
        gone.sort();
        for id in &gone {
            self.0.remove(id);
        }
        let mut changed = Vec::new();
        for t in now {
            if self.0.get(&t.id) != Some(&t) {
                self.0.insert(t.id.clone(), t.clone());
                changed.push(t);
            }
        }
        (changed, gone)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn task(id: &str, state: &str) -> Task {
        Task {
            id: id.into(),
            kind: "sessão".into(),
            title: id.into(),
            ws: None,
            state: state.into(),
            place: "loja".into(),
            started_at: 0,
            ended_at: None,
            since: "agora".into(),
            progress: None,
            summary: None,
            detail: vec![],
            text: None,
            open: None,
        }
    }

    /// Só o que mudou vai ao painel; o que sumiu da fonte sai dele.
    #[test]
    fn sends_only_what_changed_and_what_went_away() {
        let mut seen = Seen::default();
        let (new, gone) = seen.diff(vec![task("a", "rodando"), task("b", "feito")]);
        assert_eq!((new.len(), gone.len()), (2, 0));
        let (new, gone) = seen.diff(vec![task("a", "rodando"), task("b", "feito")]);
        assert!(new.is_empty() && gone.is_empty());
        let (new, gone) = seen.diff(vec![task("a", "atenção"), task("c", "rodando")]);
        assert_eq!(
            new.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(gone, ["b"]);
        let (new, gone) = seen.diff(vec![]);
        assert!(new.is_empty());
        assert_eq!(gone, ["a", "c"]);
    }
}
