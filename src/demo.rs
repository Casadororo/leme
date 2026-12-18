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
use crate::chat::Out;
use crate::config::Config;
use crate::{db, tasks, time};
use serde_json::json;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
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

/// Um `gh` de mentira: o acme/loja#32 aberto, verde e aprovado até o merge, que o marca como
/// mergeado; e o PR da branch da loja (`feat/importacao`), com o CI rodando, só depois que o trabalho
/// da importação mudou a loja (os outros trabalhos do demo rodam na mesma pasta e não abrem PR).
const GH: &str = r#"#!/bin/sh
case "$1 $2" in
  "pr view")
    state=OPEN; [ -f "merged-$3" ] && state=MERGED
    # Os PRs que a memória do demo cita, mergeados (o selo da conferência).
    merged=null
    case "$3" in 12) state=MERGED; merged='"2026-11-18T14:00:00Z"';; 215) state=MERGED; merged='"2026-12-10T16:30:00Z"';; esac
    printf '{"state":"%s","mergedAt":'"$merged"',"headRefOid":"5e1f0c2a9b","title":"Dedup na importação em lote","isDraft":false,"statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"}],"reviewDecision":"APPROVED","latestReviews":[{"state":"APPROVED"}],"mergeable":"MERGEABLE","additions":46,"deletions":7,"changedFiles":3}\n' "$state";;
  "pr merge") touch "merged-$3";;
  "pr list")
    grep -qs conferir_chave "$(dirname "$0")/loja/src/importacao.rs" || { echo '[]'; exit 0; }
    printf '[{"number":91,"title":"Importação confere a chave antes de gravar","state":"OPEN","statusCheckRollup":[{"status":"IN_PROGRESS"}],"latestReviews":[],"reviewRequests":[]}]\n';;
  *) exit 1;;
esac
"#;

const CLAUDE: &str = r###"#!/bin/sh
# O claude do demo do leme: respostas prontas, no formato stream-json do real.
set -f
out() { printf '%s\n' "$1"; }
now=$(($(date +%s%N) / 1000000))
jobs="$(dirname "$0")/bg"
loja="$(dirname "$0")/loja"
# A mensagem do trabalho, no transcript onde o Claude Code a guarda. `TOOL:<id>` é uma ferramenta que
# começa a rodar (um teste demorado) e `BACK:<id>`, a volta dela: entre as duas, não há pausa.
tell() {
  folder="$(dirname "$0")/claude/projects/$(cat "$jobs/$1.pasta" | sed 's/[^A-Za-z0-9]/-/g')"
  mkdir -p "$folder"
  conv="$folder/$1-0000-4000-8000-000000000000.jsonl"
  case "$2" in
    TOOL:*) printf '{"type":"assistant","sessionId":"%s","message":{"content":[{"type":"tool_use","id":"%s","name":"Bash","input":{"command":"cargo test"}}]}}\n' "$1" "${2#TOOL:}" >> "$conv";;
    BACK:*) printf '{"type":"user","sessionId":"%s","message":{"content":[{"type":"tool_result","tool_use_id":"%s","content":"ok"}]}}\n' "$1" "${2#BACK:}" >> "$conv";;
    *) printf '{"type":"assistant","timestamp":"2026-12-15T12:00:00Z","sessionId":"%s-0000-4000-8000-000000000000","message":{"content":[{"type":"text","text":"%s"}]}}\n' "$1" "$2" >> "$conv";;
  esac
}
# O roteiro de um trabalho: `script <id> "<ms>|<mensagem>"...` grava as mensagens com a hora, e cada
# `claude agents` leva ao transcript as que já chegaram (`play`), como um trabalho que escreve aos
# poucos.
script() {
  id=$1; shift
  for l in "$@"; do printf '%s\t%s\n' "$((now + ${l%%|*}))" "${l#*|}"; done > "$jobs/$id.roteiro"
  play "$id"
}
play() {
  [ -e "$jobs/$1.roteiro" ] || return 0
  : > "$jobs/$1.resto"
  while IFS='	' read -r at text; do
    if [ "$now" -ge "$at" ]; then tell "$1" "$text"; else printf '%s\t%s\n' "$at" "$text" >> "$jobs/$1.resto"; fi
  done < "$jobs/$1.roteiro"
  mv "$jobs/$1.resto" "$jobs/$1.roteiro"
}
if [ "$1" = agents ]; then
  # `claude agents --json --all`: as sessões do operador, uma em cada estado do CLI, que o leme não
  # mostra, e os trabalhos que o leme começou pelo `--bg` abaixo, cada um no estado da hora.
  ago() { echo $((now - $1 * 60000)); }
  s() { printf '{"id":"%s","sessionId":"%s-0000-4000-8000-00000000000%s","kind":"%s","cwd":"%s","name":"%s","startedAt":%s%s},' "$1" "$1" "$2" "$3" "$4" "$5" "$(ago "$6")" "$7"; }
  out=""
  # O script roda com `set -f`: a lista dos trabalhos vem do `ls`, não de um glob.
  for id in $(ls "$jobs" 2>/dev/null | sed -n 's/\.nome$//p'); do
    play "$id"
    f="$jobs/$id.nome"
    st='"state":"working","pid":4200,"status":"busy"'
    if [ -e "$jobs/$id.parado" ]; then st='"state":"stopped"'
    elif [ -e "$jobs/$id.pergunta" ] && [ "$now" -ge "$(cat "$jobs/$id.pergunta")" ]; then st='"state":"blocked","pid":4200,"status":"idle"'
    elif [ -e "$jobs/$id.fim" ] && [ "$now" -ge "$(cat "$jobs/$id.fim")" ]; then st='"state":"done"'
    fi
    out="$out$(printf '{"id":"%s","sessionId":"%s-0000-4000-8000-000000000000","kind":"background","cwd":"%s","name":"%s","startedAt":%s,%s},' "$id" "$id" "$(cat "$jobs/$id.pasta")" "$(cat "$f")" "$(cat "$jobs/$id.inicio")" "$st")"
  done
  out="$out$(s d0c0a001 1 background /src/loja 'dedup da importação em lote' 25 ',"state":"blocked","pid":4101,"status":"idle"')"
  out="$out$(s d0c0a002 2 background /src/loja/.claude/worktrees/lote 'testes da importação' 12 ',"state":"working","pid":4102,"status":"busy"')"
  out="$out$(s d0c0a003 3 interactive /src/loja-admin 'revisão do acme/loja#31' 40 ',"pid":4103,"status":"busy"')"
  out="$out$(s d0c0a005 5 background /src/fretes 'cotação dos correios' 180 ',"state":"done"')"
  out="$out$(s d0c0a006 6 background /src/loja 'testes do checkout' 300 ',"state":"failed"')"
  printf '[%s]\n' "${out%,}"
  exit 0
