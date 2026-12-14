# Plano

Cada fase entrega algo usável sozinho. Os portões entre elas são de uso, não de calendário.

## Fase 0 · Medir (1 dia)

Antes de construir o pool de cérebros, medir o que o desenho supõe, com no máximo 3 processos ao
mesmo tempo e uma estimativa de consumo antes de rodar:

1. Dois `claude -p` com as flags de `docs/desenho.md`, na mesma pasta: o segundo lê o L0 do cache
   (`cache_read_input_tokens` alto, `cache_creation_input_tokens` baixo no primeiro pedido)?
2. Quanto custa a partida a frio (tokens do primeiro pedido) no Sonnet e no Opus.
3. Um stream-json aberto aguenta 70 min parado, e o turno seguinte ainda lê o cache?
4. Sonnet contra Opus, os dois com esforço baixo, em 20 perguntas reais tiradas do histórico, com
   resposta conhecida: qual acerta mais, a que custo.

Saída: `docs/medidas.md` com o método, os números e a decisão do modelo padrão. Nada de dado real
no arquivo: as perguntas aparecem resumidas, sem nomes da org.

## Fase 1 · Lembrar (2–3 dias)

A memória antes do chat.

- `leme ingest`: lê o `history.jsonl` e a prosa dos transcripts (`projects/**/*.jsonl`) da conta
  configurada; descarta saída de ferramenta e linhas acima de 120 KB; redige segredos; extrai
  entidades pelos padrões genéricos e pelo `entities.toml`; incremental (guarda até onde leu cada
  arquivo).
- O livro-razão: log JSONL, `leme.db` com o schema de `docs/desenho.md`, reconstrução a partir do log.
- `leme recall <texto>` e `leme entity <tipo:valor>`, com selos de conferência (`gh`, `git`), em
  texto para pessoas e `--json`.
- O mesmo como servidor MCP somente leitura (`leme mcp`), para o cérebro da fase 2.
- Avaliação: 30 perguntas reais do histórico com a resposta conhecida, guardadas em
  `~/.local/share/leme/eval/` (nunca no repositório), e `leme eval` que mede recall@5.
- Teste `fronteira` (`.claude/rules/fronteira.md`).

Já serve em qualquer sessão do Claude Code com uma regra `Bash(leme recall:*)`.

## Fase 2 · Um chat, várias frentes, com Slack (~8 dias)

REPL numa aba do deck; pool de cérebros; roteador; cartões escritos à mão para as frentes e
«geral»; até 3 fatos com selo no L3; vigia `gh` com fatos de merge; persona com as diretrizes
principais e o modo resolvedor; Slack com leitor e enviador, e o cartão de envio como primeiro tipo
de proposta; turno contaminado; `/por-que`, `/custo`, `/hoje`.

**Portão:** 5 dias úteis de uso diário antes da fase 3.

## Fase 3 · Trilho de trabalho (5–7 dias)

Ordens internas executadas direto e canceláveis (agente na pasta certa, card, pesquisa); cartões
para as ideias do leme; T3 com o nome digitado; as rotinas de `diretrizes/` como briefing dos
executores; `deck sessions --json` no deck e os eventos de sessão; resumo da sessão terminada;
chips de ligação entre frentes a partir do `links.toml`.

**Portão:** 4 semanas de uso diário antes da fase 4.

## Fase 4 · Casca, e substituir o deck se tiver ganhado o lugar (8–10 dias)

Daemon com socket NDJSON, tela de dois painéis (texto à esquerda; à direita o trabalho, com os
estados rodando, atenção, esperando, feito, falhou, cancelado e inativo), extração do `deck-core`
(scan, agents, embed, fleet) e a aba agents como trilho de trabalho dentro do leme.

## Fora do plano

O polo Gemini (até haver como testar), e-mail, várias contas.
