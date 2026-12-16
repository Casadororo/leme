//! `leme serve --demo <pasta>`: o núcleo de verdade com dados sintéticos e um `claude` de mentira
//! que responde sempre o mesmo, para os testes e os prints do app (`.claude/rules/app.md`). Nada sai
//! da pasta: a configuração, o banco e o `claude` ficam nela, e o vigia do gh não roda.
//!
//! O `claude` do demo fala o stream-json do real, com a resposta palavra por palavra como o cérebro a
//! recebe (`--include-partial-messages`). Uma mensagem que fala de fio ou de Slack lê o fio e
//! propõe uma resposta pelo `leme mcp` de verdade (o turno fica contaminado e o cartão aparece); as
//! outras respondem sobre a tabela_pedidos, em markdown (título, tabela, lista de tarefas, código e
//! link). Aprovar o cartão envia pelo enviador de verdade, que
//! sobe este mesmo `claude` e é liberado pelo portão.

use crate::Res;
use crate::config::Config;
use crate::{db, time};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

const CARDS: &[(&str, &str)] = &[
    (
        "pedidos",
        "# Pedidos duplicados\n\n## Objetivo\n\nA tabela_pedidos não duplica mais linha.\n\n## Estado\n\nA dedup do webhook entrou; falta a importação em lote.\n",
    ),
    (
        "fretes",
        "# Fretes\n\n## Objetivo\n\nCotação pelos correios na tabela_fretes.\n",
    ),
];

const LINKS: &str = "[[ligacao]]\nfrentes = [\"pedidos\", \"fretes\"]\nporque = \"a cotação de frete lê a tabela_pedidos\"\n";
const CARDS_TOML: &str = "criar = \"mcp__cartoes__criar_card\"\nler = \"mcp__cartoes__ler_card\"\n";
const ENTITIES: &str = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27\n";

/// As respostas prontas. `LEME` é o binário que montou o demo.
/// Um `gh` de mentira para o merge: o acme/loja#32 aberto até o merge, que o marca como mergeado.
const GH: &str = r#"#!/bin/sh
case "$1 $2" in
  "pr view")
    state=OPEN; [ -f "merged-$3" ] && state=MERGED
    printf '{"state":"%s","headRefOid":"5e1f0c2a9b","title":"Dedup na importação em lote","isDraft":false}\n' "$state";;
  "pr merge") touch "merged-$3";;
  *) exit 1;;
esac
"#;

const CLAUDE: &str = r###"#!/bin/sh
# O claude do demo do leme: respostas prontas, no formato stream-json do real.
set -f
out() { printf '%s\n' "$1"; }
if [ "$1" = agents ]; then
  # `claude agents --json --all`: uma sessão em cada estado do painel.
  now=$(($(date +%s) * 1000))
  ago() { echo $((now - $1 * 60000)); }
  s() { printf '{"id":"%s","sessionId":"%s-0000-4000-8000-00000000000%s","kind":"%s","cwd":"%s","name":"%s","startedAt":%s%s}' "$1" "$1" "$2" "$3" "$4" "$5" "$(ago "$6")" "$7"; }
  # Os agentes que o leme subiu pelo `--bg` abaixo vêm antes; o que conta arquivos termina em 3 s.
  bg=$(awk -v now="$now" '/contar/ { match($0, /"startedAt":[0-9]+/); at = substr($0, RSTART + 12, RLENGTH - 12)
    if (now - at >= 3000) sub(/"state":"working","pid":[0-9]+,"status":"busy"/, "\"state\":\"done\"") }
    { printf "%s,", $0 }' "$(dirname "$0")/bg.jsonl" 2>/dev/null)
  printf '[%s%s,%s,%s,%s,%s,%s,%s,%s]\n' "$bg" \
    "$(s d0c0a001 1 background /src/loja 'dedup da importação em lote' 25 ',"state":"blocked","pid":4101,"status":"idle"')" \
    "$(s d0c0a002 2 background /src/loja/.claude/worktrees/lote 'testes da importação' 12 ',"state":"working","pid":4102,"status":"busy"')" \
    "$(s d0c0a003 3 interactive /src/loja-admin 'revisão do acme/loja#31' 40 ',"pid":4103,"status":"busy"')" \
    "$(s d0c0a004 4 background /src/loja 'vigia do CI' 95 ',"state":"working","pid":4104,"status":"idle"')" \
    "$(s d0c0a005 5 background /src/fretes 'cotação dos correios' 180 ',"state":"done"')" \
    "$(s d0c0a006 6 background /src/loja 'testes do checkout' 300 ',"state":"failed"')" \
    "$(s d0c0a007 7 background /src/fretes 'refatorar a busca' 1500 ',"state":"stopped"')" \
    "$(s d0c0a008 8 interactive /src/loja 'terminal da loja' 2900 ',"pid":4108,"status":"idle"')"
  exit 0