fi
if [ "$1" = stop ]; then
  touch "$jobs/$2.parado"
  echo "stopped $2"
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
  # `claude --bg --name <nome> ... <prompt>`: o trabalho começa e passa a aparecer no `agents`. O
  # «contar» termina em 3 s; o «conferir» para numa pergunta em 1,5 s. `--bg --name <nome> --resume
  # <conversa> <resposta>`: a mesma sessão acorda com a resposta, com o mesmo id, e termina em 3 s.
  mkdir -p "$jobs"
  prev=""; resume=""; for a in "$@"; do
    [ "$prev" = "--name" ] && name="$a"; [ "$prev" = "--resume" ] && resume="$a"; prev="$a"
  done
  said=$(printf '%s' "$a" | tr -d '"\\')
  if [ -n "$resume" ]; then
    id=${resume%%-*}
    rm -f "$jobs/$id.pergunta" "$jobs/$id.parado"
    echo "$now" > "$jobs/$id.inicio"
    echo $((now + 3000)) > "$jobs/$id.fim"
    # A mensagem que esperou a pausa (`tasks::told_prompt`): o que o operador disse é a primeira linha.
    told=$(printf '%s' "$said" | head -1 | sed -n 's/^O operador diz, no meio do trabalho: //p')
    case "$(cat "$jobs/$id.nome")" in
      *settings*) echo $((now + 3500)) > "$jobs/$id.fim"
        script "$id" "0|Anotado: ${told%.}. Sigo só com o backend das settings; a tela de configurações fica para outro PR." \
          "3000|Pronto: abri o acme/loja#93 só com o backend das settings, e os testes passam.";;
      *"confere a chave"*) script "$id" "0|Passo 4: abrindo o PR, ficando com ${said%.}." \
        "2800|Pronto: abri o acme/loja#91. A importação confere a chave antes de gravar, e o teste do lote com chave repetida passa.";;
      *) script "$id" "0|Anotado: ${said%.}. Conferi só as pastas visíveis: README.md, src/ e docs/. Não mudei nada.";;
    esac
    echo "backgrounded · $id · $(cat "$jobs/$id.nome")"
    exit 0
  fi
  n=$(($(ls "$jobs" | grep -c '\.nome$') + 1))
  id="d0c0b00$n"
  printf '%s' "$name" > "$jobs/$id.nome"
  printf '%s' "$PWD" > "$jobs/$id.pasta"
  echo "$now" > "$jobs/$id.inicio"
  # Cada trabalho diz o plano e anda pelos passos (`script`), como o briefing pede.
  case "$name" in
    *contar*) echo $((now + 3000)) > "$jobs/$id.fim"
      script "$id" "0|Plano:\n- Listar a raiz\n- Contar os itens\n\nListando a raiz da loja." \
        "1500|Passo 2: contando os itens." \
        "2900|Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.";;
    *settings*) echo $((now + 60000)) > "$jobs/$id.fim"
      # Roda um teste demorado do passo 2 ao 3: a mensagem do operador espera a volta dele.
      script "$id" "0|Plano:\n- Ler as settings\n- Mudar o backend\n- Mudar a tela de configurações\n- Abrir o PR\n\nLendo as settings da loja." \
        "1200|Passo 2: mudando o backend das settings e rodando os testes." \
        "1500|TOOL:t1" \
        "14000|BACK:t1" \
        "14100|Os testes do backend passaram.";;
    *conferir*) echo $((now + 1500)) > "$jobs/$id.pergunta"
      script "$id" "0|Plano:\n- Listar as pastas\n- Conferir as ocultas\n\nListando as pastas da raiz." \
        "1400|Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?\n- Só as visíveis\n- Incluir as ocultas";;
    *"confere a chave"*)
      # Muda a loja de verdade (o painel mostra o diff) e para numa pergunta com opções.
      printf 'fn conferir_chave() {}\n// confere a chave antes de gravar\n' >> src/importacao.rs
      mkdir -p tests && printf '#[test]\nfn lote_com_chave_repetida() {}\n' > tests/importacao.rs
      echo $((now + 7000)) > "$jobs/$id.pergunta"
      script "$id" "0|Plano:\n- Achar onde a importação grava\n- Conferir a chave antes de gravar\n- Escrever o teste do lote\n- Abrir o PR\n\nProcurando onde a importação grava o pedido." \
        "1800|Passo 2: mudando a importação para conferir a chave antes de gravar." \
        "3600|Desvio: o teste do lote não roda sem o banco · uso o banco em memória dos testes" \
        "5000|Passo 3: escrevendo o teste do lote com chave repetida." \
        "6900|O lote de exemplo tem 2 pedidos com a mesma chave e valores diferentes. Fico com o primeiro ou com o último?\n- Ficar com o primeiro\n- Ficar com o último";;
    *) script "$id" "0|Plano:\n- Ler a raiz\n- Listar os arquivos\n- Escrever a lista\n\nLendo a raiz da loja.";;
  esac
  echo "backgrounded · $id · $name"
  exit 0;;
esac
case "$*" in *"--name leme"*)
  # Uma análise na pasta de um repositório (`sessions.rs`): stream-json, uma resposta por mensagem,
  # com um comando no meio, e o resumo quando o leme avisa que vai pausá-la. Como o de verdade, o
  # `total_cost_usd` soma o processo. O interrupt documentado devolve o fim.
  spent=0; k=0
  while read -r line; do
    k=$((k+1)); spent=$((spent + 120))
    total=$(printf '%d.%03d' $((spent / 1000)) $((spent % 1000)))
    case "$line" in
      *control_request*)
        out '{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":'$total'}'
        continue;;
      *"vai pausar"*)
        out '{"type":"assistant","message":{"id":"r'$k'","content":[{"type":"text","text":"Resumo: li a importação em lote e rodei o teste dela na pasta; a conferência da chave faz uma consulta por pedido."}]}}'
        out '{"type":"result","is_error":false,"total_cost_usd":'$total'}'
        continue;;
      *"o webhook repete"*) said='O webhook repete porque o reenvio chega antes da gravação terminar: a dedup confere a chave fora da transação. Rodei o teste do webhook na pasta da loja e ele passa.\n\nO que não foi verificado: o tempo de reenvio do provedor.';;
      *) said='A importação em lote confere a chave pedido a pedido, uma consulta para cada um: no lote de exemplo, 500 consultas. Rodei o teste da importação na pasta da loja e ele passa.\n\nO que não foi verificado: o tempo com o banco de verdade.';;
    esac
    # Alguns passos, um por segundo, para a caixa viva trocar a linha (o demo roda na pasta da loja).
    for tool in 'Read|{"file_path":"'"$PWD"'/src/importacao.rs"}' 'Grep|{"pattern":"grava"}' 'Read|{"file_path":"'"$PWD"'/src/webhook.rs"}' 'Bash|{"command":"cargo test importacao"}'; do
      out '{"type":"assistant","message":{"id":"a'$k'","content":[{"type":"tool_use","id":"t'$k'","name":"'"${tool%%|*}"'","input":'"${tool#*|}"'}]}}'
      sleep 1
      out '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t'$k'","content":"ok"}]}}'
    done
    out '{"type":"assistant","message":{"id":"b'$k'","content":[{"type":"text","text":"'"$said"'"}]}}'
    out '{"type":"result","is_error":false,"total_cost_usd":'$total'}'
  done
  exit 0;;
