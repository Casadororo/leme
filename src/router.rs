//! A rota de uma mensagem. Há uma conversa só (`fronts::GERAL`): o roteador de antes (voto das
//! entidades, margem de BM25 sobre os cartões, janela do fio) morreu, porque cada camada entre o
//! operador e o modelo perdia o fio sem avisar. Sobra o `@frente` explícito, para quem quer separar
//! um assunto, e a conversa de uma tarefa aberta.

use crate::fronts::{Front, GERAL, slug};

/// A janela do fio: uma resposta até 30 min depois continua a conversa que a tela mostra.
pub const STICKY_MS: i64 = 30 * 60_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    Explicit,
    /// A conversa de sempre.
    Sticky,
    /// `/mover`.
    Moved,
    /// O cérebro devolveu `[rota: x]`.
    Brain,
    /// A conversa de uma tarefa aberta (`/abrir`).
    Task,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub ws: String,
    pub why: Why,
}

impl Route {
    /// A linha que aparece antes da resposta.
    pub fn line(&self) -> String {
        // A frente de uma tarefa tem o id dela por nome: a linha diz só que é a conversa da tarefa.
        match self.why {
            Why::Task => format!("→ {}", self.why_text()),
            _ => format!("→ {} · {}", self.ws, self.why_text()),
        }
    }

    /// Por que a mensagem foi para essa frente, em palavras.
    pub fn why_text(&self) -> String {
        match &self.why {
            Why::Explicit => "pedida com @".to_string(),
            Why::Sticky => "continua".into(),
            Why::Moved => "movida".into(),
            Why::Brain => "o cérebro pediu".into(),
            Why::Task => "conversa da tarefa".into(),
        }
    }
}

/// A rota de uma mensagem: `@frente` no começo leva à frente que existe, e a frente pedida assim
/// segue por 30 min (`current`: a frente do último turno e quando foi); o resto vai para a conversa
/// principal. Devolve a rota e o texto sem o `@frente`.
pub fn route(
    fronts: &[Front],
    msg: &str,
    current: Option<(&str, i64)>,
    now: i64,
) -> (Route, String) {
    let text = msg.trim();
    if let Some(rest) = text.strip_prefix('@') {
        let (name, body) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let s = slug(name);
        if let Some(f) = fronts.iter().find(|f| f.id == s || slug(&f.name) == s) {
            let r = Route {
                ws: f.id.clone(),
                why: Why::Explicit,
            };
            return (r, body.trim().to_string());
        }
    }
    let ws = current
        .filter(|(ws, at)| {
            *ws != GERAL && now - at < STICKY_MS && fronts.iter().any(|f| f.id == *ws)
        })
        .map_or(GERAL, |(ws, _)| ws);
    let r = Route {
        ws: ws.to_string(),
        why: Why::Sticky,
    };
    (r, text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fronts::State;

    fn front(id: &str) -> Front {
        Front {
            id: id.into(),
            name: id.into(),
            last_active: 0,
            state: State::Ativa,
        }
    }

    /// Sem `@`, tudo vai para a conversa principal, qualquer que seja o assunto; com `@frente` que
    /// existe, vai para ela e o texto perde o `@`, e ela segue por 30 min; com `@` que não existe, o
    /// texto fica inteiro.
    #[test]
    fn one_conversation_and_an_explicit_front() {
        let fronts = [front("geral"), front("fretes")];
        let (r, body) = route(&fronts, "  e o prazo da tabela_pedidos? ", None, 0);
        assert_eq!((r.ws.as_str(), r.why), ("geral", Why::Sticky));
        assert_eq!(body, "e o prazo da tabela_pedidos?");
        let (r, body) = route(&fronts, "@fretes e o prazo?", None, 0);
        assert_eq!((r.ws.as_str(), r.why), ("fretes", Why::Explicit));
        assert_eq!(body, "e o prazo?");
        let (r, body) = route(&fronts, "@ninguem oi", None, 0);
        assert_eq!(r.ws, "geral");
        assert_eq!(body, "@ninguem oi");
        // A frente pedida segue até a janela passar.
        let (r, _) = route(&fronts, "e então?", Some(("fretes", 1_000)), 2_000);
        assert_eq!(r.ws, "fretes");
        let (r, _) = route(
            &fronts,
            "e então?",
            Some(("fretes", 1_000)),
            1_000 + STICKY_MS,
        );
        assert_eq!(r.ws, "geral");
    }
}
