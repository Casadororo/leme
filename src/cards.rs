//! Cards pelo conector da conta (`.claude/rules/seguranca.md`). Criar card é visível a outras
//! pessoas: T2, cartão com o texto e o quadro exatos e o Enter. Dois trabalhadores, como no Slack: o
//! escritor só tem a ferramenta de criar, e o portão só deixa passar o texto e o quadro aprovados,
//! uma vez; o leitor só tem a de ler e relê o card criado.

use crate::Res;
use crate::config::Config;
use crate::worker::{self, BLOCKED, Kind};
use serde_json::{Value, json};
use std::time::Duration;

/// O escritor e o leitor: Haiku, esforço baixo, até US$ 0,25 e 3 min por chamada.
const KIND: Kind = Kind {
    model: "haiku",
    effort: "low",
    cap_usd: 0.25,
    deadline: Duration::from_secs(180),
    task: None,
};

/// Os quadros do `cards.toml`, para o cérebro escolher. Vazio: o leme não abre card.
pub fn boards(cfg: &Config) -> Vec<&str> {
    if cfg.cards.create.is_empty() || cfg.cards.read.is_empty() {
        return Vec::new();
    }
    cfg.cards.boards.iter().map(|(k, _)| k.as_str()).collect()
}

/// A entrada da criação aprovada: os argumentos fixos do quadro e o texto.
pub fn approved(cfg: &Config, args: &Value) -> Res<Value> {
    if boards(cfg).is_empty() {
        return Err(
            "nenhum quadro configurado: o cards.toml do leme diz o conector e os quadros".into(),
        );
    }
    let board = args["quadro"].as_str().ok_or("falta o quadro")?;
    let Some((_, fixed)) = cfg.cards.boards.iter().find(|(k, _)| k == board) else {
        return Err(format!(
            "não conheço o quadro «{board}»; os quadros são: {}",
            boards(cfg).join(", ")
        )
        .into());
    };
    let text = args["texto"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("falta o texto")?;
    let mut input = Value::Object(fixed.clone());
    input[&cfg.cards.text_field] = text.into();
    Ok(input)
}

/// O destino, para o cartão: o quadro e os argumentos fixos dele.
pub fn target(cfg: &Config, board: &str) -> String {
    let fixed = cfg.cards.boards.iter().find(|(k, _)| k == board);
    let mut parts = vec![board.to_string()];
    for (k, v) in fixed.into_iter().flat_map(|(_, f)| f) {
        parts.push(format!(
            "{k} {}",
            v.as_str().map_or(v.to_string(), String::from)
        ));
    }
    parts.join(" · ")
}

/// A proposta de um card: o quadro, o texto e o destino que o cartão mostra.
pub fn proposal(cfg: &Config, args: &Value) -> Res<Value> {
    approved(cfg, args)?;
    let board = args["quadro"].as_str().unwrap_or_default();
    Ok(json!({"quadro": board, "texto": args["texto"], "destino": target(cfg, board)}))
}

/// T2, depois do Enter: o escritor cria uma vez, o portão só deixa passar a entrada aprovada, e o
/// leitor relê o card. Devolve o que foi conferido.
pub fn create(cfg: &Config, args: &Value) -> Res<String> {
    let input = approved(cfg, args)?;
    // A pré-condição de novo: o quadro do cards.toml ainda é o destino que o operador aprovou.
    let board = args["quadro"].as_str().unwrap_or_default();
    if args["destino"].as_str() != Some(&target(cfg, board)) {
        return Err(format!(
            "o quadro «{board}» mudou no cards.toml desde a proposta: agora é {}",
            target(cfg, board)
        )
        .into());
    }
    let tool = &cfg.cards.create;
    let prompt = format!(
        "Você é o escritor de cards do leme. Chame {tool} uma única vez, com exatamente estes \
         argumentos e nenhum outro, e responda só com o número e o link do card criado:\n{input}"
    );
    let out = worker::run(
        cfg,
        &KIND,
        &prompt,
        &json!({"ferramentas": [tool], "entrada": input}),
    )?;
    let result = out.results.join("\n");
    if out.allowed == 0 || result.contains(BLOCKED) {
        let why = match (out.error, result.is_empty()) {
            (Some(e), _) => e,
            (None, true) if out.capped => "o escritor passou do teto antes de criar".into(),
            (None, true) if out.stopped => "o operador parou o escritor antes da criação".into(),
            (None, true) => "o escritor não chamou a criação".into(),
            (None, false) => result,
        };
        return Err(why.into());
    }
    if result.to_lowercase().contains("error") {
        return Err(format!("o conector recusou: {result}").into());
    }
    let text = &input[&cfg.cards.text_field];
    let prompt = format!(
        "Você é o leitor de cards do leme: só lê. A criação de um card devolveu o resultado abaixo. \
         Leia esse card com {} e responda SIM se o texto dele é exatamente o texto abaixo, senão \
         NÃO, seguido do número e do link do card.\n\n\
         Resultado da criação:\n{result}\n\nTexto:\n{text}",
        cfg.cards.read
    );
    // O card já existe: a releitura que falha não vira «falhou».
    let check = match worker::run(
        cfg,
        &KIND,
        &prompt,
        &json!({"ferramentas": [cfg.cards.read]}),
    ) {
        Ok(c) => c,
        Err(e) => return Ok(format!("card criado, mas o leitor não o releu: {e}")),
    };
    if let Some(e) = check.error {
        return Ok(format!("card criado, mas o leitor não o releu: {e}"));
    }
    if check.capped {
        return Ok("card criado, mas o leitor passou do teto antes de relê-lo".into());
    }
    let said = check.text.trim();
    let ok = said.starts_with("SIM");
    let card = said
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim())
        .replace('\n', " ");
    Ok(if ok {
        format!("card criado e conferido: {card}")
    } else {
        format!("card criado, mas a releitura não achou o texto aprovado: {card}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::tests::use_fake_claude;
    use crate::fronts::tests::config;
    use crate::slack::tests::rules;

    pub fn with_board(name: &str) -> Config {
        let mut cfg = config(name);
        cfg.cards.create = "mcp__cartoes__criar_card".into();
        cfg.cards.read = "mcp__cartoes__ler_card".into();
        cfg.cards.text_field = "body".into();
        let fixed = json!({"board": "acme-loja", "column": "todo"});
        cfg.cards.boards = vec![("loja".into(), fixed.as_object().unwrap().clone())];
        cfg
    }

    /// O escritor sobe só com a ferramenta de criar e a regra com a entrada aprovada (o quadro e o
    /// texto, nada a mais); o leitor, só com a de ler.
    #[test]
    fn the_writer_gets_only_create_and_the_approved_input() {
        use_fake_claude();
        let cfg = with_board("cards");
        let ask = json!({"quadro": "loja", "texto": "Dedup na importação em lote\n\nA tabela_pedidos duplica."});
        let args = proposal(&cfg, &ask).unwrap();
        assert_eq!(args["destino"], "loja · board acme-loja · column todo");
        assert_eq!(
            create(&cfg, &args).unwrap(),
            "card criado e conferido: https://x/p1"
        );
        let calls = std::fs::read_to_string(cfg.data_dir.join("run/args-worker.txt")).unwrap();
        let calls: Vec<&str> = calls.lines().collect();
        assert!(
            calls[0].contains("--allowedTools mcp__cartoes__criar_card --settings"),
            "{}",
            calls[0]
        );
        assert!(
            calls[1].contains("--allowedTools mcp__cartoes__ler_card --settings"),
            "{}",
            calls[1]
        );
        let rules = rules(&cfg);
        let entrada = rules
            .iter()
            .find_map(|r| r.get("entrada").cloned())
            .unwrap();
        assert_eq!(
            entrada,
            json!({"board": "acme-loja", "column": "todo",
                "body": "Dedup na importação em lote\n\nA tabela_pedidos duplica."})
        );
        // O portão que essa regra monta recusa outro quadro, um campo a mais e a segunda chamada.
        let rule = json!({"ferramentas": ["mcp__cartoes__criar_card"], "entrada": entrada});
        let tool = "mcp__cartoes__criar_card";
        assert!(worker::gate(&rule, 0, tool, &entrada).is_ok());
        let mut other = entrada.clone();
        other["board"] = "outro".into();
        assert!(
            worker::gate(&rule, 0, tool, &other)
                .unwrap_err()
                .contains("«board» não é o aprovado")
        );
        let mut more = entrada.clone();
        more["assignee"] = "alguem@acme.dev".into();
        assert!(
            worker::gate(&rule, 0, tool, &more)
                .unwrap_err()
                .contains("«assignee» não foi aprovado")
        );
        assert!(
            worker::gate(&rule, 1, tool, &entrada)
                .unwrap_err()
                .contains("já rodou")
        );
        assert!(worker::gate(&rule, 0, "mcp__cartoes__ler_card", &entrada).is_err());

        assert_eq!(target(&cfg, "loja"), "loja · board acme-loja · column todo");
        assert!(
            approved(&cfg, &json!({"quadro": "outro", "texto": "x"}))
                .unwrap_err()
                .to_string()
                .contains("os quadros são: loja")
        );
        assert!(approved(&cfg, &json!({"quadro": "loja", "texto": " "})).is_err());
        assert!(
            approved(
                &config("cards-sem"),
                &json!({"quadro": "loja", "texto": "x"})
            )
            .is_err()
        );
        // O cards.toml mudou o quadro depois da proposta: não cria.
        let mut moved = with_board("cards-mudou");
        moved.cards.boards[0]
            .1
            .insert("column".into(), "doing".into());
        let err = create(&moved, &args).unwrap_err().to_string();
        assert!(err.contains("mudou no cards.toml"), "{err}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
        let _ = std::fs::remove_dir_all(&moved.data_dir);
    }

    /// Pelo MCP: sem quadro, o cérebro nem vê a ferramenta; com quadro, o card vira cartão T2 com
    /// o Enter, mesmo pedido pelo operador num turno limpo.
    #[test]
    fn propor_card_is_always_a_card_with_enter() {
        let names = |cfg: &Config| -> Vec<String> {
            let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
            let r = crate::mcp::handle(cfg, &msg).unwrap();
            r["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(!names(&config("cards-mcp-sem")).contains(&"propor_card".to_string()));
        let cfg = with_board("cards-mcp");
        assert!(names(&cfg).contains(&"propor_card".to_string()));
        cfg.ensure_data_dir().unwrap();
        crate::actions::open_turn(
            &cfg,
            "pedidos",
            "abre um card no quadro da loja para a dedup",
        )
        .unwrap();
        let msg = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "propor_card",
            "arguments": {"quadro": "loja", "texto": "Dedup em lote\n\nConferir a chave.", "motivo": "pedido"}}});
        let r = crate::mcp::handle(&cfg, &msg).unwrap();
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Proposta 1 criada"), "{text}");
        let c = crate::db::open(&cfg.db_path()).unwrap();
        let p = crate::actions::get(&c, 1).unwrap();
        assert_eq!(p.status, "pendente");
        assert_eq!(crate::actions::tier(&p.kind), crate::actions::Tier::T2);
        assert_eq!(
            crate::actions::target(&p),
            "loja · board acme-loja · column todo"
        );
        assert_eq!(
            crate::actions::card_lines(&p).last().unwrap(),
            "Enter cria · x recusa · e edita"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
