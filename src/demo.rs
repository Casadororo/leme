//! `leme serve --demo <pasta>`: o núcleo de verdade com dados sintéticos e um `claude` de mentira
//! que responde sempre o mesmo, para os testes e os prints do app (`.claude/rules/app.md`). Nada sai
//! da pasta: a configuração, o banco e o `claude` ficam nela, e o vigia do gh não roda.
//!
//! O `claude` do demo fala o stream-json do real, com a resposta palavra por palavra como o cérebro a
//! recebe (`--include-partial-messages`). Uma mensagem que fala de fio ou de Slack lê o fio e
//! propõe uma resposta pelo `leme mcp` de verdade (o turno fica contaminado e o cartão aparece); as
//! outras respondem sobre a tabela_pedidos. Aprovar o cartão envia pelo enviador de verdade, que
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

const ENTITIES: &str = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27\n";

/// As respostas prontas. `LEME` é o binário que montou o demo.
const CLAUDE: &str = r###"#!/bin/sh
# O claude do demo do leme: respostas prontas, no formato stream-json do real.
set -f
out() { printf '%s\n' "$1"; }
if [ "$1" = agents ]; then
  # `claude agents --json --all`: uma sessão em cada estado do painel.
  now=$(($(date +%s) * 1000))
  ago() { echo $((now - $1 * 60000)); }
  s() { printf '{"id":"%s","sessionId":"%s-0000-4000-8000-00000000000%s","kind":"%s","cwd":"%s","name":"%s","startedAt":%s%s}' "$1" "$1" "$2" "$3" "$4" "$5" "$(ago "$6")" "$7"; }
  # Os agentes que o leme subiu pelo `--bg` abaixo vêm antes.
  printf '[%s%s,%s,%s,%s,%s,%s,%s,%s]\n' "$(tr '\n' ',' < "$(dirname "$0")/bg.jsonl" 2>/dev/null)" \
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
case "$*" in *--bg*)
  # `claude --bg --name <nome> ... <prompt>`: devolve o id e o agente passa a aparecer no `agents`.
  bg="$(dirname "$0")/bg.jsonl"
  n=$(($(cat "$bg" 2>/dev/null | wc -l) + 1))
  prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; prev="$a"; done
  printf '{"id":"d0c0b00%s","sessionId":"d0c0b00%s-0000-4000-8000-00000000b00%s","kind":"background","cwd":"%s","name":"%s","startedAt":%s,"state":"working","pid":%s,"status":"busy"}\n' "$n" "$n" "$n" "$PWD" "$name" "$(($(date +%s) * 1000))" "$$" >> "$bg"
  echo "Background session d0c0b00$n started"
  exit 0;;
esac
case "$*" in *".settings.json"*)
  # Um trabalhador: faz o papel do hook que libera a chamada e devolve o que o leitor confere.
  read -r line
  prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
  rule=$(grep -o "portao '[^']*'" "$settings" | cut -d"'" -f2)
  echo 1 > "${rule%.json}.usado"
  case "$*" in *opus*)
    # A pesquisa (o modelo forte): alguns segundos, com as ferramentas no andamento.
    for t in Grep Read Read Grep; do
      out '{"type":"assistant","message":{"id":"w'$t'","content":[{"type":"tool_use","name":"'$t'","input":{}}]}}'
      sleep 1
      out '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
    done
    out '{"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nA importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook. Mover a conferência para antes da gravação resolve os dois caminhos.\n\n## O que encontrei\n\nO webhook confere a chave em src/webhook.rs:22 antes de gravar; a importação em lote grava primeiro e confere depois, em src/importacao.rs:40-58, então duas linhas com a mesma chave entram quando o arquivo repete um pedido."}]}}'
    out '{"type":"result","is_error":false,"total_cost_usd":0.38}'
    exit 0;;
  esac
  out '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
  out '{"type":"assistant","message":{"id":"w","content":[{"type":"text","text":"SIM"}]}}'
  out '{"type":"result","is_error":false,"total_cost_usd":0.001}'
  exit 0;;