esac
case "$*" in *".settings.json"*)
  # Um trabalhador: faz o papel do hook que libera a chamada e devolve o que o leitor confere. O
  # trabalhador com conector pergunta antes o estado dele, e só manda o pedido com ele conectado.
  while read -r line; do
    case "$line" in *mcp_status*)
      out '{"type":"control_response","response":{"subtype":"success","request_id":"leme-conectores","response":{"mcpServers":[{"name":"cartoes","status":"connected"},{"name":"claude.ai Slack","status":"connected"}]}}}'
      continue;;
    esac
    break
  done
  prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
  rule=$(grep -o "portao '[^']*'" "$settings" | cut -d"'" -f2)
  # Um escritor lento, para a tela mostrar o «executando» e o cancelar: antes de o portão liberar a
  # escrita (dá para cancelar) e depois dela (não dá mais).
  sleep ${LEME_DEMO_LENTO_ANTES:-0}
  # Enquanto existir o arquivo `recusa`, o portão nunca libera: a falha é de antes da escrita.
  [ -e "$LEME_DEMO/recusa" ] || echo 1 > "${rule%.json}.usado"
  sleep ${LEME_DEMO_LENTO_DEPOIS:-0}
  case "$*" in *--add-dir*)
    case "$line" in *"numa ordem que o operador agendou"*)
      # A pesquisa de uma ordem agendada: rápida, e a primeira linha diz se há novidade. O merge do
      # acme/loja#91 é novidade; a versão no ar ainda não subiu.
      case "$line" in
        *91*) said='Novidade: sim\n\n## Resposta direta\n\nO acme/loja#91 foi mergeado às 14:02, e o CI da main ficou verde depois dele.';;
        *) said='Novidade: não\n\n## Resposta direta\n\nAinda é a 1.4.2 no ar; a 1.5.0 está terminando o CI da main.';;
      esac
      sleep 1
      out '{"type":"assistant","message":{"id":"wa","content":[{"type":"text","text":"'"$said"'"}]}}'
      out '{"type":"result","is_error":false,"total_cost_usd":0.03}'
      exit 0;;
    esac
    # A pesquisa (o único trabalhador que lê pastas): alguns segundos, com a narração no andamento. O `/parar`
    # chega como o interrupt documentado: ela devolve o fim e para.
    # O que o operador disse no meio chega como mensagem: o eco, com o uuid, diz que ela foi lida. O sh
    # dá `/dev/null` de entrada ao que roda em segundo plano, e no dash nem o `<&0` muda isso: a
    # entrada vai por outro descritor.
    exec 3<&0
    ( while read -r ctl; do case "$ctl" in
      *interrupt*)
        out '{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.1}'
        kill $$;;
      *'"type":"user"'*)
        uuid=$(printf '%s' "$ctl" | grep -o '"uuid":"[^"]*"' | cut -d'"' -f4)
        out '{"type":"user","isReplay":true,"uuid":"'"$uuid"'","message":{"role":"user","content":"dito"}}';;
    esac; done ) <&3 &
    # A narração diz o plano e os passos; cada leitura, com o que leu, vira uma fonte.
    note() { out '{"type":"assistant","message":{"id":"wn'$1'","content":[{"type":"text","text":"'"$2"'"}]}}'; }
    tool() {
      out '{"type":"assistant","message":{"id":"w'$1'","content":[{"type":"tool_use","name":"'$2'","input":'"$3"'}]}}'
      sleep "${4:-1}"
      out '{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}'
    }
    case "$line" in *LONGA*)
      # A que roda por minutos (o dia cheio): o mesmo ritmo de um passo a cada poucos segundos.
      note 1 'Plano:\n- Entender a pergunta\n- Ler as fontes\n- Conferir\n- Concluir\n\nComeço pelo histórico de hoje.'
      i=0
      while [ $i -lt 300 ]; do
        i=$((i+1))
        case $((i % 60)) in 20) note $i 'Passo 2: lendo as fontes do dia.';; 40) note $i 'Passo 3: conferindo os horários.';; esac
        tool $i Read '{"file_path":"'"$loja"'/src/importacao.rs"}' 2
      done
      exit 0;;
    esac
    case "$line" in *rcb*)
      # A que esbarra numa parede: diz onde, e termina sem conclusão.
      note 1 'Plano:\n- Achar o merge\n- Ler o que ele levou\n- Conferir a rcb\n\nVou achar o merge da remoção.'
      tool 1 Bash '{"command":"gh pr view 58 -R acme/loja --json state,title,mergedAt"}'
      note 2 'Passo 2: lendo o que o merge levou.'
      tool 2 Bash '{"command":"git -C '"$loja"' log --oneline -5"}'
      note 3 'Desvio: o diff do merge não está no clone · leio os commits do PR'
      tool 3 Bash '{"command":"gh api repos/acme/loja/commits/5e1f0c2a9b"}'
      note 4 'Sem saída: o commit veio de acme/pagamentos, que o leme não lê.'
      tool 4 Grep '{"pattern":"rcb"}'
      out '{"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nNão deu para concluir: o merge do acme/loja#58 trouxe um commit de acme/pagamentos, e o leme não lê esse repositório. Próximo passo: dar ao leme a pasta de acme/pagamentos ou perguntar a quem cuida dele.\n\n## O que encontrei\n\nO acme/loja#58 entrou em 09/12; o commit 5e1f0c2 que ele levou é de acme/pagamentos."}]}}'
      out '{"type":"result","is_error":false,"total_cost_usd":0.12}'
      exit 0;;
    esac
    note 1 'Plano:\n- Achar onde a importação grava\n- Comparar com o webhook\n- Conferir o PR da dedup\n\nVou procurar onde a importação em lote grava o pedido.'
    tool 1 Grep '{"pattern":"grava"}'
    tool 2 Read '{"file_path":"'"$loja"'/src/importacao.rs"}'
    note 3 'Passo 2: achei a gravação. Agora vou comparar com o webhook, que confere a chave antes.'
    tool 3 Read '{"file_path":"'"$loja"'/src/webhook.rs"}'
    tool 4 Bash '{"command":"git -C '"$loja"' log --oneline -5"}'
    note 5 'Passo 3: conferindo o PR da dedup.'
    tool 5 Bash '{"command":"gh pr view 12 -R acme/loja --json state,title,mergedAt"}'
    out '{"type":"assistant","message":{"id":"wr","content":[{"type":"text","text":"## Resposta direta\n\nA importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook. Mover a conferência para antes da gravação resolve os dois caminhos.\n\n## O que encontrei\n\nO webhook confere a chave em src/webhook.rs:22 antes de gravar; a importação em lote grava primeiro e confere depois, em src/importacao.rs:40-58, então duas linhas com a mesma chave entram quando o arquivo repete um pedido."}]}}'
    out '{"type":"result","is_error":false,"total_cost_usd":0.38}'
    exit 0;;
  esac
  # Enquanto existirem estes arquivos na pasta do demo: `recusa`, o portão nunca liberou (falha de antes
  # da escrita, dá para tentar de novo); `erro`, o conector devolve um erro depois do portão (timeout,
  # que pode ter criado mesmo assim); `muda`, o escritor acaba sem dizer o resultado.
  if [ -e "$LEME_DEMO/recusa" ]; then out '{"type":"result","is_error":false,"total_cost_usd":0.01}'; exit 0; fi
  if [ -e "$LEME_DEMO/erro" ]; then res='MCP error -32001: Request timed out'; out '{"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"'"$res"'"}]}}'; out '{"type":"result","is_error":false,"total_cost_usd":0.01}'; exit 0; fi
  if [ -e "$LEME_DEMO/muda" ]; then out '{"type":"result","is_error":false,"total_cost_usd":0.01}'; exit 0; fi
  # O conector que o escritor chama devolve o link do que criou, em JSON, como o real.
  res='{\"id\":\"42\",\"title\":\"Dedup na importação em lote https://enganoso.example.test/x\",\"url\":\"https://itens.example.test/c/42\"}'; iserr=false
  out '{"type":"user","message":{"content":[{"type":"tool_result","is_error":'$iserr',"content":"'"$res"'"}]}}'
  case "$line" in
    *"leitor de cards"*) sleep ${LEME_DEMO_LENTO_LEITOR:-0}; said="SIM card #42";;
    *"resume para o painel"*acme/loja#91*) said="A importação confere a chave antes de gravar; o teste do lote com chave repetida passa, e o acme/loja#91 está aberto.";;
    *"resume para o painel"*Anotado*) said="Conferiu só as pastas visíveis da raiz (README.md, src/ e docs/), como pedido, sem mudar nada.";;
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
# pode demorar mais que a pesquisa dos testes.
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
# A leitura direta de um conector: a chamada passa pelo portão do cérebro, que é quem marca o turno
# como contaminado (o hook do Claude Code, aqui feito à mão).
prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
case "$settings" in '{'*) body=$settings;; *) body=$(cat "$settings");; esac
rule=$(printf '%s' "$body" | grep -o "portao '[^']*'" | cut -d"'" -f2)
reads() {
  out '{"type":"assistant","message":{"id":"m'$n'r","usage":{},"content":[{"type":"tool_use","name":"'$1'","input":{}}]}}'
  printf '{"tool_name":"%s","tool_input":{}}' "$1" | "$LEME" portao "$rule" 2>/dev/null
  sleep 0.2
}
# A troca de modelo do turno difícil (`set_model`, `apply_flag_settings`): responde como o real.
ctl() {
  id=${1#*'"request_id":"'}; id=${id%%'"'*}
  out '{"type":"control_response","response":{"subtype":"success","request_id":"'"$id"'","response":{}}}'
}
said() { out '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"'$1'","arguments":'"$2"'}}' | "$LEME" mcp; }
while read -r line; do
  case "$line" in *set_model*|*apply_flag_settings*) ctl "$line"; continue;; esac
  case "$line" in *mcp_status*) out '{"type":"control_response","response":{"subtype":"success","request_id":"x","response":{"mcpServers":[{"name":"cartoes","status":"connected"},{"name":"claude.ai Slack","status":"connected"}]}}}'; continue;; esac
  case "$line" in *control_request*) out '{"type":"result","is_error":true,"total_cost_usd":'$(total)',"usage":{}}'; continue;; esac
  # O cenário sai da mensagem do operador, não da linha de formato que o núcleo põe no fim.
  line=${line%%'[leme · formato'*}
  n=$((n+1))
  case "$line" in
    *'"type":"image"'*)
      # A imagem vem antes do texto, em base64: as letras dela não podem cair nos casos de baixo.
      k=$(printf '%s' "$line" | grep -o '"type":"image"' | wc -l)
      say "Recebi $k imagem(ns) junto com a mensagem e olhei antes de responder."
      end 15;;
    *"guarda na memória"*)
      # O operador manda guardar o que o leme leu: o fato vai pela ferramenta, com as palavras dele.
      step recall
      step guardar_na_memoria
      mcp guardar_na_memoria '{"texto":"A consulta de pedidos da loja lê a tabela_pedidos sem UNION e sem HAVING, com um nome de aba por consulta.","fonte":"'"$loja"'/CLAUDE.local.md","ordem":"guarda na memória o essencial"}'
      say "Li as regras da loja: a consulta de pedidos não usa UNION nem HAVING, e cada consulta leva o nome da aba."
      end 14;;
    *'"content":"pode'*)
      # O «pode» à oferta do turno anterior: o trabalho começa como pedido do operador.
      step comecar_trabalho
      mcp comecar_trabalho '{"repo":"acme/loja","nome":"importação em lote","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.","ordem":"pode","motivo":"o operador aceitou a oferta"}'
      say "Comecei a corrigir a importação em lote na acme/loja; ele aparece no painel."
      end 20;;
    *"o que está agendado"*)
      step agenda
      n=$(said agenda '{}' | grep -o '[0-9]* orde[mn]s\? agendadas\?' | head -1)
      say "Tem ${n:-nada agendado}: estão no painel, embaixo, com a próxima vez de cada uma."
      end 8;;
    *"cancela a do deploy"*)
      step agenda
      id=$(said agenda '{}' | grep -o 'deploy de hoje[^\\]*agenda:[a-z0-9]*' | grep -o 'agenda:[a-z0-9]*' | head -1)
      step cancelar_agendada
      mcp cancelar_agendada '{"id":"'"$id"'","ordem":"cancela a do deploy"}'
      say "Cancelei a conferência do deploy de hoje."
      end 8;;
    *"me lembra"*)
      # A agenda: o lembrete daqui a uma hora (o demo roda no fuso 0).
      h=$(date -u -d '+1 hour' +%H:%M)
      step agendar
      mcp agendar '{"tipo":"lembrete","nome":"conferir a versão no ar","texto":"conferir a versão no ar","hora":"'"$h"'","ordem":"me lembra de conferir a versão no ar"}'
      say "Combinado: às $h eu te lembro de conferir a versão no ar."
      end 9;;
    *"toda segunda"*)
      step agendar
      mcp agendar '{"tipo":"pesquisa","nome":"PRs parados","texto":"Os PRs do operador na acme/loja abertos há mais de 3 dias, com o CI e o review de cada um. É novidade haver algum.","dias":["seg"],"hora":"09:00","repos":["acme/loja"],"ordem":"toda segunda às 9h, os meus PRs abertos há mais de 3 dias"}'
      say "Agendei: toda segunda às 9h eu confiro os seus PRs abertos há mais de 3 dias, e só aviso se houver algum."
      end 9;;
    *"de 15 em 15"*)
      step agendar
      mcp agendar '{"tipo":"pesquisa","nome":"deploy de hoje","texto":"A versão no ar da loja subiu da 1.4.2 para a 1.5.0? É novidade a 1.5.0 no ar.","cada_min":15,"ate_achar":true,"repos":["acme/loja"],"ordem":"de 15 em 15 minutos, confere a versão no ar e me chama quando subir"}'
      say "Agendei: de 15 em 15 minutos eu confiro a versão no ar e te chamo quando a 1.5.0 subir. Acaba sozinho quando subir, ou no fim do dia."
      end 9;;
    *"foi mergeado"*)
      step agendar
      mcp agendar '{"tipo":"pesquisa","nome":"merge do #91","texto":"O acme/loja#91 foi mergeado? É novidade o merge.","cada_min":30,"ate_achar":true,"repos":["acme/loja"],"ordem":"confere se o acme/loja#91 foi mergeado"}'
      say "Agendei: de 30 em 30 minutos eu confiro o acme/loja#91 e te chamo quando ele for mergeado."
      end 9;;
    *"/fundo"*rcb*|*rcb*"/fundo"*)
      step aprofundar
      mcp aprofundar '{"pergunta":"Contexto: a remoção de 09/12 entrou pelo acme/loja#58. Pergunta: ela está na rcb?","titulo":"A remoção de 09/12 está na rcb?","repos":["acme/loja"]}'
      say "Comecei a pesquisa; ela aparece aqui embaixo enquanto roda."
      end 12;;
    *"/fundo"*)
      step aprofundar
      mcp aprofundar '{"pergunta":"Contexto: o lote de hoje gravou pedidos duplicados na tabela_pedidos. Pergunta: por que a importação em lote duplica pedido e o webhook não?","titulo":"Por que a importação em lote duplica pedido e o webhook não?","repos":["acme/loja"]}'
      say "Comecei a pesquisa; ela aparece no painel, e o resultado chega na próxima mensagem desta frente."
      end 12;;
    *"só a Ana"*)
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","canal_nome":"loja-suporte","rotulo":"conversa","texto":"A importação em lote parou de duplicar pedido.\nO acme/loja#31 entrou ontem à noite.\nConfira os seus lotes de hoje antes de reenviar.\nA segunda via do relatório sai amanhã, detalhes em https://itens.example.test/c/90 e com @ana.","motivo":"a Ana pediu o aviso dos lotes"}'
      say "Propus o aviso abaixo no canal; nada sai sem a sua decisão."
      end 30;;
    *"todo mundo"*)
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","canal_nome":"loja-suporte","rotulo":"conversa","texto":"A importação em lote parou de duplicar pedido.\nO acme/loja#31 entrou ontem à noite.\nConfira os seus lotes de hoje antes de reenviar.\n<!channel> a segunda via do relatório sai amanhã, detalhes em https://itens.example.test/c/90 e com @ana.","motivo":"o time todo precisa saber antes de reenviar"}'
      say "Propus o aviso abaixo no canal; nada sai sem a sua decisão."
      end 30;;
    *fio*|*Slack*|*slack*)
      reads mcp__claude_ai_Slack__slack_read_thread
      step entity
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","fio":"1765800000.000100","canal_nome":"loja-suporte","fio_inicio":"Alguém viu pedido duplicado de novo hoje?","texto":"A duplicação voltou pela *importação em lote*, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar.","motivo":"o time perguntou no fio se era o mesmo erro"}'
      say "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem a sua decisão."
      end 42;;
    *mergeia*)
      step propor_merge
      mcp propor_merge '{"pr":"acme/loja#32","ordem":"mergeia o acme/loja#32","motivo":"o operador mandou mergear; o CI está verde"}'
      say "Propus o merge do acme/loja#32 no head de agora; digite acme/loja#32 no cartão para aprovar."
      end 12;;
    *lembra*)
      # «O que você lembra sobre…»: a memória de verdade (o turno guarda o que ela trouxe) e os fatos
      # com o selo, um por linha.
      step entity
      mcp entity '{"entidade":"pr:215"}'
      say "Do acme/fretes#215 eu lembro:\n\n- **10/12** · mergeado ✓ · «Tabela de CEP de dezembro» (acme/fretes#215)\n- **15/12** · o CI ficou vermelho depois do merge da main, no teste de prazo (sem selo: veio do CI)"
      end 14;;
    *"investiga na loja"*)
      # A análise na pasta: o cérebro abre uma na loja, com as palavras do operador, espera a resposta
      # dela e responde ele mesmo.
      # A memória do demo fala do webhook: o caso sai das palavras do operador.
      case "$line" in *"o webhook repete"*) subj="webhook repetido";; *) subj="importação lenta";; esac
      out '{"type":"assistant","message":{"id":"m'$n'a","usage":{},"content":[{"type":"tool_use","name":"mcp__leme__abrir_analise","input":{"repositorio":"acme/loja"}}]}}'
      r=$(said abrir_analise '{"repositorio":"acme/loja","assunto":"'"$subj"'","briefing":"Entender o caso na loja: leia o código e rode os testes, sem mudar nada.","ordem":"investiga na loja"}')
      # «e confere de novo»: o seguimento na mesma análise, que abre a caixa viva outra vez.
      case "$line" in *"confere de novo"*)
        sid=$(printf '%s' "$r" | grep -o 'análise s[0-9a-f]*' | head -1 | cut -d' ' -f2)
        mcp seguir_analise '{"analise":"'"$sid"'","mensagem":"Confira de novo o que ficou sem medir.","ordem":"investiga na loja"}';;
      esac
      case "$subj" in
        webhook*) say "O webhook repete porque a dedup confere a chave fora da transação: o reenvio chega antes da gravação terminar. O teste do webhook passa; não deu para medir o tempo de reenvio do provedor.";;
        *) say "A importação está lenta porque confere a chave pedido a pedido: no lote de exemplo são 500 consultas. O teste da importação passa; não deu para medir com o banco de verdade.";;
      esac
      end 30;;
    *"consulta genérica"*)
      # O turno difícil: pensa a fundo (o núcleo pede o modelo forte, e o `pensar_fundo` de verdade
      # espera a troca), lê o esquema e responde com a consulta, como o leme.
      step pensar_fundo
      read -r a; ctl "$a"; read -r b; ctl "$b"
      mcp pensar_fundo '{"motivo":"a consulta segue as regras do repositório"}'
      step recall
      say "Aqui está a consulta genérica dos pedidos repetidos por chave no período, com o esquema e os parâmetros do painel:\n\n\`\`\`sql\n-- consulta genérica: pedidos repetidos por chave\nSELECT p.chave AS chave, COUNT(p.id) AS vezes\nFROM loja.tabela_pedidos p\nWHERE p.criado_em >= :inicio AND p.criado_em < :fim\nGROUP BY p.chave\nHAVING COUNT(p.id) > 1\n\`\`\`"
      end 240;;
    *card*)
      step recall
      reads mcp__cartoes__ler_card
      step propor_card
      mcp propor_card '{"quadro":"acme-loja","rotulo":"quadro","alternativa":"acme-dados","texto":"Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.","motivo":"os dois cards da dedup do webhook foram para acme-loja, e a correção é da mesma tabela; a alternativa era acme-dados, que recebe os de relatório"}'
      say "Propus o card abaixo no quadro acme-loja; nada é criado sem a sua decisão."
      end 18;;
    *trabalho*)
      case "$line" in
        *"diz ao trabalho"*)
          # Dizer pela conversa principal: o id vem da lista de tarefas, e o texto é o do operador.
          step tarefa
          id=$(said tarefa '{}' | grep -o 'trabalho:[a-z0-9]*' | head -1)
          step dizer_ao_trabalho
          mcp dizer_ao_trabalho '{"id":"'"$id"'","texto":"só o backend"}'
          say "Deixei para o trabalho das settings: vai na próxima pausa dele.";;
        *settings*)
          step comecar_trabalho
          mcp comecar_trabalho '{"repo":"acme/loja","nome":"settings: backend e tela","briefing":"Mude as settings da loja: o backend e a tela de configurações, com testes, e abra o PR.","ordem":"começa um trabalho","motivo":"o operador pediu"}'
          say "Comecei as settings na acme/loja; o plano e o que ele muda aparecem aqui embaixo.";;
        *"para o trabalho"*)
          # Parar pela conversa: o id vem da lista de tarefas, e a ordem é a do operador.
          step tarefa
          id=$(said tarefa '{}' | grep -o 'trabalho:[a-z0-9]*' | head -1)
          step parar_tarefa
          mcp parar_tarefa '{"id":"'"$id"'","ordem":"para o trabalho"}'
          say "Parei o trabalho de listar a raiz; ele fica parado no painel.";;
        *contar*)
          step comecar_trabalho
          mcp comecar_trabalho '{"repo":"acme/loja","nome":"contar os arquivos","briefing":"Conte os arquivos da raiz da loja, sem mudar nada.","ordem":"começa um trabalho","motivo":"o operador pediu"}'
          say "Comecei a contar os arquivos na acme/loja; o resultado chega no painel quando terminar.";;
        *conferir*)
          step comecar_trabalho
          mcp comecar_trabalho '{"repo":"acme/loja","nome":"conferir a raiz","briefing":"Confira as pastas da raiz da loja, sem mudar nada; se precisar de uma decisão, pergunte.","ordem":"começa um trabalho","motivo":"o operador pediu"}'
          say "Comecei a conferir a raiz da acme/loja; se ele precisar de você, a pergunta aparece no painel.";;
        *sugira*)
          # A ideia é do leme: uma frase de oferta, sem cartão; o «pode» do operador a começa.
          say "A importação em lote grava antes de conferir a chave, a mesma causa do webhook. Se for para corrigir já, abro um trabalho na acme/loja que confere a chave e abre o PR.";;
        *importação*|*importacao*)
          step comecar_trabalho
          mcp comecar_trabalho '{"repo":"acme/loja","nome":"importação confere a chave","briefing":"Corrija a importação em lote para conferir a chave antes de gravar, com teste do lote com chave repetida, e abra o PR.","ordem":"começa um trabalho","motivo":"o operador pediu"}'
          say "Comecei a corrigir a importação na acme/loja; o plano e o que ele muda aparecem aqui embaixo.";;
        *)
          step comecar_trabalho
          mcp comecar_trabalho '{"repo":"acme/loja","nome":"listar a raiz","briefing":"Liste os arquivos da raiz da loja, sem mudar nada.","ordem":"começa um trabalho","motivo":"o operador pediu"}'
          say "Comecei a listar a raiz da acme/loja; ele aparece no painel.";;
      esac
      end 20;;
    *)
      step entity
      mcp entity '{"entidade":"tabela:tabela_pedidos"}'
      step recall
      mcp recall '{"texto":"pedidos duplicados importação em lote"}'
      step recall
      say "Voltou, mas **não pelo mesmo motivo**: a dedup da acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.\n\n### Onde está\n\n| PR | o quê | estado |\n|:-|:-|:-|\n| acme/loja#12 | dedup do webhook | mergeado ✓ |\n| acme/loja#31 | dedup da importação | aberto |\n\n### O que falta\n\n- [x] o webhook confere a chave desde 18/11\n- [ ] a importação grava antes de conferir (\`src/importacao.rs:40-58\`)\n\n\`\`\`rust\nif existe(&chave)? { return Ok(()); }\n\`\`\`\n\n> A correção é conferir a chave na mesma transação do lote.\n\nMais no [desenho da importação](https://example.com/loja/importacao)."
      end 31;;
  esac
