//! O que o núcleo confere na resposta do cérebro, em código e não no prompt: pedido que precisa do
//! modelo forte desde o começo (consulta, código que o operador vai rodar), «não achei» dito com
//! fontes por tentar (sobe uma vez, no modelo forte, antes de a resposta chegar) e os títulos do
//! estilo de resposta da conta, que o plugin de uma organização injeta no cérebro e que a tela do
//! leme não usa.

/// O pedido é uma consulta ou um código que o operador vai rodar como está: o turno nasce no modelo
/// forte, porque o «pensar fundo» pedido ao próprio cérebro ligou 0 vezes em 26 respostas.
pub fn needs_strong(msg: &str) -> bool {
    const WORDS: &[&str] = &[
        "sql",
        "sqls",
        "query",
        "queries",
        "consulta",
        "consultas",
        "select",
    ];
    msg.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|w| WORDS.contains(&w))
}

/// O que o cérebro lê antes de escrever uma consulta: as regras do repositório (já no turno) e a
/// conferência na fonte. Vai junto da mensagem quando `needs_strong`.
pub const QUERY_RULE: &str = "[leme · consulta ou código que o operador vai rodar: antes de \
    escrever, leia as regras do repositório que vieram acima (a seção de consulta do \
    CLAUDE.local.md e as de .claude/rules/) e confira cada tabela, coluna e função na fonte (Grep \
    ou Read no código, ou `verificar`). O que você não conferiu vai marcado como hipótese, nunca \
    como fato; nunca invente nome de tabela ou de coluna]";

/// Os jeitos de desistir.
const PHRASES: &[&str] = &[
    "não achei",
    "nao achei",
    "não consegui achar",
    "não consegui encontrar",
    "não encontrei",
    "não localizei",
    "não achou",
    "não há card",
    "não existe card",
    "me passar o número",
    "me passar o link",
    "me passe o número",
    "me passe o link",
];

/// A resposta desiste («não achei», «não consegui achar», «me passe o número»): o começo dela.
pub fn gave_up(reply: &str) -> bool {
    let head: String = reply.chars().take(240).collect::<String>().to_lowercase();
    PHRASES.iter().any(|p| head.contains(p))
}

/// O começo da resposta ainda pode virar uma desistência (é o começo de uma das frases): enquanto
/// for, a tela espera mais um pedaço; quando deixa de ser, o texto segue.
pub fn may_give_up(prefix: &str) -> bool {
    let p = prefix.trim_start().to_lowercase();
    PHRASES
        .iter()
        .any(|ph| ph.starts_with(&p) || p.contains(ph))
}

