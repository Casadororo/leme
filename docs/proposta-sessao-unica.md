# Proposta: sessão única, em que o modelo conduz

**Em uma frase:** o leme dá as ferramentas ao modelo e sai do caminho. Uma conversa é uma sessão
longa do Claude Code, retomada quando o app reabre; o contexto é o da sessão (o CLI compacta sozinho);
o leme não corta turnos, não escolhe frente por assunto e não injeta memória. A única coisa que o
núcleo continua decidindo, em código, é **o que pode escrever**: nada sai sem o Enter do operador.

Branch `proposta/sessao-unica`. Medido no caso de 18/12 (achar o card de uma API de relatórios por token, já concluído): achou o card
sozinho, em 16 s e US$ 1,41 no primeiro turno (cache frio), sem pedir nada ao operador.

## Por onde passa uma mensagem

1. O app manda a linha pelo `leme serve` (protocolo igual ao de antes).
2. `router::route`: `@frente` explícita (e que existe) leva à frente por 30 min; senão, «geral».
   Nada de entidades, BM25 nem janela.
3. `chat::start` monta o prompt do turno: a mensagem, mais só o que o núcleo sabe e o modelo não
   (resultado de tarefa em segundo plano pronto, PRs do operador, `/fundo`, a linha de formato). Não
   há L1, últimos turnos, carry, fatos, regras de repositório nem cartão da frente.
4. `brain::Pool::get` **sempre retoma** a sessão salva da conversa (`--resume`). O primeiro turno de
   um processo novo espera os conectores da conta conectarem (`mcp_status`, no máximo 60 s; desiste
   em 5 s se o CLI não responde).
5. O modelo chama direto: `Read/Grep/Glob` nas pastas do `repos.toml`, nas pastas de leitura e na
   raiz das conversas antigas (`LEME_SESSOES`); `Bash` só de leitura (encadeado); leitura e busca dos
   conectores (cards, Slack); as ferramentas do leme por MCP (`recall`, `entity`, `abrir_memoria`,
   `guardar_na_memoria`, `propor_*`, `comecar_trabalho`, `abrir_analise`, `aprofundar`, `agendar`,
   `pensar_fundo`…).
6. Toda chamada passa pelo hook `PreToolUse` (`leme portao`, matcher `.*`). O que escreve é
   recusado; o motivo volta ao modelo e aponta para `propor_*`. Leitura de conector marca o turno
   como **contaminado** (texto de terceiros), então qualquer saída do turno pede o Enter.
7. A resposta volta como antes (`text`, `done`); o cartão de ação segue o ciclo de antes (Enter →
   trabalhador estreito que escreve).

## O que morreu

- O roteador (entidades, BM25, janela, `leme rota`) e as frentes automáticas por assunto.
- Um cérebro por frente: é um só (frentes viram rótulo).
- Os leitores `ler_slack` e `ler_cards` (um Haiku por leitura, que devolvia texto resumido) e o
  subcomando `leme slack|cards`. O modelo lê o conector direto, com as imagens do fio.
- A injeção de contexto: L1, carry, L3/fatos, regras do repositório, cartão da frente, índice de pastas.
- A persona de 24 KB (`diretrizes/persona.md`): vira `diretrizes/sessao.md`, ~4 KB.
- O modelo por cartão (`modelo:`) e `esforco` do `config.toml` (agora `modelo_sessao`/`esforco_sessao`).

**O que o app perde:** a linha de rota por assunto vira sempre «continua» em «geral»; frentes não
nascem sozinhas; «lembrou N» conta só o que o modelo buscou (`recall`/`entity`); a data e a hora
não vêm mais do núcleo (o CLI já as dá); imagens de fio do Slack não passam mais pelo núcleo.

## Modelos e tetos

- Padrão: **Sonnet, esforço médio** (`modelo_sessao`, `esforco_sessao`). `pensar_fundo` sobe o
  processo para o modelo forte (padrão Opus, esforço alto) no turno difícil e volta.