esac
out '{"type":"system","subtype":"init"}'
n=0
step() {
  out '{"type":"assistant","message":{"id":"m'$n$1'","usage":{"cache_creation_input_tokens":12,"cache_read_input_tokens":6400},"content":[{"type":"tool_use","name":"mcp__leme__'$1'","input":{}}]}}'
  sleep 0.2
}
# A resposta palavra por palavra (`--include-partial-messages`), depois o bloco inteiro.
say() {
  for w in $1; do
    out '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"'"$w"' "}}}'
    sleep 0.04
  done
  out '{"type":"assistant","message":{"id":"m'$n't","usage":{},"content":[{"type":"text","text":"'"$1"'"}]}}'
}
end() { out '{"type":"result","is_error":false,"total_cost_usd":'$1',"usage":{"output_tokens":90}}'; }
mcp() { out '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"'$1'","arguments":'"$2"'}}' | "$LEME" mcp > /dev/null; }
while read -r line; do
  case "$line" in *control_request*) out '{"type":"result","is_error":true,"total_cost_usd":0,"usage":{}}'; continue;; esac
  n=$((n+1))
  case "$line" in
    *"/fundo"*)
      step aprofundar
      mcp aprofundar '{"pergunta":"Por que a importação em lote duplica pedido e o webhook não?","repos":["acme/loja"]}'
      say "Comecei a pesquisa em segundo plano; ela aparece no painel, e o resultado chega na próxima mensagem desta frente."
      end 0.012;;
    *fio*|*Slack*|*slack*)
      step ler_slack
      mcp ler_slack '{"pedido":"o fio do time no canal C0LOJA42"}'
      step entity
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","fio":"1765800000.000100","texto":"A duplicação voltou pela importação em lote, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar.","motivo":"o time perguntou no fio se era o mesmo erro"}'
      say "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem a sua decisão."
      end 0.042;;
    *agente*)
      step subir_agente
      case "$line" in
        *sugira*)
          mcp subir_agente '{"repo":"acme/loja","nome":"importação em lote","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.","ordem":"","motivo":"a importação em lote duplica pela mesma causa que o webhook duplicava"}'
          say "Sugiro um agente para corrigir a importação em lote; o cartão abaixo espera a sua decisão.";;
        *)
          mcp subir_agente '{"repo":"acme/loja","nome":"listar a raiz","briefing":"Liste os arquivos da raiz da loja, sem mudar nada.","ordem":"sobe um agente","motivo":"o operador pediu"}'
          say "Subi o agente na acme/loja; ele aparece no painel, e claude stop o para.";;
      esac
      end 0.02;;
    *)
      step entity
      step recall
      step recall
      say "Voltou, mas não pelo mesmo motivo. A dedup da acme/loja#12 entrou em 18/11 (mergeado ✓) e trata o reenvio do webhook; o caso de hoje é a importação em lote, que grava antes de conferir a chave (src/importacao.rs:40-58)."
      end 0.031;;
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

/// Monta a pasta do demo e aponta o leme para ela (`LEME_CONFIG`, `LEME_DATA`, `LEME_CLAUDE`). Roda
/// antes de qualquer thread: as variáveis valem para os cérebros e trabalhadores que sobem depois.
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
    // SAFETY: roda no começo do `leme serve`, antes de subir qualquer thread.
    unsafe {
        std::env::set_var("LEME_CONFIG", &conf);
        std::env::set_var("LEME_DATA", &data);
        std::env::set_var("LEME_CLAUDE", &claude);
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
            let id = db::next_id(&c, "event")?;
            c.execute(
                "INSERT INTO event(id, ws, at, kind, ref) SELECT ?1, 'pedidos', ?2, 'merge', 'acme/loja#31'
                 WHERE NOT EXISTS (SELECT 1 FROM event WHERE ref = 'acme/loja#31')",
                rusqlite::params![id, time::now_ms()],
            )?;
            Ok(())
        };
        if let Err(e) = add() {
            eprintln!("leme serve: o evento do demo falhou: {e}");
        }
    });
}