/// As fontes que o cérebro tem para procurar e a ferramenta de cada uma, para dizer as que ele não
/// tentou. `cards`: o conector de cards está configurado.
fn sources(cards: bool) -> Vec<(&'static str, &'static [&'static str])> {
    let mut v: Vec<(&str, &[&str])> = vec![
        (
            "a memória, abrindo inteira a rodada que parecer certa (rodada)",
            &["recall", "entity", "rodada"],
        ),
        (
            "as sessões antigas do Claude Code, com Grep na pasta de sessões",
            &["Grep"],
        ),
        ("o Slack (ler_slack)", &["ler_slack"]),
        (
            "o código e o histórico do repositório (aprofundar, ou git e gh pelo Bash)",
            &["aprofundar", "Bash", "Read"],
        ),
    ];
    if cards {
        v.insert(
            1,
            (
                "os cards, buscando por texto com outra formulação (ler_cards)",
                &["ler_cards"],
            ),
        );
    }
    v
}

/// A segunda olhada: a resposta desistiu e ainda há fonte por tentar. Devolve a mensagem que o núcleo
/// manda ao cérebro, já no modelo forte, com o que ele não tentou; `None` se a resposta não desistiu
/// ou se ele já tentou tudo (então «não achei» vale, com o onde procurou).
pub fn second_look(reply: &str, tools: &[String], cards: bool) -> Option<String> {
    if !gave_up(reply) {
        return None;
    }
    let used = |names: &[&str]| {
        tools.iter().any(|t| {
            names
                .iter()
                .any(|n| t.rsplit("__").next() == Some(n) || t.starts_with(n))
        })
    };
    let todo: Vec<&str> = sources(cards)
        .into_iter()
        .filter(|(_, names)| !used(names))
        .map(|(what, _)| what)
        .collect();
    if todo.is_empty() {
        return None;
    }
    Some(format!(
        "[leme · antes de dizer que não achou] Sua resposta ia desistir, mas ainda há onde procurar. \
         Você não tentou: {}. Tente agora essas fontes (uma busca vazia ou parcial não prova que o \
         dado não existe; um card pode estar numa coluna de feito, e o número pode estar no corpo de \
         uma rodada da memória que o recorte não mostrou). Responda de novo: o que achou, ou, só se \
         tudo falhou, «não achei» numa frase dizendo onde procurou.]",
        todo.join("; ")
    ))
}

/// Os títulos do estilo de resposta da organização, sozinhos numa linha («**Resposta direta**»,
/// «## O que encontrei»), que a tela do leme não usa: saem do texto, e o resto da resposta fica.
pub fn strip_style(text: &str) -> String {
    const TITLES: &[&str] = &[
        "resposta direta",
        "o que encontrei",
        "próximo passo",
        "o problema",
        "o que fazer",
        "por que acontece",
        "o que mudou",
        "o que não foi verificado",
    ];
    let is_title = |l: &str| {
        let t = l
            .trim()
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .trim_end_matches(':')
            .trim_matches('*')
            .trim()
            .to_lowercase();
        !l.trim().is_empty() && TITLES.contains(&t.as_str())
    };
    let kept: Vec<&str> = text.lines().filter(|l| !is_title(l)).collect();
    // Sem os títulos, as linhas em branco de antes e de depois dele colavam duas.
    let mut out = String::new();
    let mut blank = 0;
    for l in kept {
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_start_on_the_strong_model_and_cards_do_not() {
        assert!(needs_strong("gera o sql do relatório"));
        assert!(needs_strong("faz a consulta dos pedidos"));
        assert!(!needs_strong("acha o card da api de relatórios"));
        assert!(!needs_strong("o que a gente decidiu sobre o frete?"));
    }

    #[test]
    fn giving_up_with_sources_left_goes_back_once_to_try_them() {
        let reply = "Não consegui achar o estado desse card. Se você me passar o número…";
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Só tentou a memória e um card: faltam o Slack, as sessões e o código.
        let n = second_look(
            reply,
            &t(&["mcp__leme__recall", "mcp__leme__ler_cards"]),
            true,
        )
        .unwrap();
        assert!(
            n.contains("sessões antigas") && n.contains("Slack") && n.contains("aprofundar"),
            "{n}"
        );
        assert!(!n.contains("(ler_cards)") && !n.contains("(rodada)"), "{n}");
        // Tentou tudo: «não achei» vale.
        let all = t(&[
            "mcp__leme__recall",
            "mcp__leme__ler_cards",
            "Grep",
            "mcp__leme__ler_slack",
            "mcp__leme__aprofundar",
        ]);
        assert!(second_look(reply, &all, true).is_none());
        // Uma resposta que achou não volta.
        assert!(second_look("Está em Revisão, com o Ana.", &[], true).is_none());
        // Sem o conector de cards, ele não é cobrado.
        let n = second_look(reply, &[], false).unwrap();
        assert!(!n.contains("ler_cards"), "{n}");
    }

    #[test]
    fn the_style_titles_leave_and_the_reply_stays() {
        let t = "**Resposta direta**\n\nTem: o card 4821, feito.\n\n**O que encontrei**\n\nEstá em Concluído.\n\n## Próximo passo:\nNenhum.";
        assert_eq!(
            strip_style(t),
            "Tem: o card 4821, feito.\n\nEstá em Concluído.\n\nNenhum."
        );
        // Texto sem título não muda, e «Resposta direta» no meio de uma frase fica.
        let ok = "Eu dei uma resposta direta: sim.";
        assert_eq!(strip_style(ok), ok);
    }
}