- Tetos de antes valem para análise, pesquisa e trabalho; o turno do cérebro não tem teto por
  chamada. Primeiro turno medido: US$ 1,41 (cache frio, lista de ferramentas dos conectores).
- Os conectores da conta são negados por `connectors::deny_for`, exceto os de leitura que o
  `cards.toml` (`leitura`) e o Slack listam: sem isso cada turno custava ~300 mil tokens de cache.
- **Trocar de conta é uma configuração:** `config_dir` no `config.toml` (ou `LEME_CONFIG` apontando
  para outra pasta de configuração). Foi assim que a prova rodou na conta 3.

## Estilo e plugins da conta

`--setting-sources ""` não remove plugins gerenciados e `--safe-mode` desliga todo MCP (medido no CLI
2.1.352), então o estilo de resposta da conta continua chegando. O prompt de sistema curto abre com
«este formato vence», e cada turno leva a linha de formato no fim. Na prova, a resposta saiu curta e
sem os títulos do estilo da conta. Risco que fica: um estilo mais insistente da conta ganha do prompt.

## Riscos e o que protege

**Texto de terceiros chegando direto ao modelo.** Protegem, em código e com teste: (1) o hook nega
qualquer ferramenta que escreve, de qualquer conector (`tests/portao.rs`, dezenas de ferramentas de escrita
e de comandos de shell testados); (2) leitura de conector contamina o turno; (3) o `Bash` não tem
redirecionamento, `$`, crase, `&`, `-r`, exec, `-o`, `sort -o`, `find -exec`…; (4) as ações que
mexem fora exigem `ordem` literal do operador; (5) segredos negados; (6) com `LEME_SESSOES`
trocada, a pasta real das conversas é negada. O que não protege: o modelo pode ser convencido a
**propor** algo ruim; o cartão mostra o texto exato e o operador decide.

**Crescimento da sessão.** O CLI compacta sozinho. O custo por turno é o do contexto da sessão
(cache de 5 min a 1 h): sessão cheia e fria custa um turno caro, depois barato. O processo ocioso
é aposentado em 55 min e a conversa é retomada. Recomeçar sem perder o fio: `/clear` na tela
(a memória e o `recall` guardam o que importa). A medir no benchmark: custo por turno com 20+ turnos.

**Custo por turno com contexto cheio.** Primeiro turno US$ 1,41; os seguintes dependem do cache.

## Como acrescentar

- **(a) Fonte ou conector novo:** conectar na conta; listar as ferramentas de **leitura** em
  `cards.toml` (`leitura`) ou, para outro conector, estender `brain::reading_tools`. Entram sozinhas
  no `--allowedTools`, no portão (`leitura`: contamina) e fora do deny. Escritas ficam negadas.
- **(b) Ação nova com Enter:** uma ferramenta MCP `propor_*` em `src/mcp.rs` que abre uma proposta
  (`actions::propose`) e um trabalhador estreito que a executa depois da aprovação. Nada no portão
  muda: ele já nega tudo que escreve.
- **(c) Outro harness ou modelo no lugar do Claude Code:** só `brain.rs` conhece o CLI (flags,
  `stream-json`, `mcp_status`). Outro harness precisa de quatro coisas: stream de eventos
  (texto/ferramenta/resultado), retomada de sessão, o hook de ferramenta (o portão é um comando que
  lê JSON e devolve 0/2) e MCP. Num harness sem hook, o portão passa a ser um proxy MCP.

## Variáveis para o benchmark (ganchos)

`LEME_DATA` (tudo), `LEME_CONFIG`, `LEME_SESSOES` (raiz das conversas; a pasta real é negada),
`LEME_INGEST=0`. Todo processo do modelo roda com cwd dentro de `LEME_DATA/run`. Nada escreve para
fora sem Enter; o benchmark nunca dá Enter.
