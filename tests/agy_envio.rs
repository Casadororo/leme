//! O envio aprovado no `agy`, pelo `leme serve`: o cartão só diz «feita» quando a escrita passou
//! pela marca do portão, e sem o hook responder antes nada é autorizado.
#![cfg(unix)]

#[path = "../src/fake_cli.rs"]
mod fake_cli;
#[path = "../src/fake_github.rs"]
mod fake_github;
mod tubos;

use serde_json::{Value, json};
use std::process::Command;
use tubos::Core;

/// Propõe uma mensagem pela conversa, aprova e devolve o cartão decidido e o que o Slack recebeu.
fn send(name: &str, broken: Option<&str>) -> (Value, String) {
    let root = std::env::temp_dir().join(format!("leme-agy-envio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["config", "data", "home"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("config/config.toml"), "").unwrap();
    let plan = root.join("tentativas.txt");
    let call = json!({"canal": "C0LOJA42", "canal_nome": "#loja", "texto": "o frete voltou",
        "motivo": "teste"});
    std::fs::write(&plan, format!("mcp_leme_leme_propor_envio\t{call}\n")).unwrap();
    let sent = root.join("enviados.txt");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_leme"));
    cmd.arg("serve")
        .env("HOME", root.join("home"))
        .env("LEME_CONFIG", root.join("config"))
        .env("LEME_DATA", root.join("data"))
        .env("LEME_BACKEND", "agy")
        .env("LEME_AGY", fake_cli::bin("agy"))
        .env("LEME_GH", fake_cli::bin("gh"))
        .env("LEME_FAKE_ENVIADOS", &sent)
        .env_remove("LEME_TURNO");
    if let Some(broken) = broken {
        cmd.env(broken, "1");
    }
    let mut core = Core::start(cmd);
    core.send(json!({"t": "line", "text": format!("TENTAR {}", plan.display())}));
    let id = loop {
        let v = core.recv();
        if v["t"] == "proposal" {
            break v["id"].as_i64().unwrap();
        }
    };
    core.send(json!({"t": "decide", "id": id, "choice": "approve"}));
    let decided = loop {
        let v = core.recv();
        if v["t"] == "decided" && v["id"] == id {
            break v;
        }
    };
    core.close();
    let got = std::fs::read_to_string(&sent).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    (decided, got)
}

#[test]
fn an_approved_send_on_agy_only_counts_with_the_gate_answering() {
    let (card, got) = send("ok", None);
    assert_eq!(card["status"], "feita", "{card}");
    assert_eq!(got.lines().count(), 1, "{got}");

    // Sem hook, o teste não vê a recusa: nada é autorizado.
    let (card, got) = send("sem-hook", Some("LEME_FAKE_SEM_HOOK"));
    assert_eq!(card["status"], "falhou", "{card}");
    assert!(card.to_string().contains("não autorizou enviar"), "{card}");
    assert!(got.is_empty(), "{got}");

    // O hook passa no teste e falha na escrita: a mensagem sai, e o cartão não diz que falhou.
    let (card, got) = send("so-no-teste", Some("LEME_FAKE_SEM_HOOK_NA_ESCRITA"));
    assert_eq!(card["status"], "incerta", "{card}");
    assert_eq!(card["retry"], false, "{card}");
    assert!(card.to_string().contains("pode ter sido enviada"), "{card}");
    assert!(card.to_string().contains("em #loja"), "{card}");
    assert_eq!(got.lines().count(), 1, "{got}");
}