fi
if [ "$1 $2" = "mcp list" ]; then
  # Os servidores da conta, para o trabalhador com conector negar os outros.
  out 'claude.ai Slack: https://mcp.example/slack - ✔ Connected'
  out 'cartoes: https://mcp.example/cartoes - ✔ Connected'
  out 'claude.ai Notas: https://mcp.example/notas - ! Needs authentication'
  exit 0
fi
case "$*" in *--bg*)
  # `claude --bg --name <nome> ... <prompt>`: devolve o id e o agente passa a aparecer no `agents`.
  bg="$(dirname "$0")/bg.jsonl"
  n=$(($(cat "$bg" 2>/dev/null | wc -l) + 1))
  prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; prev="$a"; done
  printf '{"id":"d0c0b00%s","sessionId":"d0c0b00%s-0000-4000-8000-00000000b00%s","kind":"background","cwd":"%s","name":"%s","startedAt":%s,"state":"working","pid":%s,"status":"busy"}\n' "$n" "$n" "$n" "$PWD" "$name" "$(($(date +%s) * 1000))" "$$" >> "$bg"
  # A última mensagem do agente, no transcript onde o Claude Code a guarda.
  session="d0c0b00$n-0000-4000-8000-00000000b00$n"
  folder="$(dirname "$0")/claude/projects/$(printf '%s' "$PWD" | sed 's/[^A-Za-z0-9]/-/g')"
  mkdir -p "$folder"
  printf '{"type":"assistant","timestamp":"2026-12-15T12:00:00Z","sessionId":"%s","message":{"content":[{"type":"text","text":"Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada."}]}}\n' "$session" > "$folder/$session.jsonl"
  echo "Background session d0c0b00$n started"
  exit 0;;
esac
case "$*" in *".settings.json"*)
  # Um trabalhador: faz o papel do hook que libera a chamada e devolve o que o leitor confere.
  read -r line
  prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
  rule=$(grep -o "portao '[^']*'" "$settings" | cut -d"'" -f2)
  echo 1 > "${rule%.json}.usado"
  case "$*" in *--add-dir*)
    # A pesquisa (o único trabalhador que lê pastas): alguns segundos, com a narração no andamento. O `/parar`
    # chega como o interrupt documentado: ela devolve o fim e para.
    ( read -r ctl; case "$ctl" in *interrupt*)
      out '{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.1}'
      kill $$;; esac ) &
    i=0
    for t in Grep Read Read Grep Read; do
      i=$((i+1))
      case $i in
        1) out '{"type":"assistant","message":{"id":"wn1","content":[{"type":"text","text":"Vou procurar onde a importação em lote grava o pedido."}]}}';;
        3) out '{"type":"assistant","message":{"id":"wn3","content":[{"type":"text","text":"Achei a gravação. Agora vou comparar com o webhook, que confere a chave antes."}]}}';;
      esac
      out '{"type":"assistant","message":{"id":"w'$t'","content":[{"type":"tool_use","name":"'$t'","input":{}}]}}'
      sleep 1
      out '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
    done
    out '{"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nA importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook. Mover a conferência para antes da gravação resolve os dois caminhos.\n\n## O que encontrei\n\nO webhook confere a chave em src/webhook.rs:22 antes de gravar; a importação em lote grava primeiro e confere depois, em src/importacao.rs:40-58, então duas linhas com a mesma chave entram quando o arquivo repete um pedido."}]}}'
    out '{"type":"result","is_error":false,"total_cost_usd":0.38}'
    exit 0;;
  esac
  out '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
  case "$line" in
    *"leitor de cards"*) said="SIM card #42";;
    *"resume para o painel"*) said="Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.";;
    *) said="SIM";;
  esac
  out '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"'"$said"'"}]}}'
  out '{"type":"result","is_error":false,"total_cost_usd":0.001}'
  exit 0;;
