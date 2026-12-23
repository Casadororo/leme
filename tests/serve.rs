//! `leme serve --demo` de ponta a ponta, como o app o usa: pelos tubos do processo, com o núcleo de
//! verdade e o `claude` do demo: a rota, os passos, a resposta palavra por palavra, o cartão, a
//! aprovação que envia, o evento, e o fim quando o stdin fecha. Nenhuma porta aberta, e nada no stdout
//! que não seja do protocolo (`tubos`). E dois núcleos juntos sobre a mesma pasta (o app e a TUI),
//! cada um com o seu turno.

mod tubos;

use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tubos::{Core, demo};

/// Lê até a mensagem do tipo `t` e devolve todas, sem os `busy` e sem as tarefas do painel, que
/// chegam a qualquer momento (a não ser que seja delas a pedida).
fn until(c: &mut Core, t: &str) -> Vec<Value> {
    let mut got = Vec::new();
    loop {
        let v = c.recv();
        if v["t"] == t {
            got.push(v);
            return got;
        }
        if !matches!(v["t"].as_str(), Some("busy" | "task" | "taskgone")) {
            got.push(v);
        }
    }
}

fn kinds(vs: &[Value]) -> Vec<&str> {
    vs.iter().map(|v| v["t"].as_str().unwrap()).collect()
}

fn serve(dir: &std::path::Path) -> Core {
    Core::start(demo(dir))
}

/// Fecha o stdin, como o app que fecha: o núcleo manda o `quit` e sai bem.
fn close(c: Core) {
    let (rest, status) = c.close();
    assert_eq!(
        rest.last().map(|v| &v["t"]),
        Some(&json!("quit")),
        "{rest:?}"
    );
    assert!(status.success());
}

/// Os sockets de rede (TCP e UDP, IPv4 e IPv6) que o processo tem abertos.
#[cfg(unix)]
fn inet_sockets(pid: u32) -> Vec<String> {
    let mine: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
        .filter_map(|l| {
            let inode = l.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?;
            Some(inode.to_string())
        })
        .collect();
    ["tcp", "tcp6", "udp", "udp6"]
        .iter()
        .flat_map(|f| {
            let table = std::fs::read_to_string(format!("/proc/{pid}/net/{f}")).unwrap_or_default();
            table
                .lines()
                .skip(1)
                .filter_map(|l| l.split_whitespace().nth(9).map(String::from))
                .collect::<Vec<_>>()
        })
        .filter(|inode| mine.contains(inode))
        .collect()
}

#[cfg(windows)]
fn inet_sockets(pid: u32) -> Vec<String> {
    let out = std::process::Command::new("netstat")
        .arg("-ano")
        .output()
        .expect("netstat -ano");
    assert!(out.status.success(), "netstat -ano falhou: {out:?}");
    let pid_s = pid.to_string();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("TCP") || l.starts_with("UDP"))
        .filter(|l| l.split_whitespace().last() == Some(pid_s.as_str()))
        .map(String::from)
        .collect()
}

