//! `leme serve --demo <pasta>`: o núcleo de verdade com dados sintéticos e um `claude` de mentira
//! que responde sempre o mesmo, para os testes e os prints do app (`.claude/rules/app.md`). Nada sai
//! da pasta: a configuração, o banco e o `claude` ficam nela, e o vigia do gh não roda.
//!
//! O `claude` do demo fala o stream-json do real. Uma mensagem que fala de fio ou de Slack lê o fio e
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

const ENTITIES: &str = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\", \"tabela_fretes\"]\nestabilidade = 0.27\n";

/// As respostas prontas. `LEME` é o binário que montou o demo.
const CLAUDE: &str = r#"#!/bin/sh
# O claude do demo do leme: respostas prontas, no formato stream-json do real.
out() { printf '%s\n' "$1"; }
case "$*" in *".settings.json"*)
  # Um trabalhador: faz o papel do hook que libera a chamada e devolve o que o leitor confere.
  read -r line
  prev=""; for a in "$@"; do [ "$prev" = "--settings" ] && settings="$a"; prev="$a"; done
  rule=$(grep -o "portao '[^']*'" "$settings" | cut -d"'" -f2)
  echo 1 > "${rule%.json}.usado"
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
say() { out '{"type":"assistant","message":{"id":"m'$n't","usage":{},"content":[{"type":"text","text":"'"$1"'"}]}}'; }
end() { out '{"type":"result","is_error":false,"total_cost_usd":'$1',"usage":{"output_tokens":90}}'; }
mcp() { out '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"'$1'","arguments":'"$2"'}}' | "$LEME" mcp > /dev/null; }
while read -r line; do
  case "$line" in *control_request*) out '{"type":"result","is_error":true,"total_cost_usd":0,"usage":{}}'; continue;; esac
  n=$((n+1))
  case "$line" in
    *fio*|*Slack*|*slack*)
      step ler_slack
      mcp ler_slack '{"pedido":"o fio do time no canal C0LOJA42"}'
      step entity
      step propor_envio
      mcp propor_envio '{"canal":"C0LOJA42","fio":"1765800000.000100","texto":"A duplicação voltou pela *importação em lote*, não pelo webhook.\nCorreção no PR acme/loja#31; aviso aqui quando entrar.","motivo":"o time perguntou no fio se era o mesmo erro"}'
      say "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem a sua decisão."
      end 0.042;;
    *)
      step entity
      step recall
      step recall
      say "Voltou, mas **não pelo mesmo motivo**: a dedup da acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.\n\n### Onde está\n\n| PR | o quê | estado |\n|:-|:-|:-|\n| acme/loja#12 | dedup do webhook | mergeado ✓ |\n| acme/loja#31 | dedup da importação | aberto |\n\n### O que falta\n\n- [x] o webhook confere a chave desde 18/11\n- [ ] a importação grava antes de conferir (\`src/importacao.rs:40-58\`)\n\n\`\`\`rust\nif existe(&chave)? { return Ok(()); }\n\`\`\`\n\n> A correção é conferir a chave na mesma transação do lote.\n\nMais no [desenho da importação](https://example.com/loja/importacao)."
      end 0.031;;
  esac
done
"#;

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