esac
out '{"type":"system","subtype":"init"}'
n=0
step() {
  out '{"type":"assistant","message":{"id":"m'$n$1'","usage":{"cache_creation_input_tokens":12,"cache_read_input_tokens":6400},"content":[{"type":"tool_use","name":"mcp__leme__'$1'","input":{}}]}}'
  sleep 0.2
}
# A resposta palavra por palavra (`--include-partial-messages`), depois o bloco inteiro. Uns 50
# pedaços por segundo, perto do ritmo do real: a resposta em markdown tem ~80 palavras, e o turno não
# pode demorar mais que a pesquisa em segundo plano dos testes.
say() {
  for w in $1; do
    out '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"'"$w"' "}}}'
    sleep 0.02
  done
  out '{"type":"assistant","message":{"id":"m'$n't","usage":{},"content":[{"type":"text","text":"'"$1"'"}]}}'
}
# Como o de verdade, o `total_cost_usd` soma os turnos do processo (em milésimos de dólar aqui).
spent=0
total() { printf '%d.%03d' $((spent / 1000)) $((spent % 1000)); }
end() { spent=$((spent + $1)); out '{"type":"result","is_error":false,"total_cost_usd":'$(total)',"usage":{"output_tokens":90}}'; }
mcp() { out '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"'$1'","arguments":'"$2"'}}' | "$LEME" mcp > /dev/null; }
while read -r line; do
  case "$line" in *control_request*) out '{"type":"result","is_error":true,"total_cost_usd":'$(total)',"usage":{}}'; continue;; esac
  n=$((n+1))
  case "$line" in
    *"/fundo"*)
      step aprofundar
      mcp aprofundar '{"pergunta":"Contexto: o lote de hoje gravou pedidos duplicados na tabela_pedidos. Pergunta: por que a importação em lote duplica pedido e o webhook não?","titulo":"Por que a importação em lote duplica pedido e o webhook não?","repos":["acme/loja"]}'
      say "Comecei a pesquisa em segundo plano; ela aparece no painel, e o resultado chega na próxima mensagem desta frente."
      end 12;;
    *fio*|*Slack*|*slack*)
      step ler_slack
      mcp ler_slack '{"pedido":"o fio do time no canal C0LOJA42"}'
      step entity
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","fio":"1765800000.000100","texto":"A duplicação voltou pela *importação em lote*, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar.","motivo":"o time perguntou no fio se era o mesmo erro"}'
      say "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem a sua decisão."
      end 42;;
    *mergeia*)
      step propor_merge
      mcp propor_merge '{"pr":"acme/loja#32","ordem":"mergeia o acme/loja#32","motivo":"o operador mandou mergear; o CI está verde"}'
      say "Propus o merge do acme/loja#32 no head de agora; digite acme/loja#32 no cartão para aprovar."
      end 12;;
    *card*)
      step recall
      step ler_cards
      step propor_card
      mcp propor_card '{"quadro":"acme-loja","texto":"Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.","motivo":"os dois cards da dedup do webhook foram para acme-loja, e a correção é da mesma tabela; a alternativa era acme-dados, que recebe os de relatório"}'
      say "Propus o card abaixo no quadro acme-loja; nada é criado sem a sua decisão."
      end 18;;
    *agente*)
      step subir_agente
      case "$line" in
        *contar*)
          mcp subir_agente '{"repo":"acme/loja","nome":"contar os arquivos","briefing":"Conte os arquivos da raiz da loja, sem mudar nada.","ordem":"sobe um agente","motivo":"o operador pediu"}'
          say "Subi o agente na acme/loja; o resultado chega no painel quando ele terminar.";;
        *sugira*)
          mcp subir_agente '{"repo":"acme/loja","nome":"importação em lote","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.","ordem":"","motivo":"a importação em lote duplica pela mesma causa que o webhook duplicava"}'
          say "Sugiro um agente para corrigir a importação em lote; o cartão abaixo espera a sua decisão.";;
        *)
          mcp subir_agente '{"repo":"acme/loja","nome":"listar a raiz","briefing":"Liste os arquivos da raiz da loja, sem mudar nada.","ordem":"sobe um agente","motivo":"o operador pediu"}'
          say "Subi o agente na acme/loja; ele aparece no painel, e claude stop o para.";;
      esac
      end 20;;
    *)
      step entity
      step recall
      step recall
      say "Voltou, mas **não pelo mesmo motivo**: a dedup da acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.\n\n### Onde está\n\n| PR | o quê | estado |\n|:-|:-|:-|\n| acme/loja#12 | dedup do webhook | mergeado ✓ |\n| acme/loja#31 | dedup da importação | aberto |\n\n### O que falta\n\n- [x] o webhook confere a chave desde 18/11\n- [ ] a importação grava antes de conferir (\`src/importacao.rs:40-58\`)\n\n\`\`\`rust\nif existe(&chave)? { return Ok(()); }\n\`\`\`\n\n> A correção é conferir a chave na mesma transação do lote.\n\nMais no [desenho da importação](https://example.com/loja/importacao)."
      end 31;;
  esac