done
"###;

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
    // Um repositório de mentira, para o agente subir numa pasta do `repos.toml`: um git de verdade,
    // numa branch de trabalho, para o painel mostrar o que o trabalho muda e o PR da branch.
    // Dois núcleos abrindo a mesma pasta disputam o `git init`: sem a loja, o demo segue.
    if let Err(e) = loja(&dir.join("loja")) {
        eprintln!("leme: {e}");
    }
    std::fs::write(
        conf.join("repos.toml"),
        format!("\"acme/loja\" = {}\n", toml_str(&dir.join("loja"))),
    )?;
    for (name, card) in CARDS {
        std::fs::write(data.join("cards").join(format!("{name}.md")), card)?;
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

/// A loja do demo: três arquivos num commit, na branch `feat/importacao`. Uma vez por pasta.
fn loja(dir: &Path) -> Res<()> {
    if dir.join(".git").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::create_dir_all(dir.join("docs"))?;
    std::fs::write(dir.join("README.md"), "# loja\n")?;
    std::fs::write(
        dir.join("src/importacao.rs"),
        "fn importar(lote: &[Pedido]) {\n    for p in lote {\n        gravar(p);\n        conferir(p);\n    }\n}\n",
    )?;
    std::fs::write(
        dir.join("src/webhook.rs"),
        "fn receber(p: Pedido) {\n    if existe(&p.chave) { return; }\n    gravar(&p);\n}\n",
    )?;
    for args in [
        &["init", "-q", "-b", "feat/importacao"][..],
        &["add", "."],
        &["commit", "-qm", "loja"],
    ] {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=demo",
                "-c",
                "user.email=demo@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()?
            .status
            .success();
        if !ok {
            return Err(format!("o git da loja do demo falhou em {args:?}").into());
        }
    }
    Ok(())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Os fatos do demo: o id, o tipo, o texto, há quantos dias, a origem, a fonte e as chaves.
type Seed = (
    i64,
    &'static str,
    &'static str,
    i64,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const FACTS: &[Seed] = &[
    (
        1,
        "correção",
        "PR acme/loja#12 «Dedup do webhook» mergeada em 18/11 (5e1f0c2)",
        28,
        "gh",
        "https://github.com/acme/loja/pull/12",
        &["pr:acme/loja#12", "tabela:tabela_pedidos"],
    ),
    (
        2,
        "decisão",
        "A confirmação do pedido sai pela fila de e-mails no lote antigo, de 500 por vez.",
        62,
        "operador",
        "history.jsonl:4120",
        &["tabela:tabela_pedidos"],
    ),
    (
        3,
        "causa",
        "A importação em lote grava o pedido antes de conferir a chave.",
        6,
        "sessão",
        "projects/loja/a1.jsonl:40-58",
        &["tabela:tabela_pedidos"],
    ),
    (
        4,
        "correção",
        "PR acme/fretes#215 «Tabela de CEP de dezembro» mergeada em 10/12 (9a1c3e7)",
        6,
        "gh",
        "https://github.com/acme/fretes/pull/215",
        &["pr:acme/fretes#215", "tabela:tabela_fretes"],
    ),
    (
        5,
        "estado",
        "O CI do acme/fretes#215 ficou vermelho depois do merge da main, no teste de prazo.",
        1,
        "gh",
        "https://github.com/acme/fretes/actions/runs/7281",
        &["pr:acme/fretes#215"],
    ),
    (
        6,
        "estado",
        "A cotação de frete lê a tabela_fretes de novembro.",
        40,
        "sessão",
        "projects/fretes/b2.jsonl:12",
        &["tabela:tabela_fretes"],
    ),
];

/// Os trechos do demo: o id, há quantos dias, a origem, a pasta e o texto.
const ROUNDS: &[(&str, i64, &str, &str, &str)] = &[
    (
        "demo-1",
        6,
        "sessão",
        "/src/loja",
        "O lote de hoje gravou pedidos duplicados na tabela_pedidos: a importação em lote grava antes de conferir a chave.",
    ),
    (
        "demo-2",
        28,
        "operador",
        "/src/loja",
        "a dedup da https://github.com/acme/loja/pull/12 entrou? o webhook ainda duplica pedido?",
    ),
    (
        "demo-3",
        62,
        "sessão",
        "/src/loja",
        "A confirmação do pedido vai pela fila de e-mails, no lote antigo de 500 por vez; o lote novo fica para depois.",
    ),
    (
        "demo-4",
        6,
        "sessão",
        "/src/fretes",
        "A tabela de CEP de dezembro entrou pela https://github.com/acme/fretes/pull/215; o teste de prazo quebrou depois do merge da main.",
    ),
];

/// A memória do demo: fatos (um que já não vale, no histórico), trechos e as chaves deles, para a
/// tela de memória e o «lembrou N». Os ids são fixos: o demo reaberto não repete nada.
fn memory(cfg: &Config) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let now = time::now_ms();
    let ago = |d: i64| now - d * time::DAY_MS;
    let tx = db::write(&c)?;
    for (id, kind, text, days, origin, src, keys) in FACTS {
        let f = db::Fact {
            id: *id,
            kind: (*kind).into(),
            text: (*text).into(),
            valid_from: ago(*days),
            recorded_at: ago(*days),
            origin: (*origin).into(),
            source_ref: Some((*src).into()),
            source_hash: None,
        };
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        db::insert_fact(&tx, &f, &keys, &cfg.extractor)?;
    }
    for (id, days, origin, project, text) in ROUNDS {
        let r = db::Round {
            id: (*id).into(),
            at: ago(*days),
            ws: String::new(),
            origin,
            session: "demo".into(),
            project: (*project).into(),
            src: format!("projects/demo/{id}.jsonl:1"),
            text: (*text).into(),
        };
        db::insert(&tx, &r, &cfg.extractor.extract(text), &cfg.extractor)?;
    }
    let marked = tx
        .prepare("SELECT 1 FROM invalid WHERE kind = 'fato' AND id = '6'")?
        .exists([])?;
    if !marked {
        db::invalidate(&tx, "fato", "6", ago(3), false)?;
    }
    tx.commit()?;
    Ok(())
}

/// O resumo de um merge que chega logo depois de abrir, para a linha de evento aparecer; uma vez por pasta, como
/// um merge de verdade, para o demo reaberto não ver o mesmo merge de novo. Com `LEME_DEMO_PRS`, no
/// lugar do merge, o que mudou nos PRs abertos (`prs_later`); com `LEME_DEMO_RESUMO`, o resumo do dia
/// de quem abre o leme fechado desde ontem.
pub fn events_later(cfg: &Config) {
    if let Err(e) = memory(cfg) {
        eprintln!("leme serve: a memória do demo falhou: {e}");
    }
    if std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio")
        && let Some(demo) = std::env::var_os("LEME_CLAUDE")
            .map(std::path::PathBuf::from)
            .and_then(|c| c.parent().map(Path::to_path_buf))
        && let Err(e) = full_day(cfg, &demo, true)
    {
        eprintln!("leme serve: o dia cheio do demo falhou: {e}");
    }
    let db = cfg.db_path();
    let day = std::env::var_os("LEME_DEMO_RESUMO").is_some();
    // No dia cheio, o painel também tem o que espera o operador: 2 PRs dele e 30 reviews pedidos.
    let full = std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio");
    let prs = (day || full || std::env::var_os("LEME_DEMO_PRS").is_some()).then(|| cfg.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        if let Some(cfg) = prs {
            if let Err(e) = prs_later(&cfg, day) {
                eprintln!("leme serve: os PRs do demo falharam: {e}");
            }
            return;
        }
        let add = || -> Res<()> {
            let c = db::open(&db)?;
            let tx = db::write(&c)?;
            let id = db::next_id(&tx, "event")?;
            tx.execute(
                "INSERT INTO event(id, at, kind, ref, payload) SELECT ?1, ?2, 'resumo', 'acme/loja#31', ?3
                 WHERE NOT EXISTS (SELECT 1 FROM event WHERE ref = 'acme/loja#31')",
                rusqlite::params![
                    id,
                    time::now_ms(),
                    json!({"linha": "desde ontem às 19:07: 1 PR mergeado (acme/loja#31)", "itens": [], "cobre": []})
                        .to_string()
                ],
            )?;
            tx.commit()?;
            Ok(())
        };
        if let Err(e) = add() {
            eprintln!("leme serve: o evento do demo falhou: {e}");
        }
    });
}

/// O vigia de verdade, em duas passadas, com um `gh` de mentira: a primeira grava o estado dos PRs
/// abertos, a segunda vê dois CIs vermelhos e um review pedido, e a conversa ganha a linha deles.
/// Com `day`, a segunda é a da abertura do dia: a anterior foi ontem às 19:07, dois PRs entraram
/// desde então, e a conversa ganha o resumo. Uma vez por pasta.
fn prs_later(cfg: &Config, day: bool) -> Res<()> {
    let c = db::open(&cfg.db_path())?;
    let seen: i64 = c.query_row(
        "SELECT count(*) FROM event WHERE kind = 'github'",
        [],
        |r| r.get(0),
    )?;
    if seen > 0 {
        return Ok(());
    }
    let now = time::now_ms();
    let at = time::minute(now - 2 * 3_600_000, 0).replace(' ', "T") + ":00Z";
    let merged: Vec<(i64, &str)> = if day {
        vec![
            (28, "Tira a rota antiga de cupons"),
            (29, "Log do lote por pedido"),
        ]
    } else {
        Vec::new()
    };
    let nodes: Vec<serde_json::Value> = merged
        .iter()
        .map(|(n, _)| {
            json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
                   "mergedAt": at, "repository": {"nameWithOwner": "acme/loja"}})
        })
        .collect();
    let view = |n: &str| {
        let (n, title) = merged.iter().find(|m| m.0.to_string() == n)?;
        Some(
            json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"),
                   "title": title, "body": "", "files": [], "mergedAt": at,
                   "mergeCommit": {"oid": format!("{n}0c0ffee")}})
            .to_string(),
        )
    };
    let pr = |n: i64, title: &str, ci: &str| {
        json!({"number": n, "url": format!("https://github.com/acme/loja/pull/{n}"), "title": title,
               "mergeable": "MERGEABLE", "repository": {"nameWithOwner": "acme/loja"},
               "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": ci}}}]},
               "latestReviews": {"nodes": []}})
    };
    let world = |mine: serde_json::Value,
                 asked: serde_json::Value,
                 merged: &[serde_json::Value]| {
        json!({"data": {"viewer": {"login": "eu"}, "mine": {"nodes": mine}, "asked": {"nodes": asked},
               "merged": {"pageInfo": {"hasNextPage": false}, "nodes": merged}}})
        .to_string()
    };
    let (lote, cep) = ("Dedup da importação em lote", "Prazo de entrega por CEP");
    let calm = world(
        json!([pr(31, lote, "SUCCESS"), pr(33, cep, "PENDING")]),
        json!([]),
        &[],
    );
    crate::watch::pass(cfg, |_| Some(calm.clone()))?;
    if day {
        // O leme ficou fechado desde ontem às 19:07.
        let yesterday = time::day_start(now, cfg.tz_hours) - time::DAY_MS + (19 * 60 + 7) * 60_000;
        db::set_cursor(&c, crate::watch::PRS, yesterday as u64, 0)?;
    }
    // Com `LEME_DEMO_PRS=muitos` (e no dia cheio), 30 reviews pedidos em vez de 1, o mais novo primeiro.
    let many = std::env::var("LEME_DEMO_PRS").as_deref() == Ok("muitos")
        || std::env::var("LEME_DEMO_DIA").as_deref() == Ok("cheio");
    let asked = if many {
        let reviews: Vec<serde_json::Value> = (0..30)
            .map(|i| {
                let mut p = pr(
                    100 + i,
                    &format!("Ajuste {} das entregas", i + 1),
                    "SUCCESS",
                );
                p["updatedAt"] = format!("2026-12-{:02}T10:00:00Z", 30 - i).into();
                p
            })
            .collect();
        json!(reviews)
    } else {
        json!([pr(40, "Frete grátis por região", "SUCCESS")])
    };
    let news = world(
        json!([pr(31, lote, "FAILURE"), pr(33, cep, "FAILURE")]),
        asked,
        &nodes,
    );
    crate::watch::pass(cfg, |a| match a[0] {
        "api" => Some(news.clone()),
        _ => view(a[2]),
    })?;
    // Com `LEME_DEMO_PRS=zera`, o teste resolve tudo quando quiser, criando `data/vigia-zera`: a
    // terceira passada não acha PR nenhum esperando.
    if std::env::var("LEME_DEMO_PRS").as_deref() == Ok("zera") {
        let flag = cfg.data_dir.join("vigia-zera");
        while !flag.exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let empty = world(json!([]), json!([]), &[]);
        crate::watch::pass(cfg, |_| Some(empty.clone()))?;
    }
    Ok(())
}