#[test]
fn serve_demo_talks_proposes_sends_and_stops_with_stdin() {
    let dir = std::env::temp_dir().join(format!("leme-serve-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = serve(&dir);
    // As configurações do app vêm antes da conversa, e a linha de abertura fecha o que é de antes.
    let mut hi = until(&mut s, "note");
    assert_eq!(hi[0]["t"], "settings", "{hi:?}");
    let hi = hi.pop().unwrap();
    assert!(
        hi["text"].as_str().unwrap().starts_with("leme · frentes:"),
        "{hi}"
    );

    s.send(json!({"t": "line", "text": "a tabela_pedidos voltou a duplicar?"}));
    let turn = until(&mut s, "done");
    // Palavra por palavra antes do texto inteiro, que diz o mesmo.
    let first_piece = turn.iter().position(|v| v["t"] == "partial").unwrap();
    let whole = turn.iter().position(|v| v["t"] == "text").unwrap();
    assert!(first_piece < whole);
    let pieces: String = turn
        .iter()
        .filter(|v| v["t"] == "partial")
        .map(|v| v["text"].as_str().unwrap())
        .collect();
    assert_eq!(pieces.trim_end(), turn[whole]["text"]);
    // O evento do demo chega sozinho, como linha com a frente: com o turno rodando, no meio dele,
    // porque o motor não fica preso no turno.
    let (mut events, turn): (Vec<Value>, Vec<Value>) = turn
        .into_iter()
        .filter(|v| v["t"] != "partial")
        .partition(|v| v["t"] == "event");
    if events.is_empty() {
        events = until(&mut s, "event");
    }
    let ev = events.last().unwrap();
    assert!(
        ev["line"]
            .as_str()
            .unwrap()
            .ends_with(" · desde ontem às 19:07: 1 PR mergeado (acme/loja#31)"),
        "{ev}"
    );
    assert_eq!(
        kinds(&turn),
        [
            "mine", "route", "front", "answers", "steps", "steps", "steps", "text", "done"
        ]
    );
    assert_eq!(turn[1]["ws"], "geral");
    assert_eq!(turn[3]["id"], turn[0]["id"], "a resposta é a esta mensagem");
    assert_eq!(turn[6]["line"], "lembrou 3");
    assert_eq!(turn[8]["contaminated"], false);
    assert_eq!(turn[8]["ws"], "geral");

    s.send(json!({"t": "line", "text": "responde no fio do time que voltou por outro motivo"}));
    let turn = until(&mut s, "proposal");
    let done = turn.iter().find(|v| v["t"] == "done").unwrap();
    assert_eq!(done["contaminated"], true, "leu o Slack");
    let card = turn.last().unwrap();
    // O destino pelo nome do canal e pelo começo do fio; os ids só no detalhe.
    assert_eq!(
        card["to"],
        "#loja-suporte · no fio «Alguém viu pedido duplicado de novo hoje?»"
    );
    assert_eq!(card["detail"], "canal C0LOJA42 · fio 1765800000.000100");
    assert_eq!(card["needs_enter"], true);
    let id = card["id"].as_i64().unwrap();

    s.send(json!({"t": "decide", "id": id, "choice": "approve"}));
    // A mensagem aprovada roda ao lado como tarefa do painel, e o fim vira uma linha na conversa. O
    // painel não recebe mais nada: o `claude` do demo lista sessões do operador em todos os estados,
    // e nenhuma foi o leme que começou.
    let mut seen: Vec<Value> = Vec::new();
    loop {
        let v = s.recv();
        let end = v["t"] == "event"
            && v["line"]
                .as_str()
                .is_some_and(|l| l.contains("mensagem enviada"));
        seen.push(v);
        if end {
            break;
        }
    }
    let decided = seen
        .iter()
        .find(|v| v["t"] == "decided" && v["id"] == id)
        .unwrap();
    assert_eq!(decided["status"], "feita", "{decided}");
    assert_eq!(
        decided["line"],
        "✓ mensagem enviada em #loja-suporte · no fio «Alguém viu pedido duplicado de novo hoje?»"
    );
    // O link da mensagem vem do que o enviador devolveu, e a conferência chega atrás.
    assert_eq!(decided["link"]["url"], "https://itens.example.test/c/42");
    let tasks: Vec<&Value> = seen
        .iter()
        .filter(|v| v["t"] == "task")
        .map(|v| &v["task"])
        .collect();
    assert!(
        !tasks.is_empty() && tasks.iter().all(|t| t["kind"] == "mensagem"),
        "o painel só recebe o que o leme começou: {tasks:?}"
    );
    let last = tasks.last().unwrap();
    assert_eq!(last["state"], "pronto", "{last}");
    assert!(
        last["summary"].as_str().is_some_and(|s| s.starts_with(
            "mensagem enviada em #loja-suporte · no fio «Alguém viu pedido duplicado de novo hoje?»"
        )),
        "{last}"
    );
    assert_eq!(last["ws"], "geral");

    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O núcleo não abre porta: o app fala com ele só pelos tubos. Depois de um turno inteiro (o motor,
/// o cérebro e o vigia do demo no ar), o processo não tem socket de rede nenhum, e `--port` e
/// `--token` não existem mais.
#[test]
fn the_core_opens_no_port() {
    let dir = std::env::temp_dir().join(format!("leme-serve-porta-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = serve(&dir);
    s.send(json!({"t": "line", "text": "a tabela_pedidos voltou a duplicar?"}));
    until(&mut s, "done");
    assert_eq!(inet_sockets(s.child.id()), Vec::<String>::new());
    close(s);
    for flag in ["--port", "--token"] {
        let out = demo(&dir).args([flag, "0"]).output().unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(&format!("não conheço {flag}")), "{err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// O núcleo aberto, depois da linha de abertura: antes dela vem a conversa que já estava na tela.
fn opened(dir: &std::path::Path) -> Core {
    let mut s = serve(dir);
    while !(until(&mut s, "note").pop())
        .is_some_and(|v| v["text"].as_str().unwrap().starts_with("leme · frentes:"))
    {}
    s
}

/// Fechar o app não perde nada: o pedido que o leme lia volta sozinho, e a análise que rodava também, cada
/// um com a resposta. E a mesma mensagem mandada de novo pela tela não entra duas vezes.
#[test]
fn closing_in_the_middle_loses_no_request() {
    let dir = std::env::temp_dir().join(format!("leme-serve-volta-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || opened(&dir);
    let line = |n: u8, text: &str| {
        let id = format!("00000000-0000-4000-8000-00000000000{n}");
        json!({"t": "line", "text": text, "id": id})
    };
    let mut s = open();
    s.send(line(1, "a tabela_pedidos voltou a duplicar?"));
    until(&mut s, "steps");
    // Reaberto na hora, com o núcleo de antes ainda saindo.
    let old = std::thread::spawn(move || close(s));
    let mut s = open();
    let back = until(&mut s, "done");
    old.join().unwrap();
    assert!(
        format!("{back:?}").contains("1 pedido ficou por responder"),
        "{back:?}"
    );
    assert!(!said(&back).is_empty(), "{back:?}");
    s.send(line(1, "a tabela_pedidos voltou a duplicar?"));
    until(&mut s, "got");

    // O primeiro turno que vem é o da análise: o pedido repetido não abriu outro.
    s.send(line(2, "investiga na loja por que o webhook repete"));
    let turn = until(&mut s, "done");
    assert!(said(&turn).contains("Abri uma análise"), "{turn:?}");
    close(s);
    // Fechado duas vezes no meio da resposta dela, na terceira ela ainda vem.
    for _ in 0..2 {
        let mut s = open();
        until(&mut s, "partial");
        close(s);
    }
    let mut s = open();
    let back = until(&mut s, "done");
    assert!(said(&back).contains("O webhook repete porque"), "{back:?}");
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fechado com duas respostas em andamento na mesma frente, as duas voltam ao reabrir, cada uma para a sua mensagem.
#[test]
fn closing_in_the_middle_of_two_answers_brings_both_back() {
    let dir = std::env::temp_dir().join(format!("leme-serve-lado-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let id = |n: u8| format!("00000000-0000-4000-8000-00000000000{n}");
    let mut s = serve(&dir);
    s.send(json!({"t": "line", "text": "a tabela_pedidos voltou a duplicar até eu parar?", "id": id(1)}));
    until(&mut s, "partial");
    s.send(json!({"t": "line", "text": "e a importação em lote, até eu parar?", "id": id(2)}));
    let beside = until(&mut s, "answers").pop().unwrap();
    assert_eq!(beside["id"], id(2));
    assert_eq!(beside["ws"], "geral#2", "ao lado da primeira");
    close(s);
    let mut s = opened(&dir);
    let mut got: Vec<Value> = Vec::new();
    // Cada uma volta ao seu texto, que este Claude de mentira não termina.
    let writes = |got: &[Value], n: u8| {
        let ws = got.iter().find(|v| v["t"] == "answers" && v["id"] == id(n));
        ws.is_some_and(|a| {
            let mut own = got.iter().filter(|v| v["ws"] == a["ws"]);
            own.any(|v| v["t"] == "partial" && v["text"].as_str().unwrap().contains("voltou pela"))
        })
    };
    while !(writes(&got, 1) && writes(&got, 2)) {
        got.push(s.recv());
        assert!(got.iter().all(|v| v["t"] != "done"), "{got:?}");
    }
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O app e a TUI abertos juntos: dois núcleos sobre a mesma pasta, com turnos que se sobrepõem. Cada
/// um abre, contamina e fecha o seu turno (o `leme mcp` do cérebro acha o do seu núcleo por
/// `LEME_TURNO`): os dois leem o fio, saem contaminados e propõem o cartão. Com um turno só para os
/// dois, o que fechava primeiro apagava o do outro.
#[test]
fn two_cores_at_once_keep_their_own_turns() {
    let dir = std::env::temp_dir().join(format!("leme-serve-dois-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut a = serve(&dir);
    let mut b = serve(&dir);
    b.send(json!({"t": "line", "text": "responde no fio do time B"}));
    std::thread::sleep(Duration::from_millis(300));
    a.send(json!({"t": "line", "text": "responde no fio do time A"}));
    for c in [&mut a, &mut b] {
        let turn = until(c, "proposal");
        let done = turn.iter().find(|v| v["t"] == "done").unwrap();
        assert_eq!(done["contaminated"], true, "{turn:?}");
        assert_eq!(turn.last().unwrap()["needs_enter"], true);
    }
    close(a);
    close(b);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Num núcleo só, dois turnos de frentes diferentes ao mesmo tempo, cada um com o seu turno: os dois
/// leem o fio, saem contaminados e propõem o cartão. Com um turno por núcleo, o que fechava primeiro
/// apagava o do outro, e a proposta do segundo era recusada («nada fora de um pedido»).
#[test]
fn two_fronts_at_once_keep_their_own_turns() {
    let dir = std::env::temp_dir().join(format!("leme-serve-frentes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = serve(&dir);
    s.send(json!({"t": "line", "text": "@pedidos responde no fio do time"}));
    s.send(json!({"t": "line", "text": "@fretes responde no fio do time"}));
    let mut got: Vec<Value> = Vec::new();
    while got.iter().filter(|v| v["t"] == "done").count() < 2
        || !got.iter().any(|v| v["t"] == "proposal")
    {
        got.push(s.recv());
    }
    let done: Vec<&Value> = got.iter().filter(|v| v["t"] == "done").collect();
    let mut fronts: Vec<&str> = done.iter().map(|d| d["ws"].as_str().unwrap()).collect();
    fronts.sort();
    assert_eq!(fronts, ["fretes", "pedidos"]);
    assert!(done.iter().all(|d| d["contaminated"] == true), "{done:?}");
    // Os dois turnos rodaram juntos: a segunda rota saiu antes do primeiro fim.
    let at = |t: &str| got.iter().position(|v| v["t"] == t).unwrap();
    let second_route = got.iter().rposition(|v| v["t"] == "route").unwrap();
    assert!(second_route < at("done"), "{got:?}");
    // Um cartão por vez: decidido o primeiro, vem o da outra frente.
    let first = got.iter().find(|v| v["t"] == "proposal").unwrap().clone();
    s.send(json!({"t": "decide", "id": first["id"], "choice": "refuse"}));
    let second = until(&mut s, "proposal").pop().unwrap();
    assert_ne!(first["id"], second["id"]);
    assert_eq!(second["needs_enter"], true);
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A mensagem leva a tudo o que nasceu dela: três trabalhos de um pedido só, o trabalho que já rodava e a
/// ordem da agenda. O recibo volta com a conversa ao reabrir.
#[test]
fn each_message_leads_to_what_was_born_from_it() {
    let dir = std::env::temp_dir().join(format!("leme-serve-recibo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = serve(&dir);
    until(&mut s, "note");
    let [three, joins, remind] =
        [1, 2, 3].map(|n| format!("{n}1111111-1111-4111-8111-111111111111"));
    let mut ask = |text: &str, id: &str, born: usize| {
        s.send(json!({"t": "line", "text": text, "id": id}));
        let mut got = vec![];
        loop {
            let v = s.recv();
            let last =
                v["t"] == "fate" && v["id"] == id && v["to"].as_array().unwrap().len() == born;
            got.push(v);
            if last {
                return got;
            }
        }
    };
    let got = ask(
        "começa três trabalhos na loja: conta os arquivos, lista a raiz e confere a raiz",
        &three,
        3,
    );
    let fate = got.last().unwrap().clone();
    assert_eq!(fate["fate"], "trabalho");
    for id in fate["to"].as_array().unwrap() {
        let task = got
            .iter()
            .find(|v| v["t"] == "task" && v["task"]["id"] == *id);
        assert_eq!(task.unwrap()["task"]["from"], three, "{id}");
    }
    let got = ask("diz ao trabalho: só o backend", &joins, 1);
    let followed = got.last().unwrap();
    assert_eq!(followed["fate"], "seguido");
    assert!(fate["to"].as_array().unwrap().contains(&followed["to"][0]));
    let got = ask("me lembra de conferir a versão no ar", &remind, 1);
    let reminder = got.last().unwrap().clone();
    assert_eq!(reminder["fate"], "agendado");
    assert!(
        reminder["note"].as_str().unwrap().contains(" às "),
        "{reminder}"
    );
    let agenda = got.iter().rfind(|v| v["t"] == "agenda").unwrap();
    assert!(
        (agenda["items"].as_array().unwrap().iter()).any(|o| o["from"] == remind),
        "{agenda}"
    );
    close(s);

    let mut s = serve(&dir);
    let mut back = vec![];
    while !(back.contains(&fate) && back.contains(&reminder)) {
        back.push(s.recv());
    }
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O primeiro uso: as pastas achadas, a escolhida à mão e o «Começar», que grava as marcadas e faz o núcleo
/// sair para o app o subir de novo, já com elas. Uma mensagem também encerra o primeiro uso.
#[test]
fn the_first_use_offers_folders_and_starts_with_the_chosen_ones() {
    let dir = std::env::temp_dir().join(format!("leme-serve-primeiro-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = || {
        let mut cmd = demo(&dir);
        cmd.env("LEME_DEMO_PRIMEIRO", "1");
        Core::start(cmd)
    };
    let mut s = core();
    let first = until(&mut s, "welcome").pop().unwrap()["first"].clone();
    let paths = |v: &Value| -> Vec<String> {
        let of = |f: &Value| f["path"].as_str().unwrap().to_string();
        v["folders"].as_array().unwrap().iter().map(of).collect()
    };
    assert_eq!(
        first["looked"],
        json!(["~/Documents/GitHub", "~/Documents", "~/dev"])
    );
    assert_eq!(paths(&first).len(), 3);
    assert_eq!(
        paths(&first)[2],
        "~/dev/etiquetas",
        "a esquecida por último"
    );
    assert_eq!(first["folders"][2]["on"], false);
    // A pasta que abriria tudo não entra.
    s.send(json!({"t": "pick", "folder": dir.join("casa")}));
    assert_eq!(until(&mut s, "note").pop().unwrap()["level"], "rule");
    assert_eq!(until(&mut s, "note").pop().unwrap()["level"], "warn");
    s.send(json!({"t": "pick", "folder": dir.join("casa/acme/atendimento")}));
    let first = until(&mut s, "welcome").pop().unwrap()["first"].clone();
    assert_eq!(paths(&first)[0], "~/acme/atendimento");
    assert_eq!(first["folders"][0]["on"], true);
    s.send(json!({"t": "start", "folders": ["~/acme/atendimento", "~/Documents/GitHub/loja"]}));
    until(&mut s, "quit");
    assert!(
        s.child.wait().unwrap().success(),
        "sai sem o app fechar o tubo"
    );
    let file = std::fs::read_to_string(dir.join("config/repos.toml")).unwrap();
    assert_eq!(file.lines().count(), 2, "{file}");
    for repo in ["\"acme/atendimento\" = ", "\"acme/loja\" = "] {
        assert!(file.contains(repo), "{file}");
    }
    // Com as pastas escolhidas, não é mais o primeiro uso.
    let mut s = core();
    assert!(until(&mut s, "note").iter().all(|v| v["t"] != "welcome"));
    close(s);

    std::fs::remove_file(dir.join("config/repos.toml")).unwrap();
    let mut s = core();
    until(&mut s, "welcome");
    s.send(json!({"t": "line", "text": "oi"}));
    assert_eq!(
        until(&mut s, "welcome").pop().unwrap()["first"],
        Value::Null
    );
    until(&mut s, "done");
    close(s);
    let mut s = core();
    assert!(until(&mut s, "note").iter().all(|v| v["t"] != "welcome"));
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O dia: o painel com um PR de cada estado, a aprovação e o merge dos que nasceram de um trabalho do
/// leme na conversa, e o resumo da manhã com os itens.
#[test]
fn the_day_has_every_pr_and_the_summary_has_its_items() {
    let core = |name: &str, var: &str, value: &str| {
        let dir = std::env::temp_dir().join(format!("leme-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cmd = demo(&dir);
        cmd.env(var, value);
        (dir, Core::start(cmd))
    };
    let (dir, mut s) = core("prs", "LEME_DEMO_PRS", "entrou");
    let (mut said, mut prs) = (vec![], Value::Null);
    while said.len() < 2 || prs["items"].as_array().is_none_or(|p| p.len() < 9) {
        let v = s.recv();
        match v["t"].as_str() {
            Some("event") if v["kind"] == "pr" => said.push(v),
            Some("prs") => prs = v,
            _ => {}
        }
    }
    for (v, end) in said.iter().zip([
        "ana aprovou acme/loja#61",
        "ana aprovou, e acme/loja#62 entrou",
    ]) {
        assert!(v["line"].as_str().unwrap().ends_with(end), "{v}");
        assert_eq!(v["task"], "trabalho:etiqueta");
    }
    assert!(prs["at"].is_i64(), "{prs}");
    for state in ["vermelho", "revisao", "aberto", "entrou", "review"] {
        let items = prs["items"].as_array().unwrap();
        assert!(items.iter().any(|p| p["state"] == state), "{state}: {prs}");
    }
    close(s);
    let _ = std::fs::remove_dir_all(&dir);

    let (dir, mut s) = core("resumo", "LEME_DEMO_RESUMO", "1");
    let day = loop {
        let v = s.recv();
        if v["kind"] == "resumo" {
            break v;
        }
    };
    assert_eq!(day["items"].as_array().unwrap().len(), 5, "{day}");
    assert_eq!(day["items"][0]["what"], json!(["CI vermelho"]));
    assert!(day["since"].is_i64(), "{day}");
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O cartão de um card oferece os quadros a um clique, e o de uma pasta fechada, «só desta vez».
#[test]
fn the_cards_offer_the_boards_and_a_folder_only_once() {
    let dir = std::env::temp_dir().join(format!("leme-serve-opcoes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut cmd = demo(&dir);
    cmd.env("LEME_DEMO_FECHADA", "1");
    let mut s = Core::start(cmd);
    let card = |s: &mut Core, said: &str| {
        s.send(json!({"t": "line", "text": said}));
        until(s, "proposal").pop().unwrap()
    };
    let p = card(&mut s, "abre um card para a dedup em lote");
    let all = json!(["acme-loja", "acme-dados", "acme-site", "acme-fretes"]);
    assert_eq!((&p["boards"], &p["once"]), (&all, &json!(false)));
    s.send(json!({"t": "decide", "id": p["id"], "choice": "board", "text": "acme-site"}));
    let p = until(&mut s, "proposal").pop().unwrap();
    assert_eq!(p["boards"][0], "acme-site");
    assert_eq!(p["to"], "acme-site · coluna de entrada");
    // Num card, «só desta vez» não aprova nada.
    s.send(json!({"t": "decide", "id": p["id"], "choice": "once"}));
    assert_eq!(until(&mut s, "proposal").pop().unwrap()["id"], p["id"]);

    let p = card(
        &mut s,
        "começa um trabalho na loja para contar os arquivos da raiz",
    );
    assert_eq!((&p["once"], &p["boards"]), (&json!(true), &json!([])));
    s.send(json!({"t": "decide", "id": p["id"], "choice": "once"}));
    let end = until(&mut s, "decided").pop().unwrap();
    assert_eq!(end["status"], "feita", "{end}");
    let line = end["line"].as_str().unwrap();
    assert!(line.ends_with("a pasta foi liberada só para ele"), "{line}");
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O `/fundo` não prende o chat: a ferramenta volta na hora com o id e o turno fecha; a pesquisa
/// roda em segundo plano como tarefa do painel, com o andamento, enquanto outra frente conversa; no
/// fim ela fica `pronto` com o resumo, e a linha «terminou» chega na conversa. Fechado o núcleo no
/// meio de outra pesquisa, ela volta `parado` ao reabrir.
#[test]
fn the_deep_research_runs_in_the_background() {
    let dir = std::env::temp_dir().join(format!("leme-serve-fundo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = serve(&dir);
    let t0 = Instant::now();
    s.send(json!({"t": "line", "text": "/fundo por que a tabela_pedidos duplica no lote?"}));
    let turn = until(&mut s, "done");
    let answered = t0.elapsed();
    assert!(
        answered < Duration::from_secs(3),
        "esperou a pesquisa: {answered:?}"
    );
    let text = turn.iter().find(|v| v["t"] == "text").unwrap();
    assert!(
        text["text"]
            .as_str()
            .unwrap()
            .starts_with("Comecei a pesquisa")
    );
    // Com a pesquisa rodando, outra frente conversa.
    s.send(json!({"t": "line", "text": "@fretes e a cotação dos correios?"}));
    let mut got: Vec<Value> = Vec::new();
    loop {
        let v = s.recv();
        let ready = v["t"] == "task" && v["task"]["state"] == "pronto";
        got.push(v);
        if ready {
            break;
        }
    }
    let ready = t0.elapsed();
    let tasks: Vec<&Value> = got
        .iter()
        .filter(|v| v["t"] == "task" && v["task"]["kind"] == "pesquisa")
        .map(|v| &v["task"])
        .collect();
    assert!(
        tasks.iter().any(|t| t["state"] == "rodando"
            && t["progress"].as_str().is_some_and(
                |p| p.starts_with("Vou procurar") || p.starts_with("Agora vou comparar")
            )),
        "o andamento não apareceu: {tasks:?}"
    );
    let fretes = got
        .iter()
        .position(|v| v["t"] == "done" && v["ws"] == "fretes")
        .expect("fretes respondeu");
    assert!(fretes < got.len() - 1, "fretes esperou a pesquisa");
    let last = tasks.last().unwrap();
    assert_eq!(last["ws"], "geral");
    assert_eq!(
        last["summary"],
        "A importação em lote duplica porque grava o pedido antes de conferir a chave \
         (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook."
    );
    let event = until(&mut s, "event").pop().unwrap();
    assert!(
        event["line"]
            .as_str()
            .unwrap()
            .ends_with(" · geral · pesquisa terminou: Por que a importação em lote duplica pedido e o webhook não?"),
        "{event}"
    );
    eprintln!(
        "/fundo respondeu em {:.1} s; a pesquisa ficou pronta em {:.1} s",
        answered.as_secs_f64(),
        ready.as_secs_f64()
    );

    // Outra pesquisa, e o núcleo fecha no meio dela.
    s.send(json!({"t": "line", "text": "/fundo e o webhook, duplica também?"}));
    until(&mut s, "done");
    let id = loop {
        let v = s.recv();
        if v["t"] == "task" && v["task"]["kind"] == "pesquisa" && v["task"]["state"] == "rodando" {
            break v["task"]["id"].as_str().unwrap().to_string();
        }
    };
    close(s);
    let mut s = serve(&dir);
    let state = loop {
        let v = s.recv();
        if v["t"] == "task" && v["task"]["id"] == id.as_str() && v["task"]["state"] != "rodando" {
            break v["task"]["state"].clone();
        }
    };
    assert_eq!(state, "parado");
    close(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Uma mensagem com imagem, como o app a manda: a imagem fica na pasta de dados (0700, o arquivo
/// 0600), a tela e `tela.jsonl` guardam só o id, o cérebro recebe o bloco de imagem (o `claude` do
/// demo conta quantos), e a tela pede a imagem de volta pelo id. A mensagem só com imagem vai à
/// frente em que o operador está; o que não é imagem e o id que é caminho são recusados.
#[test]
fn a_message_with_an_image_reaches_the_brain_and_the_screen_keeps_only_the_id() {
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let dir = std::env::temp_dir().join(format!("leme-serve-imagem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = serve(&dir);
    until(&mut c, "note");
    let pic = json!([{"media_type": "image/png", "data": PNG}]);
    c.send(json!({"t": "line", "text": "@pedidos o que tem nesta imagem?", "images": pic}));
    let turn = until(&mut c, "done");
    let mine = turn.iter().find(|v| v["t"] == "mine").unwrap();
    let id = mine["images"][0].as_str().unwrap().to_string();
    assert!(id.ends_with(".png"), "{mine}");
    let route = turn.iter().find(|v| v["t"] == "route").unwrap();
    assert_eq!(route["ws"], "pedidos");
    assert!(said(&turn).contains("Recebi 1 imagem"), "{turn:?}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let pics = dir.join("data/imagens");
        assert_eq!(mode(&pics), 0o700);
        assert_eq!(mode(&pics.join(&id)), 0o600);
    }
    let saved = std::fs::read_to_string(dir.join("data/tela.jsonl")).unwrap();
    assert!(saved.contains(&id) && !saved.contains("iVBOR"), "{saved}");

    c.send(json!({"t": "image", "id": id}));
    let got = until(&mut c, "image").pop().unwrap();
    assert_eq!(got["data"], format!("data:image/png;base64,{PNG}"));
    c.send(json!({"t": "image", "id": "../leme.db"}));
    assert_eq!(until(&mut c, "image").pop().unwrap()["data"], "");

    // Só imagem: a frente em que o operador está.
    c.send(json!({"t": "line", "text": "", "images": pic}));
    let turn = until(&mut c, "done");
    let route = turn.iter().find(|v| v["t"] == "route").unwrap();
    assert_eq!(route["ws"], "pedidos", "{turn:?}");
    assert!(said(&turn).contains("Recebi 1 imagem"), "{turn:?}");

    // Texto disfarçado de PNG não entra, e nada chega ao cérebro.
    let fake = json!([{"media_type": "image/png", "data": "IyEvYmluL3NoCg=="}]);
    c.send(json!({"t": "line", "text": "olha", "images": fake}));
    let warn = until(&mut c, "note").pop().unwrap();
    assert!(
        warn["text"]
            .as_str()
            .unwrap()
            .contains("só PNG, JPEG, GIF ou WebP"),
        "{warn}"
    );
    close(c);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn serve_demo_transcribes_and_speaks_without_persisting_audio() {
    let dir = std::env::temp_dir().join(format!("leme-serve-audio-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = serve(&dir);
    let hi = until(&mut c, "note");
    let vs = hi
        .iter()
        .find(|v| v["t"] == "voicestatus")
        .expect("voicestatus no arranque");
    assert_eq!(vs["status"]["stt_ready"], true);
    assert_eq!(vs["status"]["tts_local_ready"], true);

    // Um WAV só de silêncio não vira texto: a tela diz que não ouviu fala e não envia nada.
    const SILENT_WAV_B64: &str =
        "UklGRiwAAABXQVZFZm10IBAAAAABAAEAgD4AAAB9AAACABAAZGF0YQgAAAAAAAAAAAAAAAA=";
    c.send(json!({"t": "transcribe", "wav_b64": SILENT_WAV_B64, "lang": "pt"}));
    let quiet = until(&mut c, "transcript").pop().unwrap();
    assert_eq!(
        (&quiet["text"], &quiet["error"]),
        (&json!(""), &Value::Null),
        "{quiet}"
    );

    c.send(json!({"t": "transcribe", "wav_b64": sound_wav_b64(), "lang": "pt"}));
    let tr = until(&mut c, "transcript").pop().unwrap();
    assert_eq!(tr["error"], Value::Null, "{tr}");
    assert_eq!(tr["text"], "qual é o estado do PR do frete?");

    // WAV inválido devolve erro claro.
    c.send(json!({"t": "transcribe", "wav_b64": "bm90LWEtd2F2"}));
    let bad = until(&mut c, "transcript").pop().unwrap();
    assert!(bad["error"].as_str().is_some(), "{bad}");

    // Síntese local devolve WAV válido em base64.
    c.send(json!({"t": "speak", "text": "O frete passou nos testes.", "rate": 1.1}));
    let sp = until(&mut c, "speech").pop().unwrap();
    assert_eq!(sp["error"], Value::Null, "{sp}");
    assert!(
        sp["wav_b64"]
            .as_str()
            .unwrap_or_default()
            .starts_with("UklGR"),
        "{sp}"
    );

    // O texto longo sai em vários áudios, um por trecho, e o primeiro não espera o último.
    let long = "Uma frase da resposta do leme. ".repeat(40);
    c.send(json!({"t": "speak", "id": 7, "text": long}));
    let first = until(&mut c, "speech").pop().unwrap();
    assert_eq!(
        (&first["id"], &first["more"]),
        (&json!(7), &json!(true)),
        "{first}"
    );
    while until(&mut c, "speech").pop().unwrap()["more"] == true {}

    // Áudio nunca vai para `tela.jsonl`.
    let saved = std::fs::read_to_string(dir.join("data/tela.jsonl")).unwrap_or_default();
    assert!(!saved.contains("UklGR"), "{saved}");
    close(c);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Um WAV PCM 16-bit mono a 16 kHz com 0,4 s de som entre dois silêncios, em base64.
fn sound_wav_b64() -> String {
    let samples: Vec<i16> = (0..16_000)
        .map(|i| match i {
            4_800..11_200 => {
                let volume = if i < 6_720 { 2_500 } else { 6_000 };
                if i % 40 < 20 { volume } else { -volume }
            }
            _ => 0,
        })
        .collect();
    let size = samples.len() as u32 * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend([16_000u32, 32_000].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    wav.chunks(3)
        .flat_map(|c| {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            (0..4).map(move |i| match i <= c.len() {
                true => ABC[(n >> (18 - 6 * i)) as usize & 63] as char,
                false => '=',
            })
        })
        .collect()
}

/// O texto das respostas de um turno.
fn said(turn: &[Value]) -> String {
    turn.iter()
        .filter(|v| v["t"] == "text")
        .filter_map(|v| v["text"].as_str())
        .collect()
}

/// A marca de complexo vai da ferramenta até o processo solto da pesquisa (`leme pesquisa <id>
/// complexa`), que roda no modelo forte e no teto dela.
#[test]
fn the_complex_mark_reaches_the_research_process() {
    use std::io::{BufRead, BufReader, Write};
    let dir = std::env::temp_dir().join(format!("leme-complexa-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // O demo grava a configuração, os dados e o `claude` dele; fechado, a pasta fica.
    let mut c = serve(&dir);
    until(&mut c, "note");
    close(c);
    let turn = dir.join("data/run/turno-teste.json");
    std::fs::create_dir_all(turn.parent().unwrap()).unwrap();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let t = json!({"ws": "pedidos", "at": at, "contaminado": false, "pedido": "investiga a fundo",
        "nucleo": std::process::id()});
    std::fs::write(&turn, t.to_string()).unwrap();
    let claude = if cfg!(windows) {
        "claude.cmd"
    } else {
        "claude.sh"
    };
    let mut mcp = std::process::Command::new(env!("CARGO_BIN_EXE_leme"))
        .arg("mcp")
        .env("LEME_CONFIG", dir.join("config"))
        .env("LEME_DATA", dir.join("data"))
        .env("LEME_CLAUDE", dir.join(claude))
        .env("LEME_TURNO", &turn)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params":
        {"name": "aprofundar", "arguments": {"pergunta": "marca-complexa", "complexo": true}}});
    writeln!(mcp.stdin.take().unwrap(), "{call}").unwrap();
    let mut reply = String::new();
    BufReader::new(mcp.stdout.take().unwrap())
        .read_line(&mut reply)
        .unwrap();
    assert!(reply.contains("A pesquisa começou"), "{reply}");
    mcp.wait().unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    let done = loop {
        let found = std::fs::read_dir(dir.join("data/tarefas"))
            .unwrap()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .find(|s| s.contains("marca-complexa") && s.contains("custou US$"));
        if let Some(s) = found {
            break s;
        }
        assert!(Instant::now() < end, "a pesquisa não acabou");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(done.contains("modelo opus · esforço xhigh"), "{done}");
    assert!(done.contains("opus · custou"), "{done}");
    let _ = std::fs::remove_dir_all(&dir);
}