done
"###;

/// O fim da conversa de algumas sessões do demo, para a última mensagem do painel.
const LAST: &[(&str, &str, &str)] = &[
    (
        "-src-loja",
        "d0c0a001",
        "Achei duas causas para a duplicação. Sigo pela importação em lote, que é a mais simples, ou pelo webhook? Preciso da sua escolha antes de mexer na tabela_pedidos.",
    ),
    (
        "-src-loja",
        "d0c0a002",
        "Rodando os testes da importação em lote: 42 de 57 passaram até agora, nenhum falhou.",
    ),
    (
        "-src-fretes",
        "d0c0a005",
        "Pronto: a cotação usa a tabela_fretes e o PR acme/fretes#7 está com o CI verde.",
    ),
];

fn toml_str(p: &Path) -> String {
    serde_json::Value::from(p.to_string_lossy()).to_string()
}

/// Monta a pasta do demo e aponta o leme para ela (`LEME_CONFIG`, `LEME_DATA`, `LEME_CLAUDE`,
/// `LEME_GH`). Roda antes de qualquer thread: as variáveis valem para os cérebros e trabalhadores que
/// sobem depois.
pub fn setup(dir: &Path) -> Res<()> {
    let dir = std::path::absolute(dir)?;
    let (conf, data) = (dir.join("config"), dir.join("data"));
    std::fs::create_dir_all(&conf)?;
    std::fs::create_dir_all(data.join("cards"))?;
    std::fs::write(
        conf.join("config.toml"),
        format!(
            "config_dir = {}\nmodelo = \"sonnet\"\n",
            toml_str(&dir.join("claude"))
        ),
    )?;
    std::fs::write(conf.join("entities.toml"), ENTITIES)?;
    // Um conector de cards de mentira e um quadro, para o cartão de card.
    std::fs::write(conf.join("cards.toml"), CARDS_TOML)?;
    std::fs::write(conf.join("links.toml"), LINKS)?;
    // Um repositório de mentira, para o agente subir numa pasta do `repos.toml`.
    std::fs::create_dir_all(dir.join("loja"))?;
    std::fs::write(
        conf.join("repos.toml"),
        format!("\"acme/loja\" = {}\n", toml_str(&dir.join("loja"))),
    )?;
    for (name, card) in CARDS {
        std::fs::write(data.join("cards").join(format!("{name}.md")), card)?;
    }
    for (project, id, text) in LAST {
        let session = format!("{id}-0000-4000-8000-00000000000{}", &id[7..]);
        let line = serde_json::json!({"type": "assistant", "timestamp": "2026-12-15T12:00:00Z",
            "sessionId": session, "message": {"content": [{"type": "text", "text": text}]}});
        let folder = dir.join("claude/projects").join(project);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(format!("{session}.jsonl")), format!("{line}\n"))?;
    }
    let exe = std::env::current_exe()?;
    let claude = dir.join("claude.sh");
    let script = CLAUDE.replacen(
        "out() {",
        &format!("LEME={}\nout() {{", sh_quote(&exe.to_string_lossy())),
        1,
    );
    std::fs::write(&claude, script)?;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755))?;
    let gh = dir.join("gh.sh");
    std::fs::write(&gh, GH)?;
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755))?;
    // SAFETY: roda no começo do `leme serve`, antes de subir qualquer thread.
    unsafe {
        std::env::set_var("LEME_CONFIG", &conf);
        std::env::set_var("LEME_DATA", &data);
        std::env::set_var("LEME_CLAUDE", &claude);
        std::env::set_var("LEME_GH", &gh);
    }
    Ok(())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Um merge que chega logo depois de abrir, para a linha de evento aparecer; uma vez por pasta, como
/// um merge de verdade, para o demo reaberto não ver o mesmo merge de novo.
pub fn events_later(cfg: &Config) {
    let db = cfg.db_path();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let add = || -> Res<()> {
            let c = db::open(&db)?;
            let tx = db::write(&c)?;
            let id = db::next_id(&tx, "event")?;
            tx.execute(
                "INSERT INTO event(id, ws, at, kind, ref) SELECT ?1, 'pedidos', ?2, 'merge', 'acme/loja#31'
                 WHERE NOT EXISTS (SELECT 1 FROM event WHERE ref = 'acme/loja#31')",
                rusqlite::params![id, time::now_ms()],
            )?;
            tx.commit()?;
            Ok(())
        };
        if let Err(e) = add() {
            eprintln!("leme serve: o evento do demo falhou: {e}");
        }
    });
}