/// Um trabalho do dia cheio: o id no CLI, a frente, o repositório, o título, o que ele faz agora, o
/// passo do plano em que está, os PRs dele (número, título, estado) e os arquivos que mudou.
type Job = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    usize,
    &'static [(&'static str, &'static str, &'static str)],
    &'static [(&'static str, u32, u32)],
);

const PLAN: &str = "Plano:\n- Entender o problema\n- Corrigir\n- Testar\n- Abrir o PR";

const RUNNING: &[Job] = &[
    (
        "c0ffee01",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#212",
        "Leio o log do teste que falhou.",
        1,
        &[(
            "acme/fretes#212",
            "Prazo por região no checkout",
            "CI vermelho",
        )],
        &[("spec/prazo_spec.rb", 4, 2)],
    ),
    (
        "c0ffee02",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#214",
        "Corrijo o arredondamento do prazo.",
        2,
        &[(
            "acme/fretes#214",
            "Arredondar o prazo para dias úteis",
            "CI vermelho",
        )],
        &[("app/prazo.rb", 9, 3)],
    ),
    (
        "c0ffee03",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#215",
        "Rodo o teste de prazo de novo.",
        1,
        &[(
            "acme/fretes#215",
            "Tabela de CEP de dezembro",
            "CI vermelho",
        )],
        &[],
    ),
    (
        "c0ffee04",
        "fretes",
        "acme/fretes",
        "CI vermelho no acme/fretes#217",
        "Rodo a suíte inteira.",
        3,
        &[("acme/fretes#217", "Frete grátis por região", "CI vermelho")],
        &[("spec/fixtures/frete.yml", 12, 12)],
    ),
    (
        "c0ffee05",
        "pedidos",
        "acme/loja",
        "Importação em lote sem pedido duplicado",
        "Escrevo o teste do lote com chave repetida.",
        2,
        &[("acme/loja#91", "Importação confere a chave", "aberto")],
        &[("src/importacao.rs", 18, 6), ("tests/importacao.rs", 42, 0)],
    ),
    (
        "c0ffee06",
        "pedidos",
        "acme/loja",
        "Revisão do acme/loja#88",
        "Leio o diff: 9 arquivos.",
        0,
        &[("acme/loja#88", "Carrinho guarda o CEP", "em revisão")],
        &[],
    ),
    (
        "c0ffee07",
        "pedidos",
        "acme/admin",
        "Filtro de pedidos por status no admin",
        "Ajusto a consulta do filtro.",
        2,
        &[("acme/admin#35", "Filtro por status", "aberto")],
        &[("app/filtros.rb", 21, 4), ("app/views/pedidos.erb", 6, 1)],
    ),
    (
        "c0ffee08",
        "pedidos",
        "acme/loja",
        "Cupom com validade no fuso certo",
        "Rodo os testes do cupom.",
        3,
        &[(
            "acme/loja#89",
            "Pedido dividido mantém a nota",
            "em revisão",
        )],
        &[("src/cupom.rs", 7, 2)],
    ),
    (
        "c0ffee09",
        "geral",
        "acme/loja",
        "Subir o Ruby para 3.4",
        "Corrijo 3 avisos de depreciação.",
        1,
        &[("acme/loja#92", "Ruby 3.4", "aberto")],
        &[
            ("Gemfile.lock", 64, 58),
            (".ruby-version", 1, 1),
            ("Gemfile", 2, 2),
            ("app/busca.rb", 6, 6),
            ("app/frete.rb", 3, 3),
            ("config/puma.rb", 2, 1),
            ("Dockerfile", 1, 1),
        ],
    ),
    (
        "c0ffee0a",
        "geral",
        "acme/admin",
        "Logs da importação sem dado pessoal",
        "Procuro onde o log grava o e-mail.",
        0,
        &[("acme/admin#34", "Busca por CPF mascarado", "em revisão")],
        &[],
    ),
    (
        "c0ffee0b",
        "fretes",
        "acme/fretes",
        "Cache da cotação por CEP",
        "Meço a cotação antes do cache.",
        2,
        &[
            ("acme/fretes#216", "Log da cotação com o CEP", "em revisão"),
            ("acme/fretes#213", "Timeout da transportadora", "em revisão"),
        ],
        &[("app/cotacao.rb", 30, 5)],
    ),
    (
        "c0ffee0c",
        "geral",
        "acme/loja",
        "Revisão do acme/loja#90",
        "Escrevo a revisão.",
        3,
        &[
            ("acme/loja#90", "Mensagem de erro do cupom", "em revisão"),
            ("acme/loja#87", "Imagem do produto em WebP", "em revisão"),
        ],
        &[],
    ),
];

