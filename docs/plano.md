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

## Fase 1 · Lembrar (2–3 dias) · entregue (#2 e #3)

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

## Fase 2 · Um chat, várias frentes, com Slack (~8 dias) · entregue (#4 a #7)

REPL numa aba do deck; pool de cérebros; roteador; cartões escritos à mão para as frentes e
«geral»; até 3 fatos com selo no L3; vigia `gh` com fatos de merge; persona com as diretrizes
principais e o modo resolvedor; Slack com leitor e enviador, e o cartão de envio como primeiro tipo
de proposta; turno contaminado; `/por-que`, `/custo`, `/hoje`.

## Adiantado da fase 4 · Ler o código e aprofundar · entregue

O operador usou o chat um dia e pediu duas coisas: o cérebro não lia o código nem os docs (perguntado
pela fase 3, respondeu sem ler o plano), e faltava subir as perguntas difíceis para um modelo mais
forte. Por isso o trabalhador de pesquisa da fase 4 veio para agora.

- O cérebro lê (Read, Grep, Glob) as pastas do `repos.toml` e a do leme, com os segredos negados.
- `aprofundar`: o trabalhador de pesquisa, com o modelo da tarefa «entender», só de leitura, pelo
  mesmo `worker::run` e o mesmo portão dos do Slack. O cérebro o chama sozinho, o operador força com
  `/fundo`, `/parar` e Ctrl+C o param, e um teto de custo por chamada o corta.

## Fase 3 · App desktop (~1 a 1,5 semana)

A REPL dá lugar a um app desktop (`.claude/rules/app.md`): Electron com a interface em React +
TypeScript + Vite, e o núcleo Rust como processo filho.

- `leme serve`: WebSocket em `127.0.0.1` com porta livre e token, com as mesmas operações da REPL
  (mandar mensagem, rota, turnos, propostas, eventos), e `--demo <pasta>` com dados sintéticos.
  Depois, o WebSocket deu lugar ao stdin e ao stdout do núcleo, sem porta nem token
  (`docs/desenho.md`, Arquitetura).
- Tipos do protocolo gerados do Rust com ts-rs em `app/src/protocol/`.
- `app/`: a janela e o chat (rota antes da resposta, passos do turno dobrados numa linha, cartões de
  proposta, linhas de evento), com o ciclo de desenvolvimento headless da regra.
- Testes e2e e `pictures` no app de verdade, headless, no CI.
- Release: tag `v*` gera `.deb` e AppImage (runtime estático) no GitHub Release, e o
  `electron-updater` atualiza a partir dele.

**Portão:** 5 dias úteis de uso diário do app antes da fase 4. Dispensado pelo operador em 15/12
(«podemos já puxar o passo 4 em paralelo»): a fase 4 começou junto com o uso do app.

## Fase 4 · Trilho de trabalho no app (5–7 dias) · entregue (#19, #21, #25, #26, #28, #30, #32, #35 e #36)

O painel da direita: ordens internas executadas direto e canceláveis (o trabalho na pasta certa,
card; a pesquisa já foi entregue, adiantada); cartões para as ideias do leme; T3 com o nome
digitado; as rotinas de `diretrizes/` como briefing dos executores; só as tarefas que o leme
começou, nos estados precisa de você, pronto, rodando, falhou e parado (o trabalho acompanhado pelo
`claude agents --json --all`, do próprio CLI); resumo do trabalho terminado; chips de ligação entre
frentes a partir do `links.toml`.