/// O trabalho que para numa pergunta, com as opções.
const ASKING: (&str, &str) = (
    "c0ffee03",
    "O teste de prazo falha porque a tabela de CEP de dezembro mudou. Atualizo a fixture do teste ou corrijo o cálculo do prazo?\n- Atualizar a fixture\n- Corrigir o cálculo",
);

/// As tarefas que terminaram hoje: o id, o tipo, a frente, o título, o resumo, há quantos minutos e
/// os PRs mergeados.
type Ended = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
    &'static [&'static str],
);

const ENDED: &[Ended] = &[
    (
        "trabalho:d1",
        "trabalho",
        "pedidos",
        "Paginação da lista de pedidos",
        "acme/loja#84 mergeado; os testes passaram.",
        200,
        &[
            "acme/loja#60 Paginação da lista de pedidos",
            "acme/loja#63 Dependências da loja",
            "acme/loja#66 Teste do checkout estável",
        ],
    ),
    (
        "trabalho:d2",
        "trabalho",
        "fretes",
        "Reajuste das tabelas de frete de dezembro",
        "acme/fretes#209 mergeado e no ar desde 14:10.",
        180,
        &[
            "acme/fretes#190 Remover a cotação antiga",
            "acme/fretes#193 Prazo por região",
            "acme/fretes#196 Índice da tabela de CEP",
        ],
    ),
    (
        "trabalho:d3",
        "trabalho",
        "geral",
        "Remover a cotação antiga",
        "acme/loja#41 mergeado; nada mais chama a rota.",
        160,
        &[
            "acme/admin#22 Exportar pedidos em CSV",
            "acme/admin#25 Reajuste de dezembro",
            "acme/admin#28 Texto do e-mail de envio",
        ],
    ),
    (
        "trabalho:d4",
        "trabalho",
        "pedidos",
        "Exportar pedidos em CSV",
        "acme/admin#33 mergeado.",
        140,
        &[
            "acme/fretes#199 Rota antiga do relatório",
            "acme/loja#69 Validade do cupom no admin",
            "acme/admin#31 Cache do catálogo",
        ],
    ),
    (
        "trabalho:d5",
        "trabalho",
        "geral",
        "Atualizar as dependências da loja",
        "acme/loja#86 mergeado; 14 pacotes.",
        120,
        &[
            "acme/fretes#202 Botão de reenviar nota",
            "acme/loja#72 Ordem dos fretes na tela",
        ],
    ),
    (
        "trabalho:d6",
        "trabalho",
        "fretes",
        "Prazo de entrega por região",
        "acme/fretes#205 mergeado.",
        100,
        &[
            "acme/admin#36 Aviso de estoque baixo",
            "acme/fretes#205 Fuso do relatório diário",
        ],
    ),
    (
        "pesquisa:q3",
        "pesquisa",
        "fretes",
        "Por que a cotação passa de 3 s?",
        "A consulta de CEP não usa índice; o cache resolve (trabalho rodando).",
        90,
        &[],
    ),
    (
        "pesquisa:q4",
        "pesquisa",
        "geral",
        "A fila de e-mails atrasou hoje?",
        "Não: o maior atraso foi de 40 s, às 09:12.",
        80,
        &[],
    ),
    (
        "pesquisa:q5",
        "pesquisa",
        "pedidos",
        "Quem ainda usa a rota antiga de pedidos?",
        "Só o relatório semanal; o acme/admin#31 troca.",
        70,
        &[],
    ),
    (
        "card:k1",
        "card",
        "fretes",
        "Card: cotação lenta acima de 3 s",
        "card criado e conferido: Fretes › Backlog",
        60,
        &[],
    ),
    (
        "card:k2",
        "card",
        "pedidos",
        "Card: nota fiscal some no pedido dividido",
        "card criado e conferido: Pedidos › Backlog",
        50,
        &[],
    ),
    (
        "mensagem:s1",
        "mensagem",
        "pedidos",
        "Mensagem no #pedidos-ops",
        "enviado e conferido em #pedidos-ops",
        40,
        &[],
    ),
];

/// O dia cheio (`LEME_DEMO_DIA=cheio`): 12 trabalhos rodando (um pede você), 2 pesquisas rodando, 12
/// tarefas terminadas hoje, uma que falhou e uma parada, 30 PRs, e a conversa de antes: 4 fins e o
/// pedido que subiu 4 trabalhos. Tudo pelos caminhos de verdade: os arquivos das tarefas, o `claude
/// agents` do demo com os transcripts, os eventos do banco e a `tela.jsonl`. Uma vez por pasta;
/// `spawn` sobe as duas pesquisas como processos (`leme pesquisa`), que param com o núcleo.
pub fn full_day(cfg: &Config, demo: &Path, spawn: bool) -> Res<()> {
    let marker = cfg.data_dir.join("dia-cheio");
    if marker.exists() {
        return Ok(());
    }
    let (bg, now) = (demo.join("bg"), time::now_ms());
    std::fs::create_dir_all(&bg)?;
    std::fs::create_dir_all(tasks::dir(cfg))?;
    let today = time::day_start(now, cfg.tz_hours);
    let ago = |mins: i64| (now - mins * 60_000).max(today + 60_000);
    let c = db::open(&cfg.db_path())?;
    let pr = |name: &str, title: &str, state: &str| tasks::Pr {
        name: name.into(),
        title: title.into(),
        state: state.into(),
    };

    for (id, kind, ws, title, summary, mins, prs) in ENDED {
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        (t.id, t.kind, t.title, t.ws) = (
            id.to_string(),
            kind.to_string(),
            title.to_string(),
            Some(ws.to_string()),
        );
        t.state = "pronto".into();
        t.place = "acme/loja".into();
        t.started_at = ago(mins + 12);
        t.ended_at = Some(ago(*mins));
        t.summary = Some(summary.to_string());
        t.text = Some(format!("## Resposta direta\n\n{summary}"));
        t.cost = Some(0.05);
        t.prs = prs
            .iter()
            .filter_map(|p| p.split_once(' '))
            .map(|(n, title)| pr(n, title, "mergeado"))
            .collect();
        if *kind == "pesquisa" {
            for (label, kind) in [
                ("src/cotacao.rb", "arquivo"),
                ("acme/fretes#209", "pr"),
                ("histórico", "historico"),
            ] {
                t.sources.push(tasks::Source {
                    label: label.into(),
                    kind: kind.into(),
                    note: None,
                });
            }
        }
        tasks::save(&tasks::path(cfg, id), &s)?;
        tasks::record_end(cfg, &c, &s)?;
    }
    for (id, state, title, summary) in [
        (
            "trabalho:f1",
            "falhou",
            "Testes de carga do checkout",
            "O ambiente de carga não respondeu; parou sem mexer em nada.",
        ),
        (
            "trabalho:x1",
            "parado",
            "Refatorar a busca",
            "parou a seu pedido",
        ),
    ] {
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        (t.id, t.kind, t.title, t.state) =
            (id.into(), "trabalho".into(), title.into(), state.into());
        (t.ws, t.place) = (Some("geral".into()), "acme/loja".into());
        (t.started_at, t.ended_at) = (ago(300), Some(ago(290)));
        t.summary = Some(summary.into());
        tasks::save(&tasks::path(cfg, id), &s)?;
        tasks::record_end(cfg, &c, &s)?;
    }

    // `LEME_DEMO_PEDEM=N`: N trabalhos pedem você (o de sempre e mais N-1), para ver a doca com várias perguntas.
    let mut more = std::env::var("LEME_DEMO_PEDEM")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .saturating_sub(1);
    for (i, (cli, ws, repo, title, doing, step, prs, files)) in RUNNING.iter().enumerate() {
        let asks = *cli == ASKING.0
            || (more > 0 && {
                more -= 1;
                true
            });
        let pasta = demo.join("repos").join(repo).display().to_string();
        let started = ago(25 + 4 * i as i64);
        std::fs::write(bg.join(format!("{cli}.nome")), title)?;
        std::fs::write(bg.join(format!("{cli}.pasta")), &pasta)?;
        std::fs::write(bg.join(format!("{cli}.inicio")), started.to_string())?;
        // O que ele disse: o plano e o passo de agora (ou a pergunta), no transcript do CLI.
        let session = format!("{cli}-0000-4000-8000-000000000000");
        let slug: String = pasta
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect();
        let folder = demo.join("claude/projects").join(slug);
        std::fs::create_dir_all(&folder)?;
        let mut said = vec![format!("{PLAN}\n\n{doing}")];
        if *step > 0 {
            said.push(format!("Passo {}: {doing}", step + 1));
        }
        if asks {
            said.push(ASKING.1.into());
            std::fs::write(bg.join(format!("{cli}.pergunta")), now.to_string())?;
        }
        let lines: String = said
            .iter()
            .map(|text| {
                json!({"type": "assistant", "timestamp": "2026-12-16T12:00:00Z", "sessionId": session,
                    "message": {"content": [{"type": "text", "text": text}]}})
                .to_string()
                    + "\n"
            })
            .collect();
        std::fs::write(folder.join(format!("{session}.jsonl")), lines)?;
        let mut s = tasks::Saved::default();
        let t = &mut s.task;
        t.id = format!("trabalho:w{:02}", i + 1);
        (t.kind, t.title, t.ws) = ("trabalho".into(), title.to_string(), Some(ws.to_string()));
        (t.state, t.place, t.started_at) = ("rodando".into(), repo.to_string(), started);
        t.progress = Some(doing.to_string());
        t.prs = prs.iter().map(|(n, title, st)| pr(n, title, st)).collect();
        t.files = files
            .iter()
            .map(|(f, add, del)| tasks::Changed {
                file: f.to_string(),
                add: *add,
                del: *del,
            })
            .collect();
        (s.cli, s.conversa, s.pasta) = (Some(cli.to_string()), Some(session), Some(pasta));
        s.repos = vec![repo.to_string()];
        s.pergunta = Some(title.to_string());
        tasks::save(&tasks::path(cfg, &s.task.id), &s)?;
        tasks::record_start(cfg, &c, &s, "comecei")?;
    }

    // As duas pesquisas rodando: processos de verdade, com o `claude` do demo lendo por minutos.
    for (ws, title) in [
        ("geral", "O pico de erro 500 das 11h veio do deploy?"),
        ("pedidos", "Quantos pedidos ficaram sem nota ontem?"),
    ] {
        if spawn {
            let turn = json!({"ws": ws, "nucleo": std::process::id()});
            crate::research::start(
                cfg,
                &format!("LONGA: {title}"),
                Some(title),
                &["acme/loja"],
                false,
                &turn,
            )?;
        } else {
            let mut s = tasks::Saved::default();
            let t = &mut s.task;
            t.id = tasks::new_id("pesquisa", now + i64::from(ws == "geral"));
            (t.kind, t.title, t.ws) = ("pesquisa".into(), title.into(), Some(ws.into()));
            (t.state, t.place, t.started_at) = ("rodando".into(), "acme/loja".into(), now);
            tasks::save(&tasks::path(cfg, &s.task.id), &s)?;
        }
    }

    // A conversa de antes: 4 fins, o pedido que subiu 4 trabalhos e os começos deles, como a tela os
    // gravou.
    let events = crate::chat::events_after(cfg, &c, 0)?;
    let event = |reference: &str| {
        events
            .iter()
            .find(|o| matches!(o, Out::Event { reference: r, .. } if r == reference))
            .cloned()
    };
    let mut screen: Vec<Out> = ["trabalho:d1", "trabalho:d3", "pesquisa:q4", "trabalho:d5"]
        .iter()
        .filter_map(|r| event(r))
        .collect();
    screen.push(Out::Mine {
        text: "corrige o CI vermelho dos PRs de frete abertos hoje".into(),
        images: vec![],
    });
    screen.push(Out::Route {
        ws: "fretes".into(),
        why: "pelo CI".into(),
        line: "→ fretes · pelo CI".into(),
        back: None,
    });
    let tools: Vec<String> = [
        "acme/fretes#212",
        "acme/fretes#214",
        "acme/fretes#215",
        "acme/fretes#217",
    ]
    .iter()
    .map(|p| format!("conferiu {p}"))
    .chain(std::iter::repeat_n("subiu um trabalho".to_string(), 4))
    .collect();
    screen.push(Out::Done {
        ws: "fretes".into(),
        tools,
        line: "conferiu 4 PRs · subiu 4 trabalhos · 2,1 s · US$ 0,031".into(),
        work: "conferiu 4 PRs · subiu 4 trabalhos".into(),
        secs: 2.1,
        cost: 0.031,
        deep: vec![],
        memory: vec![],
        interrupted: false,
        contaminated: false,
        error: None,
    });
    screen.push(Out::Text {
        ws: "fretes".into(),
        text: "Subi 4 trabalhos, um por PR com CI vermelho. Daqui eu só aviso o que terminar ou precisar de você; o resto fica no painel.".into(),
    });
    screen.extend((1..=4).filter_map(|i| event(&format!("trabalho:w{i:02}"))));
    let lines: String = screen
        .iter()
        .map(|o| serde_json::to_string(o).map(|l| l + "\n"))
        .collect::<Result<_, _>>()?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(cfg.data_dir.join(crate::chat::SCREEN))?;
    f.write_all(lines.as_bytes())?;
    std::fs::write(marker, "")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Chat;
    use crate::fronts::tests::config;

    /// O dia cheio chega ao painel como o uso de verdade o deixaria: 14 rodando, 12 prontas, uma que
    /// falhou e uma parada, 30 PRs; e a conversa de antes volta da `tela.jsonl`. Montar de novo não
    /// repete nada.
    #[test]
    fn the_full_day_reaches_the_panel_and_the_conversation() {
        let cfg = config("dia-cheio");
        cfg.ensure_data_dir().unwrap();
        let demo = cfg.data_dir.join("demo");
        full_day(&cfg, &demo, false).unwrap();
        full_day(&cfg, &demo, false).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.tasks().unwrap();
        let shown: Vec<tasks::Task> = rx
            .try_iter()
            .filter_map(|o| match o {
                Out::Task { task } => Some(task),
                _ => None,
            })
            .collect();
        let count = |state: &str| shown.iter().filter(|t| t.state == state).count();
        assert_eq!(
            (
                count("rodando"),
                count("pronto"),
                count("falhou"),
                count("parado")
            ),
            (14, 12, 1, 1)
        );
        assert_eq!(shown.iter().map(|t| t.prs.len()).sum::<usize>(), 30);
        // Trinta PRs diferentes: a tela junta os PRs pelo nome.
        let names: std::collections::HashSet<&str> = shown
            .iter()
            .flat_map(|t| &t.prs)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names.len(), 30);
        let red = shown
            .iter()
            .flat_map(|t| &t.prs)
            .filter(|p| p.state == "CI vermelho")
            .count();
        assert_eq!(red, 4);
        let screen = crate::chat::saved(&cfg.data_dir.join(crate::chat::SCREEN), 50);
        let kinds: Vec<&str> = screen
            .iter()
            .map(|o| match o {
                Out::Event { kind, .. } => kind.as_str(),
                Out::Mine { .. } => "mine",
                Out::Route { .. } => "route",
                Out::Done { .. } => "done",
                Out::Text { .. } => "text",
                _ => "outro",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "tarefa", "tarefa", "tarefa", "tarefa", "mine", "route", "done", "text",
                "trabalho", "trabalho", "trabalho", "trabalho"
            ]
        );
        // Os trabalhos dizem o que fazem pelo `claude agents`, com o transcript de cada um.
        let asking = std::fs::read_to_string(demo.join("bg/c0ffee03.pergunta")).unwrap();
        assert!(asking.parse::<i64>().is_ok());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
}