- **Entregue:**
  - o painel só com o que o leme começou, em palavras do trabalho, e o `/tarefas` na TUI (#42; as
    sessões do Claude Code da conta saíram do painel, e nada na tela fala do Claude Code por baixo);
  - começar um trabalho (`claude --bg`) na pasta do `repos.toml`, direto quando o operador pede e
    com cartão quando a ideia é do leme, com o briefing em arquivo e a tarefa «trabalho» no painel;
  - o trabalho que precisa do operador: «precisa de você» com a pergunta no painel, a resposta pela
    conversa da tarefa (`claude stop` e `claude --bg --resume` por baixo) e o trabalho continua;
    «parar» no painel e pela conversa (#42);
  - abrir card (T2): cartão com o texto e o quadro exatos, o escritor com só a ferramenta de criar
    e o portão, e o leitor que relê o card; o conector no `cards.toml` privado e o quadro escolhido
    pelo cérebro a cada pedido, com o raciocínio no cartão e a troca de quadro antes do Enter;
  - T3 com o nome digitado, com o merge de PR (`gh pr merge` no head que o cartão mostrou) como a
    primeira ação T3;
  - chips de ligação entre frentes, do `links.toml`, ao lado da frente atual;
  - o resumo do trabalho terminado: ele fica «pronto» em `tarefas/` com o resumo de um modelo leve e a
    linha «trabalho terminou» na conversa, e o resumo vai ao L3 da frente;
  - ler cards (T0), pedido do operador no uso real: o cérebro lê o card que a mensagem cita, por um
    trabalhador só com as ferramentas de leitura do `cards.toml`.
- **Em aberto:**
  - nenhum card foi criado de verdade, só no demo: a criação está ligada, e o primeiro card real
    espera o Enter do operador;
  - o filtro de conectores (#29) entrou: falta medir na main a segunda leitura de card (a primeira
    grava a lista de ferramentas do conector) e baixar o teto do leitor de cards (hoje US$ 0,50);
  - medir um trabalho longo (um PR de horas);
  - a pergunta de um trabalho depende de o CLI marcar a sessão `blocked` ao fim da vez dele (medido
    no Claude Code 2.1.348); um pedido de permissão no meio da vez, no modo da conta, ainda não foi
    provado no real;
  - nenhum merge de PR real pelo leme ainda: o caminho T3 foi provado com um `gh` de mentira.

**Modelo e esforço por tarefa.** O leme escolhe o modelo e o esforço de cada trabalhador e de cada
trabalho que começa pelo tipo de tarefa, nunca pelo padrão da conta. Hoje o operador gasta muito mais
token do que precisa porque tudo roda no modelo mais caro, inclusive ler e entender, e o Claude não
desce de modelo sozinho nem nos workflows.

- **A hipótese do operador, ainda sem prova:**
  - Opus só para o plano e as decisões.
  - Sonnet para o resto, desenvolvimento incluído. Por ora, o operador prefere Opus no
    desenvolvimento.
  - Haiku para o que não tem como não gastar token, como ler um volume enorme de texto para extrair
    ou resumir.
- **Medir antes de virar regra**, como na fase 0:
  - tarefas reais de cada tipo (ler e entender, planejar, implementar, revisar);
  - nos três modelos e em dois esforços;
  - com o custo e a qualidade de cada combinação.
- A tabela que sair vira o padrão do leme. O operador força outro modelo no pedido.
- **Medido em 15/12** (`docs/medidas.md`, seção 6): 42 execuções, US$ 6,54. Os três modelos
  acertaram tudo, e o Haiku custou 5% do Opus. Padrão: entender, planejar e revisar no Haiku,
  implementar no Sonnet, todos com esforço alto. Falta medir um trabalho longo (um PR de horas)
  antes de descer implementar ao Haiku.
- **Decidido pelo operador em 22/12** (`docs/medidas.md`, seção 6): Haiku só quando ele o escreve.
  Sonnet alto no geral, Sonnet médio só no muito simples, Opus alto para revisar e Opus xhigh para
  planejar e para o que é complexo.
- Vale também para os workflows que o leme montar: cada etapa com o modelo e o esforço dela.

**Portão:** 4 semanas de uso diário antes de o leme substituir o deck.

## Fase 4.1 · Tarefas em segundo plano (3–5 dias) · entregue (#27, #31, #33 e #34)

Começa quando o painel da direita da fase 4 entrar, e corre em paralelo com o resto da fase 4. Pedido
do operador em 15/12: um `/fundo` prendeu o chat por 2 minutos, e o retorno de uma tarefa longa não
deveria cair no meio da conversa.

- **O chat nunca trava** (entregue). A caixa de mensagem envia com um turno rodando: para outra
  frente, a mensagem vai direto; para a mesma frente, entrava na fila dela, e
  hoje começa ao lado (`docs/desenho.md`, «A mensagem nova começa ao lado»).
- **Tudo o que passa de uns 10 s vira uma tarefa no painel da direita**: o aprofundar, o trabalho
  na pasta certa, e o card, a mensagem e o merge aprovados. Um tipo de item só, com os estados do
  painel e o progresso ao vivo («lendo · 45 s · leu 12 arquivos»). Entregue para o aprofundar e o
  trabalho (#35) e para as ações aprovadas (#42).
  - O cérebro dispara a tarefa, responde na hora que começou, e o turno fecha (entregue para o
    aprofundar e o trabalho).
- **O retorno não cai na conversa** (entregue para todos).
  - O cartão da tarefa vira «pronto», com um resumo de duas linhas.
  - No chat entra só uma linha de evento, «… terminou · abrir».
- **«Abrir» leva à conversa da tarefa** (entregue): o resultado inteiro, e as perguntas sobre ele
  ficam ali, sem poluir a conversa principal.
- **O cérebro da frente fica sabendo sozinho** (entregue): o resultado entra no L3 da próxima
  mensagem, como os eventos de merge e CI.

## Fase 5 · O leme que avisa · entregue (#55, #57 a #62 e #69)

Tirada do comparativo do leme com outros assistentes (16/12): o leme já está à frente em aprovação,
memória e foco; o que falta é avisar sem o operador perguntar. Cada item é um agente em paralelo; o
resumo do dia espera o vigia.

1. **Notificação do sistema** só para «precisa de você», o cartão que espera o Enter e a tarefa que
   terminou, com a janela fora de foco, agrupada e levando à pergunta no clique.
2. **O vigia do GitHub além do merge:** o CI, os reviews pedidos e recebidos e o conflito dos PRs do
   operador e dos que o leme abriu, só o que mudou, numa linha agrupada. Nada vira ação.
3. **O resumo do dia** na primeira abertura: o que mudou desde a última sessão, sem sugerir nada.
4. **Tarefas agendadas e por evento**, quietas sem novidade, e lembretes, no mesmo agendador. A ordem
   salva nunca aprova nada.
5. **Dizer algo a um trabalho rodando**, entregue na próxima pausa, sem pará-lo.
6. **A memória visível e corrigível** numa tela própria: os cartões das frentes, os fatos com o selo,
   «não vale mais» que invalida sem apagar, e o «lembrou N» que abre os fatos usados.
7. **Um atalho do sistema** que traz o leme com o cursor na caixa.

Fora da lista, pedidos no uso: pensar a fundo na própria conversa (#63), o fio que não se perde (#64),
a análise conduzida numa pasta (#67) e com caixa viva (#76), mapear antes de propor um card (#70) e os
temas de cor (#73).

Portão: uso diário com os avisos ligados, sem o operador abrir o GitHub para saber do CI dos PRs dele.

## Fase 6 · Capacidades: o conhecimento de cada ferramenta fora do código

Decidida em 21/12. Começa depois da escolha do núcleo (as três propostas e o benchmark, #79 a #81),
em cima da vencedora. Hoje, cada integração é código no núcleo (`src/cards.rs`, `src/slack.rs`,
`cards.toml`). O jeito de usar uma ferramenta, como as regras de uma consulta ou as convenções de um
quadro, não chega ao cérebro na hora certa. A capacidade tira as duas coisas do código.

1. **O formato é o de skill** (`SKILL.md`, o padrão que o Claude Code e o Antigravity leem), não um
   formato do leme. O guia só entra no contexto quando o assunto pede.
2. **O que já existe, o leme só lê.** São as skills e os plugins instalados na conta do operador, que
   os donos deles mantêm. O leme não reescreve nenhum.
3. **O que não existe, o leme monta.**
   - O operador pede «entenda o X», e o leme estuda a ferramenta: a documentação e a lista real de
     ferramentas do servidor MCP.
   - Grava uma skill na pasta do operador, que o operador vê e edita numa tela.
   - Depois disso, o leme ajusta sozinho o texto do guia, com histórico.
4. **Ler é direto, escrever pede contrato.**
   - O cérebro chama as ferramentas de leitura direto, sem um trabalhador no meio. É a lição de 18/12:
     o leitor que devolve um resumo perdeu o card.
   - Uma ferramenta de escrita só funciona com um contrato aprovado com Enter: o nível, os campos do
     cartão de ação, o campo do link e a releitura. Sem contrato, ela cai no cartão genérico.
   - O modelo nunca muda um nível nem acrescenta uma escrita por conta própria.
5. **Compartilhar é um PR no marketplace de plugins da organização,** o mesmo caminho de qualquer
   skill. O leme não tem marketplace próprio.
6. **O que é de uma ferramenta específica sai do núcleo:** os cards e o Slack viram capacidades.

Portão: o operador ensina uma ferramenta nova ao leme sem tocar no código. Os cards funcionam como
capacidade, e um card pedido sem o número sai em uma ou duas leituras.

## Religar o trabalho no `agy`

Com o `agy`, o trabalho em segundo plano está desligado (`agents::jobs_on`). Ele é o único que usa
ferramenta nativa de escrita, e o `agy` ignora um hook que falha. Só se religa com os três resolvidos,
cada um com o teste que o prova:

1. **git forjado numa pasta sem `.git`:** o portão deixa gravar `HEAD`, `config`, `objects/` e
   `refs/`, e o `git` de quem abrir a pasta executa o que o `config` mandar.
2. **ganchos do repositório:** `.husky`, `.githooks` e `.pre-commit-config.yaml` se gravam, e o
   próximo commit do operador os executa.
3. **a pasta principal:** o trabalho edita o clone do operador, sem branch nem worktree.

E a escrita nativa autorizada é a pasta inteira: com o hook mudo, entram o `.git` e o `.env` dela. A
escrita precisa passar pelo `leme mcp`, como a leitura.

## Pendências do `agy`

Achadas na segunda revisão do #92 e deixadas para depois:

- Com o hook quebrado, a conversa lê, pelo `read_file`, o que o `agy` guardou de outras conversas.
- O trabalhador que dá título à pesquisa (`tools: []`) ainda enxerga as ferramentas MCP globais do
  `agy`; o portão as nega, e sem autorização o `agy` também.
- Um FIFO dentro do repositório prende o `ler_arquivo`; `gh pr checks --watch` para nos 60 s.
- O config do repositório ainda pode fazer o `historico` rodar um programa por `filter.*`,
  `core.sshCommand` ou `core.gitProxy`; e `log -S`/`-G` diz se um segredo versionado tem um trecho.

Achadas na terceira:

- A omissão do segredo no diff engole a linha do commit seguinte em `log -p --oneline` e
  `--format=%s` (o diff dos outros arquivos aparece sob o commit anterior), e
  `log --grep 'fix: secret'` é recusado.
- Uma escrita que saiu certa vira «incerta» se o modelo tropeça antes de acertar (parâmetro a mais,
  nome errado, outra ferramenta, envio chamado duas vezes); o detalhe anexado vem em inglês.
- Na prova do hook, um erro ao escrever no `agy` sai sem matar o processo, e o custo da prova não
  entra no custo da ação (lido no código, não exercitado).
- Uma análise de antes desta versão que fechou sem gravar resumo recomeça sem o que achou.
- A análise retomada em sessão nova recebe os turnos recentes de todas as frentes.

## Fora do plano

O polo Gemini (até haver como testar), e-mail, várias contas.
