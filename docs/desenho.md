# Desenho do leme

## O que é

Um chat só, no estilo do Muse e do Grok Bot, que sabe do seu trabalho, lembra por meses e põe
agentes do Claude Code para trabalhar. Por trás do chat há uma sessão longa do Claude Code (ou do
`agy`), que conduz a conversa com as próprias ferramentas, e uma memória que esfria sem sumir. O
núcleo não escolhe o assunto, não corta turnos e não injeta contexto: o que ele decide, em código, é
**o que pode escrever** (nada sai sem o Enter do operador).

O leme não é plugin nem harness sobre a API. É um núcleo nosso que dirige o binário oficial do
Claude Code sem modificá-lo, o único jeito que o fornecedor aceita com a assinatura. O núcleo é
dono da conversa, da memória e das ações; o Claude Code pensa e executa.

## Princípios

1. **Resolvedor.** Dentro de um pedido, o leme não para para perguntar como fazer. Ele descobre
   (memória, código, pesquisa, um trabalho num repositório) e faz. Volta ao operador em três casos: tentou e não
   conseguiu (dizendo o que tentou e onde parou), a decisão é de produto ou de quem vê o quê, ou o
   próximo passo é T2 ou T3. Hoje o cérebro descobre pela memória, lendo ele mesmo o código e os docs
   das pastas do `repos.toml`, aprofundando no trabalhador de pesquisa e começando um trabalho na
   pasta de um repositório.
2. **Não inventa trabalho.** Proposta só nasce de um pedido, ou como melhoria ou outra abordagem
   achada no meio dele. Parado, o leme não sugere nada. Eventos (CI, merge, sessão terminou)
   aparecem como linhas de estado, sem pedir nada.
3. **A memória é o produto.** Nada se apaga; só o ranking esfria. Um fato antigo é conferido na
   fonte antes de ser afirmado.
4. **O cérebro não age.** Ele lê e pede; trabalhadores estreitos agem, nos níveis de
   `.claude/rules/seguranca.md`.
5. **Uma conta, um provedor por vez.** Suporta `backend = "claude"` (padrão, Claude Code) e
   `backend = "agy"` (Google Antigravity CLI, modelos Gemini), pelo mesmo contrato: memória e
   ferramentas por MCP, cérebro quente por stream NDJSON, trabalhadores estreitos e portão
   `PreToolUse` no núcleo. O `agy` ignora um hook que falha, então no `agy` a sessão só tem as
   ferramentas do leme: sobe numa pasta do leme (nunca num repositório, nem com `--add-dir`), com um
   agente próprio (`--agent leme`) sem terminal, leitura nem escrita nativos (só a conversa tem o
   `read_file`, sem autorização, para a imagem que o `agy` guarda em arquivo), e lê arquivo, procura
   texto e vê o histórico pelo `leme mcp --regra <regra>`, que confere cada chamada no núcleo.
   Só se retoma a conversa que esta versão criou, e uma escrita aprovada (mensagem, card) só é
   autorizada depois de o hook recusar uma chamada de teste. O
   `--settings` autoriza só essas ferramentas (`mcp(leme_leme/*)`), e o hook `PreToolUse`
   (`*` → `leme portao <regra>`, sempre exit `0` + JSON) é a segunda barreira. `pensar_fundo` escala
   o turno via `--resume <conversation_id> --model <modelo_forte>`. Com o `agy`, o trabalho em
   segundo plano está desligado (`agents::jobs_on`; o código dele fica, para religar pelas condições
   de `docs/plano.md`). Teste, commit e push ficam com o operador. O `agy` informa tokens e não dólares, então o teto da análise
   (`per_session_usd`) vale sobre uma estimativa (`agy::USD_PER_MTOKEN`). Sem o executável do leme,
   o plugin não se grava.

## Arquitetura

```
você ─ app desktop (Electron + React/TS; no terminal, a TUI do leme chat)
          │  trilho de texto: o chat, com a rota de cada mensagem
          │  trilho de trabalho: propostas, tarefas, eventos
          ▼  stdin e stdout do núcleo, um JSON por linha (leme serve)
   núcleo leme (Rust)
     uma sessão longa (claude -p quente, retomada pelo --resume); `@frente` abre outra
     livro-razão (SQLite + log JSONL só de acréscimo)
     níveis de ação, propostas e executores
     vigias (gh, claude agents --json) e conferência (gh, git)
          │
          ├─ a sessão: claude -p stream-json (ou agy), no máx. 5 quentes com os @frente
          └─ trabalhadores: claude --bg na pasta certa · Sonnet com 1 ferramenta (cards)
                            · Slack enviador · pesquisa (aprofundar)
```

A primeira interface foi uma REPL numa aba custom do deck (uma linha `leme: leme` em
`~/.config/deck/tabs`). A partir da fase 3 a interface é um app desktop: Electron com a interface em
React + TypeScript + Vite, que sobe o núcleo como processo filho (`leme serve`) e fala com ele pelos
tubos do processo: o stdin leva o que a tela manda, o stdout traz o que o núcleo responde. Só o
processo principal do app tem os tubos, e a tela fala com ele pelo IPC do Electron; não há porta
nem token, então nenhum outro processo da máquina e nenhuma página do navegador conversa com o
núcleo ou aprova uma ação no lugar do app (antes, um WebSocket em `127.0.0.1` com o token na linha de
comando, legível em `/proc`). O núcleo continua o mesmo binário da linha de comando, do MCP e da TUI
do terminal (`leme chat`, em ratatui, que substituiu a REPL). Como
desenvolver o app está em `.claude/rules/app.md`. O trilho de trabalho acompanha os trabalhos que o
leme começou pelo `claude agents --json --all`, que é do próprio CLI e documentado, sem mudança no
deck; na tela, o operador vê só o leme (**Interface**, abaixo).

## Memória

### Quatro camadas, e nenhuma é injetada

| Camada | O que é | Como o modelo a usa |
|:-|:-|:-|
| T0 instruções | quem é o leme e como trabalha (`diretrizes/sessao.md`, ~5 KB), sem fatos, mais o índice das regras das pastas | prompt de sistema |
| T1 cartão da frente | objetivo, estado, PRs e cards abertos, entidades, últimas decisões; espelhado em `cards/<frente>.md` e editável na tela | vai às análises na pasta; o `recall` acha o que está nele |
| T2 livro-razão | fatos com validade e citação; entidades com peso de estabilidade | por `recall` e `entity` |
| T3 evidência bruta | o log do leme, os prompts, a prosa dos transcripts, retratos de PR e card | só como trecho citado |

### Esfriar sem sumir

- Ranking de texto livre: `bm25 × (p + (1 − p) × exp(-Δt / S))`, com Δt desde o último uso e um piso
  `p = 0,9`: o que é velho perde até 10% do BM25, nunca mais. `S` começa em 14 dias e cresce 14 só
  quando o fato é citado numa resposta **e** passa na conferência.
- Busca por entidade exata ignora a recência, e uma rodada que cita uma entidade exata da pergunta
  também não esfria no texto livre.
- Uma frente fica **ociosa** depois de 7 dias quieta e **arquivada** aos 30: sai da linha de índice,
  mas continua no FTS e no índice de entidades. Uma menção a uma entidade dela a reabre.

Por quê: num histórico real de 8 meses, um número de PR voltava à conversa depois de 90 dias em 0%
das vezes, e um de card também; uma tabela voltava em 27%, um engine (pasta de módulo) em 43%, um
branch em 29%. O «porquê» tem de ser guardado pelas chaves que vivem muito.

E por que o piso: sem ele (`p = 0`, a fórmula pura), a avaliação da fase 1 deu recall@5 de 27%; com
`p = 0,9`, 73%; sem recência nenhuma, 77%. A pergunta sobre meses atrás quase nunca traz a chave
exata, e com `exp(-Δt / 14 dias)` puro tudo o que tem mais de dois meses some atrás de qualquer menção
recente. O piso guarda a recência como desempate.

### «Corrigido pela PR X», sem LLM

Quando o vigia do `gh` vê um merge, o núcleo tira um retrato
(`gh pr view --json title,body,files,mergedAt,mergeCommit`) e grava um fato `correção` com as
chaves da PR, dos módulos, das tabelas (nomes do diff e do corpo que existem no schema, pelo
`entities.toml`) e do chamado ou card citado. O fato de bug da mesma frente só é fechado
(`valid_to = mergedAt`) quando a PR cita o chamado ou o card; sem esse elo, os dois ficam ligados
como `possivelmente corrigido por`, e nada é invalidado por palpite.

### O vigia do GitHub

Uma passada (a cada 5 min, e `leme vigiar`) é uma chamada `gh api graphql` com três buscas: os PRs
abertos do operador (`author:@me`), os abertos que pedem review a ele (`review-requested:@me`) e os
mergeados dele desde a passada anterior, de páginas de 100 (só a primeira passada costuma passar de
uma). Fica o que é dos repositórios do `repos.toml`. Os PRs dos trabalhos do leme entram pela
primeira busca: o trabalho só roda num repositório do `repos.toml`, com o login do operador.

Dos PRs abertos, a tabela `pr` guarda o CI (`vermelho` ou `verde`), o conflito, o review pedido e o
último review de outra pessoa. Na transação da passada, o núcleo compara, grava o estado novo, tira os
PRs que saíram e, se algo mudou, grava um evento `github` com a linha agrupada e um item por PR:

| Mudança | Quando conta |
|:-|:-|
| CI vermelho | o CI de um PR do operador falhou, e não falhava na passada anterior |
| com conflito | o GitHub diz conflito onde dizia que não havia |
| mudanças pedidas, aprovado, comentado | um review de outra pessoa mais novo que o último visto |
| review pedido | o PR passou a pedir review ao operador |
| voltou ao verde | o CI que estava vermelho passou |

O CI rodando e o conflito ainda em cálculo (o GitHub só calcula quando alguém pede, e a primeira
leitura costuma vir assim) mantêm o que se sabia; do PR alheio, só o pedido de review conta. A
primeira passada só grava. Nada vira ação nem proposta, e o evento `github` não é linha da conversa: ele vai ao
cérebro e ao resumo do dia. O modelo recebe na mensagem só os nomes e o que mudou, nunca o título (o de um PR alheio é texto de
terceiros).

**O que espera o operador.** Na mesma transação, a tabela `waiting` é refeita com os PRs parados por
causa dele, cada um uma vez, pelo primeiro motivo que vale: CI vermelho, conflito, mudanças pedidas
(PR dele), review pedido a ele, e PR dele aprovado com CI verde («pronto para o merge»). Tudo vem da
mesma busca, sem consulta a mais por PR; o aprovado com CI vermelho conta pelo CI. Duas regras
mantêm a lista estável e honesta: o motivo sai do que se sabia (`kept`, o estado guardado), e não só
da leitura de agora, então o conflito que o GitHub volta a calcular e o CI que recomeça mantêm o PR na
lista até a leitura dizer que passou; e o rascunho do operador fica de fora (o review pedido a ele
conta mesmo num rascunho), e a mudança pedida só espera o operador até ele subir um commit mais novo
que o review. Cada item é `travada`, `pronta` ou `review` (o pedido é de outra pessoa), e a ordem é a
do núcleo: os PRs dele (travados, depois prontos) e os reviews, o pedido mais novo primeiro (a última
mudança do PR). O `Out::Waiting` leva a lista inteira à tela a cada mudança (título só para a tela): a
barra mostra a porta «Pull requests» com a conta, que abre o painel com «Travados», «Prontos para o merge» e «Reviews
pedidos»; na TUI, uma linha. O merge também não é linha da
conversa (continua na memória e no resumo), e as linhas antigas do vigia em `tela.jsonl` não voltam ao
reabrir. Se a busca falha, a lista fica como estava.

**O painel dos PRs.** Também na mesma transação, a tabela `pull` é refeita com todos: os abertos do
operador, os que pedem a revisão dele e os que entraram hoje, cada um no seu grupo (`vermelho`,
`revisao`, `aberto`, `entrou`, `review`), com o que fazer em palavras e o trabalho do leme de que
nasceu. O `Out::Prs` leva a lista e a hora da última olhada que deu certo; se a busca falha, os dois
ficam como estavam, e a tela diz de quando são. O que entrou sai do painel à meia-noite. A tela põe em
cima os do `Out::Waiting`, que são os da conta da porta, e embaixo o resto do `Out::Prs`, sem repetir.

**Sem rede.** Quem diz que não há rede e liga o `Out::Offline` é a conferência (`probe`), uma pergunta curta ao Claude numa
sessão à parte, ou o próprio Claude Code quando desiste de conectar. Quando a rede cai, o Claude Code fica até 3 minutos calado (`docs/medidas.md`, seção 11), então o leme
não espera por ele. Quem pede a conferência é um sinal, e nenhum deles vale sozinho:

- **o turno mudo** (`Chat::mind`): 3 s sem nada do Claude, fora uma ferramenta rodando. Escrevendo ou pensando, ele nunca
  passa de 1,4 s;
- **o aviso do Claude Code** de que não conectou (`api_retry` sem código), e o conector da conta que nem aparece na lista;
- **a janela**, quando o sistema perde ou recupera a rede.

Com pressa, ela acaba na segunda conexão recusada, no primeiro sinal do Claude ou em 5,5 s. Sem rede, os turnos mudos
param na hora. Com rede, o que emudeceu no meio de uma resposta por 20 s só perdeu a conexão dele (o computador dormiu,
trocou de Wi-Fi): para também, uma vez só. A mensagem que já parou uma vez espera a conferência inteira (20 s), para uma
rede lenta não a fazer ir e voltar. O `agy` não dá esses sinais: nele, só a janela e o erro dele.

Com a faixa ligada, o vigia olha o GitHub a cada 20 s em vez de 5 min, e o leme confere o Claude de novo, com uma espera que cresce de 20 s a 5 min conforme o tempo sem rede: sem ferramenta, uma por vez, com 20 s de prazo. Ela não sobrevive ao
leme fechado. No `agy`, em que cada uma deixa uma conversa guardada, a de tempo em tempo é só a cada 5 min. Um erro
que o Claude respondeu (o limite da conta) também prova que há rede. A faixa sai com a conferência que dá certo. A
primeira olhada no GitHub que dá certo depois da falha pede uma na hora: com o GitHub no ar e só o Claude fora, a mensagem não sai. Quem escreve sem rede também pede uma na hora.

- **A mensagem espera na fila** e vai sozinha, na ordem, também depois de fechar e abrir o leme. Ela não serve para
  conferir a rede: o Claude Code a grava na conversa antes de conseguir enviá-la, e cada tentativa deixaria uma cópia.
  O destino que o turno já tinha dito volta ao que era (`requests::undo`), senão ela ficaria «respondida» sem resposta. As que ele leu no meio
  voltam com ela.
- **Só volta sozinha a do turno que escreveu ou leu** (`brain::only_reads`, uma lista fechada). O pedaço escrito dá lugar à
  resposta nova (`Out::Answers`, `again`). O que já tinha pedido uma ação (trabalho, cartão, memória, análise, pesquisa)
  acaba com o erro à vista, porque rodar de novo agiria duas vezes: o texto fica, o recibo diz «a rede caiu no meio», e o
  «Tentar de novo» (`In::Again`) reabre o mesmo pedido, num turno só dele, dizendo ao modelo que confira antes o que já foi feito.
- **O turno cortado deixa um enchimento na conversa** («No response requested.», do próprio Claude Code), e o modelo às
  vezes o imita. Uma resposta que é só isso não vai à tela: a mensagem vai de novo, como na falha sem resposta,
  ou acaba com o «Tentar de novo» se ele já tinha usado uma ferramenta.
- **A resposta com o resultado de uma análise** também espera: o resultado continua gravado na tarefa, e a resposta sai
  quando a rede volta.
- **Nenhuma aprovação fica guardada.** Sem rede, o Enter num cartão não faz nada, o cartão continua esperando, e quem
  aprova é o operador, de novo, com a rede de volta. O mesmo vale para o «tentar de novo». O Enter também confere a rede na
  hora: se o Claude responde, a faixa some, e o cartão continua esperando. A regra de trabalho e a
  conferência passam, porque rodam nesta máquina.
- **Um trabalho em segundo plano que perde a rede** não foi medido, e a tela não promete nada sobre ele.

**O PR que nasceu de um trabalho.** Só dele a aprovação e o merge viram linha da conversa (o evento
`pr`), na frente do trabalho e com o link; os dois na mesma passada são uma linha só. Nasceu do trabalho
o PR que está entre os dele (`agents::linked`) e foi criado depois do começo; o que dois trabalhos têm
fica sem dono, porque não se sabe de qual é. O merge que o próprio leme fez já se disse no fim da ação,
e na manhã o resumo cobre os dois. O cérebro recebe a linha na mensagem seguinte, como a de um lembrete,
para um «então mergeia» não chegar sem assunto.

**O resumo do dia.** A passada cuja anterior foi num dia antes e há mais de uma hora (o leme ficou
fechado, ou a máquina dormiu) é a da abertura do dia. Na mesma transação, ela grava também um evento
`resumo`: a linha «desde ontem às 19:07: …» com as mudanças dos PRs abertos e os merges que achou, um
item por PR (o mergeado com a hora em que entrou), e a lista dos eventos que cobre (`cobre`). O `Out::Event` dele leva
os itens e o começo do período (`items` e `since`), e com eles o app faz o cartão do dia (`Day.tsx`): «Espera você» são
as perguntas, os cartões e os PRs que a barra já mostra, e o trabalho ou a pesquisa que falhou ou parou sem o operador mandar; «Saiu», os itens que entraram ou trazem uma novidade boa e os trabalhos que
terminaram naquele período, pela hora da última mensagem de cada um (`done_at`), e não pela hora em que o leme viu o fim (`ended_at`, de que
o cérebro depende para receber o resultado); «Vem hoje», a agenda. As três listas são as de agora, então o que se resolve sai, e no dia seguinte
o resumo volta a ser uma linha. Na TUI ele é sempre a linha. A conversa mostra só o resumo, que
não se junta aos outros avisos; os eventos cobertos ficam no banco, e o cérebro recebe os do vigia como
sempre. A anterior é lida dentro da transação: dois núcleos abertos não resumem duas vezes. Sem
mudança, não há resumo. Com «Abrir o dia com o resumo» desligado (`day_summary` no `app.toml`), o evento nem se grava. No
`watcher`, o vigia roda antes do ingest, e os retratos dos merges novos vão até 6 ao mesmo tempo, para o resumo chegar
logo depois de abrir.

Ficam fora do resumo os cards que mudaram de coluna e as menções no Slack. Os dois só se leem por um
trabalhador com modelo e o conector da conta: o leitor do Slack mediu US$ 0,012–0,02 e 24–45 s por
pedido (`docs/medidas.md`, seção 7); o de cards, US$ 0,26 a frio, e as ferramentas de leitura dele
(um card, o estado de um quadro, os quadros, a caixa de entrada) não dizem o que mudou de coluna, então
seria ler todos os quadros a cada abertura e guardar as colunas de antes. Com isso, a linha chegaria
dezenas de segundos depois e o leme chamaria um modelo todo dia sem um pedido do operador.

### O que o operador manda guardar

«Guarda isso», «lembra que…», «anota que…»: o cérebro chama `guardar_na_memoria`, e o `leme mcp`
grava um fato com a origem `operador`, a frente do turno (`fact.ws`), as entidades que o extrator
acha e a fonte (o arquivo que o cérebro leu, ou «mensagem do operador») em `source_ref`. O log vai
antes do banco, com a frente, e o `rebuild` a refaz. A trava é a do `parar_tarefa` e do
`comecar_trabalho`, no núcleo: as palavras que o cérebro cita em `ordem` têm de estar na mensagem do
operador neste turno e pedir para guardar («guard», «lembr», «anot», «memória», «grav», «salv»,
«registr»); ler um arquivo não é pedir para guardá-lo, e texto de terceiros nunca grava sozinho. Com
texto de terceiros na conversa, o fato grava, mas a fonte vira «a partir de <fonte>», e a origem aparece
como «operador, a partir de …, não conferido», a não ser que ele o tenha ditado. O `recall` traz até 3 desses fatos antes das rodadas, como fato
conferido pelo operador: casam com duas palavras da pergunta (uma, se ela só tem uma), inteiras ou
pelo começo, sem acento; a busca varre os fatos do operador, que são poucos. O turno anota cada fato
guardado (`guardados`), e a conversa mostra, depois da resposta, a linha «guardei na memória: …»
(`Out::Remembered`), que fica em `tela.jsonl`. O «não vale mais» da tela de memória invalida o fato
como qualquer outro.

### Conferir antes de afirmar

Fato com mais de 24 h, ou cujo arquivo citado mudou, é conferido antes do turno: `gh pr view`
(~0,35 s), `git log -1` e `git merge-base` (10–60 ms), `line_hash` do trecho citado. O resultado é
um selo: `mergeado ✓`, `⚠ arquivo mudou desde`, `era verdade até <data>`. Mergeado nunca é dito como
em produção; quando o repositório tem tags, o núcleo diz qual tag contém o commit. A tela de memória
guarda o selo de cada fato que cita um PR em `verify_status` e `verified_at`, por um dia.

### Ver e corrigir: a tela «Memória»

A memória fica à vista no app, numa tela no desenho das configurações (o ícone do topo ou Ctrl+M):
as frentes com o cartão, os fatos com o selo, a origem, a fonte e a data, as entidades e uma busca
(texto livre ou `tipo:valor`). Quem lista, busca, confere e grava é o núcleo (`src/memory.rs`), pelo
protocolo (`In::Memory`, `In::Invalid`, `In::Card` e `Out::Memory`), e a lista não vai para o
`tela.jsonl`: é estado da tela aberta.

- **«Não vale mais» invalida, nunca apaga.** Vale para um fato e para um trecho de conversa (a
  rodada), porque o `recall` ranqueia trechos: sair do ranking só se faz marcando o trecho. A marca
  fica na tabela `invalid` (o tipo, o id e a data); num fato, também põe `valid_to`, então tudo o que
  já filtra os fatos que valem o deixa de fora, inclusive a busca do que o operador mandou guardar
  (`guardar_na_memoria`), que o `recall` também anota no turno. O `recall` e as rodadas de uma entidade pulam os
  trechos marcados. A marca vai antes para o log (`{"t":"invalid","kind","id","at","back"}`), e o
  `rebuild` aplica as marcas por último, na ordem da data. «Vale de novo» é a mesma linha com
  `back`.
- **O «lembrou N» conta lembranças, não consultas.** O `recall` e o `entity` do `leme mcp` anotam no
  arquivo do turno (`lembrou`, até 40, sem repetir) o id de cada fato e de cada trecho que
  devolveram. O `done` leva a lista; o
  «lembrou N» da linha passa a contar os itens dela e entra mesmo sem consulta. O clique abre a tela
  com essas lembranças no estado de agora, valendo ou não.
- **A lembrança traz a marca de texto de terceiros** de onde veio (`memory::mark`,
  `.claude/rules/seguranca.md`). O banco guarda a conversa de cada rodada, e a marca de uma conversa do leme já
  está num arquivo por sessão: não foi preciso coluna nova. A de uma sessão de trabalho daria para tirar do
  transcript, pelas ferramentas que ela usou, mas numa cópia do uso real, de 17 buscas feitas em conversa limpa, 16
  marcam pela regra simples e 15 marcariam lendo o transcript; não paga a leitura de arquivos de até 240 MB.
- **O selo** de um fato é conferido quando a tela abre, numa thread, em lotes de 16: a lista chega
  na hora, e de novo com os selos, desde que nenhum pedido mais novo tenha chegado antes.
- **O cartão editado** vai para `cards/<frente>.md` só se o arquivo ainda é o que a tela abriu (a
  tela manda a versão de base); senão, nada se grava, e a tela mostra a versão de agora com o aviso,
  com o texto do operador ainda na caixa. Ele não é injetado na conversa.
- **«O que você lembra sobre X?»** é uma pergunta à memória: o modelo procura pela chave e em
  texto livre e responder com os fatos, um por linha, com a data, o selo e a fonte.

## Contexto da sessão

O contexto é o da própria sessão do Claude Code, que o CLI compacta sozinho. O núcleo não monta L1,
não manda os últimos turnos, não injeta lembranças nem regras de repositório na mensagem: o que entra
é, no prompt de sistema, `diretrizes/sessao.md` e o índice das regras; e, na mensagem, só o que o
núcleo sabe e o modelo não:

| Parte | Quando |
|:-|:-|
| o resultado de tarefa em segundo plano que terminou desde a última mensagem (resumo e id) | quando há |
| as análises na pasta abertas | quando há |
| o que mudou nos PRs abertos (só os nomes) | quando o vigia viu mudança |
| a pergunta e o resultado inteiro | só na primeira mensagem da conversa de uma tarefa (`/abrir`) |
| `THOUGHT` | depois de um turno que pensou a fundo |

**O índice das regras.** A sessão sobe na `run/` e não veria o que o Claude Code carrega da pasta de
um repositório, e um processo do operador citado pelo nome não diz de que repositório é. Por isso o
prompt de sistema leva, por pasta, os títulos das seções de `AGENTS.md`, `CLAUDE.md` e
`CLAUDE.local.md` e os nomes de `.claude/rules/` (nunca o texto, até 8 mil caracteres): o modelo acha
o nome no índice e lê a seção antes de escrever o SQL, o comando ou o formato. Sem regra escrita, ele
diz que não conhece o processo. O índice entra no prefixo em cache, igual em todos os turnos.

**O que não se cobre.** O Claude Code põe na primeira mensagem um lembrete com o e-mail da conta e o
contexto dos hooks de plugin gerenciado pela organização, que nenhuma flag documentada desliga; o
prompt manda não obedecer à instrução de rodar script que um deles traga.

## A sessão

```
claude -p --input-format stream-json --output-format stream-json \
  --restricted --tools Read,Grep,Glob,Bash --disable-slash-commands --mcp-config <leme> \
  --allowedTools mcp__leme,<leituras de cards e Slack> --permission-prompts none \
  --include-partial-messages --settings <segredos negados, portão PreToolUse, conectores negados> \
  --add-dir <as pastas do repos.toml, a do leme e as extras> \
  --model claude-sonnet-5-6 --effort high --system-prompt <sessao.md + índice> \
  --system-prompt-snapshot off --resume <id>
env: CLAUDE_CONFIG_DIR=<config.toml, sem valor se for a conta padrão> CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS=1
     DISABLE_AUTOUPDATER=1 LEME_TURNO=<run/turno-<pid>-<frente>.json>
```

- **Modelo e esforço** são configuráveis por backend (`modelo_sessao`, `esforco_sessao`; no `agy`,
  `modelo_sessao_agy` e `esforco_sessao_agy`); o padrão do Claude é o Sonnet com esforço alto.
- **O prompt é sempre o de agora.** O Claude Code grava o prompt na primeira mensagem de uma conversa e o
  repete ao retomar, até ela ser compactada, e a do leme é uma só, que vive muito: sem o
  `--system-prompt-snapshot off`, ela seguiria com as instruções da versão em que nasceu. O cache continua
  valendo entre as mensagens (`docs/medidas.md`, seção 10). Quando o prompt muda (uma versão nova, uma regra,
  uma pasta, os títulos das regras de um repositório), a primeira mensagem do processo seguinte grava o
  contexto de novo, uma vez. O CLI que não conhece a opção (antes do 2.1.267) sobe sem ela.
- **Sobe numa pasta vazia** (`<dados>/cerebro`): o que o núcleo escreve para ela (a regra do
  portão, o turno) fica na `run/`, que nenhuma ferramenta dela alcança.
- **Ela lê direto.** Read, Grep, Glob, `git` e `gh` de leitura no `Bash` (com filtros depois de um
  `|`, sem comando que abra arquivo), as leituras dos conectores de cards e Slack e as ferramentas do
  leme por MCP; as conversas antigas, só por `ler_conversa`, redigidas. Toda chamada passa pelo portão (`leme portao`, hook
  `PreToolUse`): o que escreve é recusado, o motivo volta ao modelo e aponta para `propor_*`, e
  leitura de conector contamina o turno.
- **Só o que se usa conecta.** Os outros conectores da conta saem por `deniedMcpServers` (nem
  conectam) e, por cima, por `permissions.deny`; o leme aprende a lista de ferramentas de cada um por
  `mcp_status`, sem chamar o modelo. Sem isso, a primeira chamada de um caso gravava mais de 300 mil
  tokens de cache.
- **Palavra a palavra:** com `--include-partial-messages`, o texto chega aos pedaços
  (`text_delta`) antes do bloco inteiro. O núcleo manda cada pedaço à tela (`Out::Partial`); os
  pedaços da entrada de uma ferramenta (`input_json_delta`) não aparecem. **O que apareceu como
  texto fica:** o bloco escrito antes de uma ferramenta vai inteiro à tela e a `tela.jsonl`
  (`Out::Text`), na ordem, e os passos entram embaixo. Uma linha curta antes de uma ferramenta que
  só lê («vou ler o card») sai apagada e menor, e várias seguidas viram um parágrafo; é só
  aparência: a leitura automática e a memória levam tudo. O hub do `leme serve` não guarda os pedaços para quem liga depois. Interrompido no meio
  de um bloco, o que já tinha chegado vira o texto do turno.
- **O jeito de conversar:** `diretrizes/sessao.md` descreve como um colega age (um parágrafo curto, sem
  título, também quando algo quebrou) e diz que molde de fora não vale. A sessão sobe com `--restricted`, que
  não lê as configurações do usuário: o estilo de resposta e os hooks dos plugins da conta não chegam (conferido
  no registro da sessão, Claude Code 2.1.358), e nada se acrescenta ao fim das mensagens. A flag não muda custo nem cache
  (`docs/medidas.md`, seção 5): a primeira palavra chega em ~1 s em vez de no fim da resposta.
- **O chat nunca trava (fase 4.1):** cada turno roda numa thread do núcleo, com o processo do modelo
  fora do pool enquanto roda; o motor segue recebendo mensagens. Uma mensagem para outra frente
  começa na hora, e turnos de frentes diferentes andam juntos; uma para a frente que já tem turno
  rodando começa também, ao lado (abaixo). Nenhum turno espera uma análise: ela roda fora dele e volta num turno próprio
  (`Chat::analyses`). Os `Out` do turno (`steps`, `partial`, `text`, `done`, `answers`) levam a frente dele, e o
  que corre ao lado, a frente e o número da mensagem (`geral#12`): a tela mostra cada um embaixo da mensagem
  dele. Ctrl+C, `/parar` e o botão param todos os turnos rodando e descartam a fila (a tela diz quantas
  mensagens não foram): parar não começa outro turno sozinho, nem ao sair. Com mais de um rodando, cada um
  tem o seu «parar» na tela.
- **A mensagem nova começa ao lado** (`Chat::copy`). A frente tem uma conversa só (a sessão principal). Com ela
  ocupada, a mensagem abre numa **cópia**: `--resume <principal> --fork-session --no-session-persistence`, que
  nasce com tudo o que a principal já leu, também no turno que roda, e não deixa arquivo.
  - **Quem decide se é outro assunto é a própria cópia.** A mensagem leva os pedidos em andamento
    (`requests::beside`). Se ela completa, corrige, cancela ou responde um deles, ou na dúvida, a cópia escreve só
    `[junto: <número>]`, que nunca vai à tela: a mensagem segue para quem responde aquele pedido, que a lê na
    próxima pausa, ou espera ele acabar. Se é outro assunto, a cópia já é a resposta, sem outra chamada.
  - **O fio volta à principal.** A troca da cópia se grava com a hora em que acabou, e a próxima mensagem da
    principal (e a próxima cópia) a leva no começo, com a marca de texto de terceiros que ela tiver
    (`context::unseen`).
  - **Três ao mesmo tempo** (`TOGETHER`). Sem vaga, a mensagem ainda abre uma cópia, uma por vez, que só diz de quem
    ela é (`Chat::sorts`): a correção chega a quem responde em segundos, e o outro assunto (`[junto: 0]`) espera a
    primeira vaga. A cópia também vê os pedidos que esperam na fila: a que cancela ou corrige um deles fica atrás dele
    e chega a ele assim que ele começa (`Chat::drain`), nunca a outra resposta. A volta de uma análise, a conversa de uma tarefa e o `agy`, que não copia sessão, seguem um por vez.
  - **Um pedido, uma ação.** Cada turno tem o seu arquivo e a sua trava. O que um propõe ou começa com o outro
    no ar volta ao segundo uma vez, dentro da mesma gravação do banco, para ele dizer se é o mesmo pedido
    (`actions::record`). Um «sim» curto com duas respostas por responder não começa nada sozinho: vira cartão
    (`order::open`). O «não» que ainda espera na fila, ou que uma cópia ainda lê, já segura o trabalho num cartão
    (`order::hearing`).
- **Nenhuma mensagem se perde** (`requests.rs`, a tabela `request`). A mensagem se grava ao chegar, com o
  uuid que a tela lhe deu, antes de qualquer resposta. A tela a guarda até o núcleo confirmar (`got`) e
  a manda de novo se ele cair ou o app fechar; o mesmo uuid não entra duas vezes.
  - **No meio de um turno,** a que é dele (acima) vai ao modelo na próxima pausa entre ferramentas, pelo stdin, e
    o eco do Claude Code (`--replay-user-messages`, com o uuid) prova que ele a leu. As palavras dela contam como
    as do turno (`actions::also_at`). A que ele não leu até o fim abre o turno seguinte. No `agy`, que não
    recebe mensagem no meio, ela espera o turno acabar; e também num turno que leu texto de terceiros, porque
    nele nenhum cartão sai da espera, e a mensagem do meio costuma ser uma correção.
  - **O destino.** Cada pedido termina com um: respondido, seguido, virou trabalho ou cartão, ou `espera`
    (o operador decide). Com um pedido só no turno, o núcleo tira o destino do próprio turno (propôs um
    cartão, começou um trabalho, perguntou no último parágrafo, respondeu). O pedido que o cérebro tentou passar
    a um trabalho e o núcleo recusou espera o operador, e não conta como respondido. Com vários, quem diz é o cérebro,
    com a ferramenta `destino`; o que ficou de fora o próximo turno cobra, até duas vezes, e depois fica à
    vista, esperando o operador. A pergunta em que esse turno acaba não espera por isso: aparece já.
  - **O recibo** (`Out::Fate`) diz à tela o destino e leva ao que nasceu da mensagem: um ou vários trabalhos,
    uma pesquisa, uma análise, um cartão, uma ordem da agenda, ou o trabalho que já rodava e recebeu a
    mensagem. A ligação (a tabela `born`) se grava quando a coisa nasce, com o uuid da mensagem, que também
    vai na tarefa, no cartão e na ordem (`from`). Quem liga é o núcleo, e só quando é certo
    (`order::asker`): a única mensagem do turno que traz as palavras citadas, ou a única do turno. Com mais de uma
    possível, a coisa nasce sem `from` e a mensagem fica sem essa ligação, nunca com um palpite. A mensagem levada a outra
    frente continua a mesma na tela, e a que destrava um pedido de antes («pronto, liberei») leva só ao trabalho
    que ela fez começar. O recibo muda enquanto o pedido anda, fica no histórico, e vale o último de cada mensagem.
  - **Fechar no meio não é desistir.** Ao abrir, o que ninguém leu e o que ele lia voltam à fila; o que
    derrubou o leme duas vezes, ou tem mais de 12 h, fica esperando o operador em vez de recomeçar. O núcleo
    de antes pode ainda estar saindo, então a volta se repete a cada passada. A que não chegou a começar (o
    Claude Code não subiu, a imagem sumiu) também fica à vista, com o motivo.
- **A ação aprovada também roda ao lado:** o Enter num cartão (o envio no Slack, o card, o merge, o
  trabalho) executa numa thread própria, com a sua conexão ao banco; o motor segue, e o fim chega como
  `decided`. O envio, o card e o merge viram tarefa da barra enquanto rodam («mensagem», «card»,
  «merge»), com o fim numa linha da conversa. Sair espera a ação que está no meio, para a proposta não ficar sem o resultado.
- **O arquivo de cada turno, em cada núcleo:** o núcleo abre o turno num arquivo só dele
  (`run/turno-<pid>-<frente>.json`, e com o número da mensagem no que corre ao lado) e põe o caminho em
  `LEME_TURNO` no ambiente do cérebro daquele turno; o `leme mcp` que o cérebro sobe o herda. Dois turnos ao
  mesmo tempo (da mesma frente, de frentes diferentes, ou do app e da TUI abertos juntos) não abrem, contaminam nem fecham o turno um do outro, e um
  `leme mcp` de fora não acha turno nenhum. O que a conversa guarda de um turno para o outro fica por
  sessão, em `run/conversas/<sessão>`: o turno nasce sabendo se ela já leu texto de outras pessoas.

- O `--restricted` prende o Read, o Grep e o Glob às pastas de trabalho: a `run/` e as do
  `--add-dir`. A negação de segredos (`.claude/rules/seguranca.md`) é uma regra de permissão do
  `--settings`, igual em todos os cérebros e trabalhadores.
- **O primeiro uso** (`first.rs`): sem nenhuma pasta configurada e nenhuma conversa ainda, o leme lista os
  lugares óbvios da pasta pessoal (`~/Documents/GitHub`, `~/dev`…), um nível só, e oferece as que têm um `.git`,
  a mexida mais recente primeiro (`Out::Welcome`). Até a pessoa escolher, ele não abre arquivo
  nenhum delas (a data é a do arquivo) nem lê as conversas antigas, porque sem os repositórios os arquivos
  citados ficariam na memória com o caminho errado; e a tela diz onde ele olhou. «Escolher outra» é a janela de pasta do sistema (`In::Pick`).
  «Começar» (`In::Start`) grava as marcadas no `repos.toml`, com o `dono/nome` lido do `origin` de cada uma; a que
  não é um repositório vira pasta extra. Depois o núcleo sai, e o app o sobe de novo com elas. Quem manda uma
  mensagem antes disso segue sem pastas, e a oferta some.
- **As pastas extras:** além das do `repos.toml` e da do leme, o cérebro lê as pastas que o operador
  pôs em Configurações › Leitura (`folders` no `app.toml`, com `~`). Entram as que existem e não estão
  dentro de outra; a casa do operador, ou uma pasta acima dela, não entra, porque abriria tudo o que
  ele tem (o token do `gh` em `~/.config/gh` não tem nome de segredo). A negação de segredos vale
  nelas: conferido com isca, o Claude Code nega o Read de `.env` e de `.env.local` numa pasta do
  `--add-dir` fora da `run/`, e a busca não traz o conteúdo deles. As pastas também entram na regra do
  portão do histórico (`git -C` só de leitura). Mudou a lista, o cérebro sobe de novo
  na mesma sessão, pelo `--resume`, no turno seguinte (`Pool::get` compara as pastas).
- A conversa é sempre retomada (`--resume`), mesmo dias depois; a compactação é a do CLI. No máximo 5
  processos quentes (LRU). Perto de 55 min parado, o processo morre e a sessão fica persistida
  (`--session-id`). Medido na fase 0: o
  processo aguenta mais de 70 min parado, e quem expira é o cache, de 1 h (aos 55 min o turno seguinte
  leu 6,3 mil tokens e escreveu 19; aos 70 min, escreveu 6,3 mil e leu 0). Aposentar aos 55 min libera
  a vaga, não economiza cache: passada a hora, o próximo turno reescreve a conversa inteira de
  qualquer jeito.
- Um turno que falha sem responder nem rodar nada tenta de novo na mesma sessão. Se as duas falhas
  não são passageiras (429, 529, 5xx, limite, rede, login, crédito; um 400 nunca é), o mesmo turno
  vai numa sessão nova, com as últimas trocas, e ela só é gravada se responder. A resposta atrasada
  de uma tentativa que falhou aparece mesmo assim.
- Ctrl+C cancela os turnos pelo interrupt documentado, sem matar o processo.
- **Pensar a fundo, no mesmo processo:** quando o operador pede que pense melhor, ou corrige pela
  segunda vez a mesma coisa, o modelo chama `pensar_fundo`. A primeira correção se resolve no modelo
  de sempre: o modelo forte custa várias vezes o turno. Ao ver a chamada no stream, o núcleo manda ao mesmo processo os pedidos de controle
  `set_model` (o `modelo_forte`, padrão Opus) e `apply_flag_settings` com o `effortLevel`
  (`esforco_forte`, padrão xhigh); a ferramenta, no `leme mcp`, só volta quando o turno ganha a marca
  `forte` (o CLI aceitou), então a próxima chamada do mesmo turno já sai no modelo forte, com a
  conversa inteira. No fim do turno, o processo volta ao modelo e ao esforço da frente, e a mensagem
  seguinte leva a linha `chat::THOUGHT`: o cérebro decide se o fio continua difícil e pensa a fundo de
  novo, ou responde no modelo de sempre. Medido no Claude Code 2.1.350: a troca leva milissegundos e
  não sobe processo; o `effortLevel` se soma ao `--settings` (o portão e os segredos negados
  continuam); o modelo novo escreve o cache dele uma vez, e a volta lê o cache que o modelo da frente
  já tinha. O registro `turn` do log guarda os modelos que responderam (`models`) e `forte`. Na tela,
  só o passo «pensou a fundo» na linha do pensamento: a resposta é do leme, sem falar de modelo.
- **Conferir com os comandos do operador:** `[[verificar]]` no `config.toml` (nenhum por padrão)
  lista comandos de conferência, cada um com nome, o comando inteiro em lista (sem shell), o
  ambiente, a extensão do arquivo e o prazo. Com a lista, o cérebro ganha a ferramenta `verificar`
  (`verify.rs`): manda o nome e o texto (a consulta), o `leme mcp` grava o texto num arquivo novo
  0600 dentro de uma pasta 0700 da `run/`, troca `{arquivo}` no comando por ele, roda com o prazo e
  devolve a saída redigida e com teto; a pasta some no fim. Nome fora da lista, texto que cita um
  arquivo de segredo (`.env`, chave), texto com `\` para o `psql` e chamada fora de um turno do
  operador são recusados. Com texto de terceiros na conversa, ela vira um cartão (`conferencia`, T1) e
  roda com o Enter; a saída vira o resultado de uma tarefa, que a mensagem seguinte leva ao cérebro. A
  ferramenta
  de comandos do cérebro continua só com o `git` e o `gh` de leitura: a consulta tem `;`, `<` e `>`, que
  o portão do histórico recusa, e o cérebro não escreve arquivo. O que volta de um banco pode ser
  texto de outras pessoas: o turno fica contaminado.
- **A análise na pasta** (`sessions.rs`), **só no `agy`** (no Claude Code o que ela fazia é um trabalho): um pedido que exige rodar ou testar algo dentro de um
  repositório do `repos.toml` (ler código e escrever uma consulta, o leme faz na própria conversa) vai a uma sessão do Claude Code aberta na pasta dele, com o CLAUDE.md, as regras, as
  skills, os plugins e os conectores de lá. O cérebro chama `abrir_analise` (repositório, assunto,
  briefing e as palavras do operador) e segue o assunto com `seguir_analise`; a ferramenta volta
  na hora, e a conversa segue livre. Quando ela acaba (até 12 min), o núcleo abre outro turno **do mesmo
  pedido**, com as palavras do operador que a pediram, o que ela trouxe e a marca de texto de terceiros, e
  é nele que o cérebro responde na voz do leme. O resultado fica gravado na tarefa até essa resposta
  chegar: fechar o leme no meio não o perde, e, se o Claude falhar nessa hora, ela volta depois do próximo turno
  que der certo (até duas vezes). A que o operador parou não abre turno. Na linha do pensamento, só o passo «trabalhou numa análise no
  <repositório> (tempo · custo)»; no `/custo`, as análises contam à parte (o registro `sessao` do log).
  - **Por que stream-json num processo quente, e não `claude --bg`:** a conversa é de ida e volta,
    e o `--bg` pediria parar e retomar a cada mensagem. Medido no Claude Code 2.1.350, numa pasta
    não confiável e com o modo da conta (auto): o processo frio responde em 3,9 s, uma ida e volta
    quente em 3,4 s, e o `--resume` de um processo parado lembra a conversa e lê o cache (1,1 s até
    o `init`, 2,2 s até o resultado). O dono da conversa é um processo `leme sessao <id>` destacado
    (grupo próprio), que sobe o `claude -p --input-format stream-json --output-format stream-json
    --replay-user-messages` na pasta, com `--session-id` na primeira vez e `--resume` depois, o
    modelo e o esforço fortes, o teto (`--max-budget-usd`, o que falta do teto da análise) e os
    segredos negados no `--settings`. As permissões são as da conta e as da pasta; nenhuma flag que
    as desliga.
  - **O pedido e a resposta** passam por arquivos 0600 na pasta 0700 `sessoes/<id>/`
    (`pedido-<n>.json`, `resposta-<n>.json`); o dono bate o coração no `vivo` a cada segundo, e
    com a marca atrasada (a máquina carregada) vale o processo dele, para não dar por morta quem trabalha. A
    primeira mensagem leva as palavras do operador, o briefing do cérebro, o cartão da frente e como
    trabalhar (analisar e testar localmente sem pedir; nada de PR, commit, push, mensagem, card ou
    ambiente de cliente; terminar com o resultado e o que não foi verificado). O que o operador diz
    enquanto ela trabalha (`seguir_analise` com ela ocupada) vai pela mesma entrega do «dizer ao trabalho» (`tasks::Delivery`, a mesma
    do trabalhador de pesquisa), na próxima pausa entre ferramentas.
  - **O ciclo:** a tabela `session` (frente, repositório, conversa, assunto, estado, última
    atividade, custo, idas e voltas) guarda cada uma. Parada `idle_min` (Configurações, padrão
    15 min), o dono pede um resumo, grava-o como rodada da frente (a memória o acha depois) e para;
    a conversa fica para o `--resume`. A mensagem do assunto, ou o «retomar» da barra, sobe o dono
    de novo. O dono para também quando o núcleo do turno some (o app fechou), sem resumo, e a análise
    fica para retomar. «encerrar» tira da barra e da linha do cérebro.
  - **Os tetos:** por análise e por dia (o log do mês), com aviso a 80%, e `max_alive` abertas ao
    mesmo tempo; para abrir mais uma, a parada há mais tempo para, e se todas trabalham a chamada é
    recusada.
  - **Segurança:** só num turno aberto pelo operador e com as palavras dele (`actions::asked`); a
    resposta da análise contamina o turno, porque ela lê conectores e a web. Aberta ou guiada de uma
    conversa contaminada, ela roda sem a web dali em diante.
- Medidor de cache: um salto em `cache_creation` acende o alerta «cache quebrou» (flags, MCP ou
  versão mudaram).
- **O custo do turno:** o `total_cost_usd` do `result` soma todos os turnos do processo e recomeça do
  zero num processo novo, mesmo com `--resume` (medido, `docs/medidas.md`, seção 7). O turno custa a
  diferença para o anterior do mesmo processo; o registro `turn` do log traz os dois (`cost`, o do
  turno, e `total`, o do processo). Os registros sem `total`, de antes de 15/12/2026, trazem em
  `cost` o total do processo.

## As regras de trabalho

Como o operador quer os trabalhos, as análises e as pesquisas que o leme abre. As padrão vêm no código
(`rules::STANDARD`): um trabalho por PR, cada trabalho na sua cópia dentro do repositório, modelo e
esforço ditos por tipo, e o leme limpa o que abriu. O operador muda, desliga, acrescenta e volta ao
padrão pela conversa ou em Configurações › Regras.

- **Onde fica.** `regras.toml` guarda só a diferença: o id de uma padrão com o texto dele, as
  desligadas, as regras só dele e o modelo e o esforço que ele escolheu por tipo. Uma versão nova
  troca as padrão sem tocar nas dele. Se o arquivo não se lê, valem as padrão no texto, nenhuma troca
  grava por cima, e o núcleo não limpa nem escolhe a cópia sozinho.
- **Onde entra.** No prompt da conversa (`rules::for_chat`), com o id de cada uma, e no briefing de todo
  trabalho, análise e pesquisa (`rules::for_work`): a análise e a pesquisa, que só leem, levam os
  modelos e as que são só do operador, e a pesquisa na web, nenhuma, porque o texto dele pode ter nome
  interno. O processo da conversa que já está de pé recebe a lista na mensagem seguinte à mudança, uma
  vez, sem subir de novo. A conversa retomada a recebe na primeira mensagem de cada processo, porque a
  lista que ela já recebeu vence a do prompt (`docs/medidas.md`, seção 10).
- **O que o núcleo garante, no texto padrão.** O modelo e o esforço vão na linha de comando. A cópia: o
  trabalho sobe com `claude --bg --worktree <nome>`, que a cria em `.claude/worktrees/<nome>` a partir
  da branch principal do remoto, e a pasta entra no `.git/info/exclude`. O repositório que fala de
  worktree nas instruções dele segue o jeito dele. A limpeza (`agents::sweep`, a cada 10 min): o
  trabalho que acabou, com o PR mergeado ou fechado, ou um dia depois sem PR (ou com um que já estava
  fechado quando se soube dele, porque pode ser só uma citação), sai com `claude rm`, e
  com ele a cópia e a branch local, só se não há arquivo sem commit e o último commit está no remoto. O
  estado dos PRs vem do número de cada um, porque a pasta pode estar na branch de outro, e a sessão que
  o operador pôs para rodar de novo fica.
  A conversa dele fica no disco, e o operador ainda escreve a ele: a cópia que o leme pediu volta ao mesmo
  lugar, a partir da principal do remoto, e o trabalho acorda nela. Se o git não a cria, ele não acorda, e
  a mensagem volta com o motivo. A exceção é o trabalho que criou a própria cópia, do jeito do
  repositório: ele acorda na pasta em que começou, a do operador, com o aviso de criar outra cópia antes de
  mudar algo. A mensagem que chega durante a limpeza espera por ela, e só um núcleo limpa cada trabalho.
  A sessão que já saiu volta com a ferramenta da entrega e a cobrança dela, que o CLI não guarda. Um trabalho
  de antes desta versão fica como está.
- **Com o texto do operador,** o núcleo sai do caminho nessas duas, porque não sabe o que o texto pede,
  e quem segue a regra é o trabalho. A tela diz isso ao lado da regra. O briefing tira das diretrizes o
  que diria o contrário e avisa que a regra dele vence.
- **Desligar guarda o texto** (`desligadas`): ligar de novo o traz de volta, e só «voltar ao padrão» o
  apaga.
- **Só o operador muda.** Na tela, direto; pela conversa, `mudar_regra` exige as palavras dele no turno
  e vira sempre um cartão com Enter, porque a regra fica valendo e vai em todo briefing. Uma regra não afrouxa nada: os níveis, o Enter e os portões estão no
  código, e o texto dela nunca os alcança.

## Rota

Há uma conversa só («geral»). `@frente` no começo da mensagem leva a uma frente que existe, e ela
segue por 30 min; `/mover` e `/frente <nome>` também. A mensagem que ainda espera na fila é ela mesma que o `/mover`
leva; mandada de novo, seriam dois pedidos iguais. Nada de voto de entidades, margem de BM25 ou
abertura de assunto: cada camada entre o operador e o modelo perdia o fio sem avisar (o voto de um
link ou de uma palavra só mandava a mensagem para uma frente sem a conversa). A conversa de uma
tarefa aberta (`/abrir`) é uma frente efêmera.

## Ações

Os níveis T0–T3, o turno contaminado, o «nada fora de um pedido» e o Slack estão em
`.claude/rules/seguranca.md`. Os executores:

- **Trabalho num repositório:** `claude --bg --name "leme · <nome>" --model <m> [--effort <e>]
  <prompt>` na pasta do `repos.toml`, e só essas flags: o modo de permissão é o padrão da conta, e o
  trabalho segue o `CLAUDE.md` e as regras daquela pasta, inclusive o fluxo de worktree. O ambiente
  do Claude Code em que o leme roda não passa (as variáveis `CLAUDE*`, fora o `CLAUDE_CONFIG_DIR` da
  conta). O prompt só manda ler o briefing, um arquivo 0600 em `agentes/<quando>-<nome>.md` com o
  pedido, o cartão e os fatos válidos da frente, os itens da rotina «Delegar a um agente em
  background» (`diretrizes/`), a regra de T2 e T3 só com ordem explícita (que o núcleo garante, em «As
  travas de um trabalho») e como pedir uma decisão:
  terminar a vez com a pergunta, curta, numa mensagem só. O modelo e o esforço vêm do tipo da tarefa
  (`tipo`: entender, planejar, implementar, revisar; padrão implementar), pela tabela medida na fase
  4 (`config::TASKS`, `docs/medidas.md`, seção 6) com o `[tarefas.<tipo>]` do `config.toml` por
  cima, ou do que o operador pediu. É T1 e só começa pedido pelo operador: o cérebro cita em `ordem`
  as palavras dele no turno, e o núcleo confere (`order::work`; as condições estão em
  `.claude/rules/seguranca.md`, «Quando a palavra do operador basta»). Sem isso, a ferramenta recusa e
  nada vira cartão: a ideia do leme é uma frase de oferta no fim da resposta. Com texto de
  terceiros na conversa, começa direto só a ordem completa dele (`order::his`: uma leitura à parte, sem
  ferramentas, que vê só o que ele escreveu), com as palavras dele como pedido e o que o cérebro escreveu como
  contexto não conferido; o resto vira cartão com o briefing e o Enter. O que um impedimento de fora segura (a pasta fechada, o
  CLI que falhou) também fica num cartão, que é o pedido esperando: o núcleo o lembra ao cérebro a cada
  mensagem (`order::reminder`), e só o cérebro, ou o Enter, o começa. O evento `trabalho` («comecei «x» no
  dono/repo», a frente) vai ao livro e à conversa, e o trabalho vira a tarefa
  `tarefas/trabalho:<id>.json`, com o id curto do CLI (`cli`), a conversa (`conversa`, o
  `sessionId`) e a pasta guardados só no arquivo. O vigia (`agents::watch`, uma thread do núcleo, no
  app e na TUI; `agents::refresh` no `leme tarefas`) relê a lista do CLI a cada 3 s só enquanto há
  um trabalho que não acabou, acha os do leme pelo id curto e copia para a tarefa o estado, a linha
  ao vivo e, quando ele para numa pergunta, a pergunta. Quando acaba, grava o resultado: a última
  mensagem como texto e um resumo de duas linhas de um Sonnet com esforço médio e nenhuma ferramenta
  (`--tools ""`), que só lê a mensagem no prompt. A trava do sistema em `<id>.fim` garante um
  resumo só com o app e a TUI abertos. O resultado vai como texto de terceiros (o trabalho pode ter
  lido a web, o Slack ou um card), então o turno que o recebe fica contaminado. O trabalho que
  fica um minuto seguido fora da lista (`claude rm`), ou nela sem processo, vira `parado`: uma
  listagem ruim, ou a sessão que acaba de acordar, não é o fim dele. Se o Claude Code não confia na pasta (`Workspace not
  trusted`), nada começa e o leme diz ao operador para abrir `claude` nela uma vez. Clonar é outra
  ação.
- **Melhorar o leme** (`src/improve.rs`): é um trabalho no repositório do próprio leme, achado entre os do
  `repos.toml` pelo nome do pacote. O que muda: sempre cartão, com a frase do que muda e a foto que o operador
  mandou; o briefing leva a cena (as últimas falas da tela, escolhidas pelo núcleo) e o pedido até o merge, sem
  o cartão nem os fatos da frente; e uma trava confere o que sai (`.claude/rules/seguranca.md`). Sem o
  repositório nas pastas, o cérebro só anota a reclamação, em uma frase.
  - *Por que não um tipo novo de ação:* o cartão, a barra, a pasta por liberar, a conversa e a conferência já
    são os do trabalho; um tipo à parte repetiria tudo isso para trocar um título.
  - *Por que a trava compara com a principal:* só o `proibidos.txt` não conhece o cliente de hoje, e recusar
    toda palavra da cena travaria o trabalho. O nome que a principal já tem é público; o que ela nunca teve e
    está na cena veio dela.
  - *Por que um `gh` na frente do verdadeiro:* ler o texto do comando não basta, porque o corpo do PR pode vir de
    um `$(…)`, de um pipe ou de um script; recusar tudo isso travaria o jeito comum de abrir um PR.
  - *Medido* com o Sonnet 5.6 (20 frases curtas, com e sem foto): 8 de 8 sobre o leme viraram o cartão, 7 de 7
    sobre outra coisa não viraram, as 2 sem pista viraram «É no leme ou na loja?», e as 3 sem o repositório do
    leme nas pastas foram só anotadas. A trava, com o push de 14 PRs reais do leme repetido contra uma conversa
    inventada, deixou passar 12; os recusados foram um ícone novo fora de `docs/` e uma palavra do título técnico
    do commit, que na medida fez as vezes da frase do cartão.
- **A conversa com um trabalho:** o que o operador escreve na conversa dele, com ele rodando, parado
  numa pergunta ou já acabado, vai a ele sem cérebro (`tasks::tell`), e o que ele responde volta à mesma
  conversa. Ela fica em `tarefas/<id>.dizer.json`, na ordem: as mensagens do operador e as respostas do
  trabalho (`from`, o uuid da linha no transcript). Das falas dele entram a que responde a uma mensagem
  e a que fecha a vez; o «vou olhar», os passos e o que ele diz ao leme (a cobrança do recibo, a conferência
  que devolveu) ficam fora, na linha ao vivo ou nos bastidores. O app a recebe inteira a
  cada mudança (`Out::Talk`). Quem já tinha acabado (pronto, parado ou com falha) e só responde, sem
  usar ferramenta, volta ao estado em que estava, com o resultado de antes. O núcleo que cai e volta reabre a conversa que estava
  aberta, para o texto que ficou na caixa ir ao mesmo trabalho. O «A fundo» e as
  imagens da caixa não vão ao trabalho: esperam a volta à conversa principal. A ferramenta
  `dizer_ao_trabalho` do cérebro põe a mensagem na mesma fila, só com as palavras do operador no turno
  (`actions::asked`).
- **A entrega ao trabalho** (`agents::deliver`, a cada 1 s): o Claude Code não deixa outro programa
  escrever numa conversa em background, então o leme a para (`claude stop <id curto>`) e a acorda com
  a mensagem (`claude --bg --resume <conversa> <texto>`), **sem nenhuma outra opção**. Medido no Claude
  Code 2.1.355: assim ela volta com o mesmo id, o mesmo modelo e o mesmo esforço, em ~0,6 s; com
  qualquer opção, até o `--name`, o CLI abre uma cópia com outro id e o modelo padrão da conta. A cópia
  também sai quando se retoma antes de o processo de antes fechar, o que leva ~2 s depois do `stop`, com
  ele já fora da lista; o leme espera por isso. Rodando,
  a hora é a pausa: o fim do transcript sem `tool_use` sem `tool_result` (fora dos subagentes).
  Mandada e parada logo em seguida, a mensagem some do CLI; por isso ela só fica `read` quando aparece
  no transcript, a seguinte espera a anterior chegar e ser respondida, e a que não aparece em 2 min
  volta ao operador com «tentar de novo». Se era a resposta a uma pergunta, a pergunta reabre na
  conversa principal com o motivo e as opções; enquanto a resposta está na fila, a pergunta diz
  «entregando…» e não aceita outra. O texto cru do erro vai para o stderr, nunca para a tela.
- **Quando a vez dele acabou:** o CLI às vezes deixa `working` em quem já respondeu. O que decide é o
  processo ocioso (`status: idle`; com algo em segundo plano, ele diz `busy`) e a última mensagem fechada
  depois da do operador: aí o trabalho está pronto, ou esperando, se ela termina numa pergunta.
- **O que a lista diz no meio disso não vale:** enquanto leva a mensagem, a tarefa fica `acordando`, e a
  lista pedida antes de o trabalho acordar é ignorada. A hora de começo que o CLI dá não entra na
  conta: a da sessão que continua é a de antes.
- **A gravação de uma tarefa** (`tasks::edit`) relê, muda e troca o arquivo com a trava do sistema em
  `<id>.trava`: o vigia do app, o da TUI, o MCP e a entrega mexem na mesma tarefa, e a leitura velha de
  um apagava o que o outro acabara de gravar.
- **A pergunta** sai da última seção da mensagem do trabalho: o último parágrafo com «?», sem código,
  apêndice nem P.S.; sem «?», o que o CLI diz que falta (`needs`, em `jobs/<id>/state.json`) e, sem
  isso, a seção final. Inteira, como a mensagem. Cada pergunta nova grava o seu evento, mesmo com a
  conversa do trabalho aberta; o bloco que espera mostra sempre a de agora, como as opções.
- **O pedido conferido** (`src/contract.rs`, `docs/protocolo.md`): o trabalho nasce com o pedido em itens
  (`<id>.contrato.json`), uma ferramenta do leme para entregar (`mcp__leme_contrato__entregar`) e um hook
  `Stop` que cobra a entrega. A entrega é o recibo para a máquina (os itens, com a prova ou o que falta);
  o que o operador lê é a última mensagem do trabalho, escrita como ele fala. Quando ele para, o núcleo
  não leva o resultado direto: `agents::close` espera o que passa sozinho, confere com um revisor que só lê
  (o modelo da pesquisa, até US$ 0,40), devolve o que viu que falta (até 2 vezes, e antes se nada mudou) e
  só então leva ao operador a mensagem ou a decisão que é dele. A conferência não fala com ele: o que não
  deu para conferir fica no registro, e o item não aparece como feito. O revisor pode baixar o que o trabalho
  declarou, nunca subir: o item que ele diz «em parte» ou «não feito» falta, com o motivo que ele deu, e, com uma
  decisão dele pendente, o trabalho fica em «precisa de você». Um pedido de várias etapas vai inteiro nos
  itens; a etapa marcada para depois (outro PR, no mesmo repositório) fica no pedido do primeiro trabalho, à
  vista, e `agents::next_stage` abre o trabalho dela quando tudo o que veio antes está feito. O que não entrou e o
  cérebro não previu, o próprio trabalho declara na entrega (`etapas`). Não começa sozinha a escrita numa conversa
  com texto de outras pessoas, a declarada pelo trabalho, a que tem uma pergunta pendente ou um «não» ou «espera»
  dito na conversa do trabalho, nem a de uma melhoria do leme: ela fica à vista, o trabalho não diz «pronto», e o
  botão «Começar a próxima», com o texto dela, abre um trabalho novo só para ela, que leva as outras. Pedi-la na
  conversa usa esse mesmo caminho, em vez de abrir outro trabalho (`order::asked_stage`). «Pedir o que
  falta» é só dos itens do trabalho que acabou. A abertura vai ao log de ações, e a marca gravada antes dela (`Contract::abrindo`) impede que um leme que fechou no meio
  abra dois ou perca a etapa. Um «não» na conversa principal só a segura se o modelo o repassar ao trabalho. Se o trabalho devolvido não volta, a
  conversa dele diz o que ficou sem fazer. Uma vez sem item nenhum não se confere. O item que já chegou a ele fecha (`Contract::close`): o pedido
  seguinte é conferido sozinho, e o que ficou de fora só volta se ele o citar numa mensagem que peça algo: só
  perguntar («por que não rodou?») não pede. Quem não escreve nada ao operador ganha a frase de que terminou sem
  resposta, e a pergunta que está na entrega só deixa de ir junto se uma linha da mensagem já termina em «?». Alternativa vista e
  recusada: um teto de palavras cobrado pelo núcleo, com campos separados na entrega. Deixava o texto
  curto e o modelo com cara de formulário; o briefing diz como falar. Enquanto isso a tarefa segue `rodando`, com a linha do que o leme faz. O que
  ficou de fora termina em «pronto em parte» (o estado `sem conclusão`), com o item e o motivo. Dali, o
  operador pede o que falta (`Task::rest`, só os itens, que são do pedido: o motivo é texto do trabalho e não
  volta a ele como palavra do operador), pelo caminho de toda mensagem, ou o deixa como está (`In::Dismiss`
  grava `Task::left`, o fim de que ele fala: rodou de novo, não vale mais). Tudo sai
  do disco: com o app fechado no meio, a passada seguinte refaz. Um trabalho começado antes desta versão
  não tem o pedido em itens e termina como antes. No AppImage, que se monta numa pasta que some com o
  app, o servidor e o hook usam uma cópia do núcleo em `<dados>/bin/`.
- **Os arquivos de um trabalho** são os dos commits que ele fez desde que começou (sem os que vieram do
  remoto ou de um merge) e os que estão por commitar e mudaram depois disso. A trava das dependências e
  o que o build gera ficam no fim da lista e fora do total. **Os PRs** são os que o pedido cita e os que
  ele abriu: os da branch dele e os que ele cita, criados depois do começo.
- **Dizer a uma pesquisa que roda (fase 5):** a mensagem entra na mesma fila, com a trava
  `<id>.dizer.trava`, até 20 por ler, de até 8000 caracteres, redigidas; editar ou tirar (`In::Told`)
  só vale até ela sair. Na pausa, as que esperam saem juntas num texto só («O operador diz, no meio do
  trabalho: …»), marcadas `sent`, e viram `read` quando chegam. A pesquisa, que roda em stream-json,
  recebe a mensagem como `user` no stdin, com um uuid: o CLI a põe na fila e a entrega depois da
  ferramenta que roda, e o eco (`--replay-user-messages`, `isReplay` com o mesmo uuid) é a prova de
  leitura; se o turno acaba antes, o leme segura o fim e ela responde num turno novo.
- **Parar:** `/parar <id>` (o «Parar» da ficha) e a ferramenta `parar_tarefa` do cérebro,
  só com as palavras do operador no turno. A pesquisa recebe `<id>.parar` e devolve o que tinha; o
  trabalho, `claude stop` e o estado `parado`. Card, mensagem e merge aprovados não se param no meio.
- **Publicar a versão** (`src/release.rs`): T2, só no repositório do leme. A ferramenta `propor_versao` anota o
  pedido em `versao.json`, e uma thread do núcleo lê o GitHub (a última release, o que entrou na principal, os
  testes), pede as notas a um modelo sem ferramenta e propõe o cartão. O Enter cria a tag anotada pela API, com
  as notas na mensagem, e a mesma thread acompanha o workflow pela tarefa `versao`. O cartão também nasce
  sozinho quando o PR de um «Melhorar o leme» entra na principal. A versão fica pronta quando o Linux sai; o
  Windows entra depois na mesma release, e a linha final diz se entrou. Enquanto só falta ele, o próximo cartão
  não espera.
  - *Por que as notas na mensagem da tag:* a release nasce já com elas, num passo só. Editar a release depois
    (`gh release edit`) é um segundo passo que pode falhar calado, e um `CHANGELOG.md` pediria um PR antes de
    cada versão.
  - *Por que a API, e não `git push` da tag:* não mexe no clone, que várias sessões usam, e não depende do
    remoto nem da credencial do `git` da pasta.
  - *Por que consultar, e não `gh run watch`:* a consulta retoma depois de o leme fechar, e não segura um
    processo.
- **Card:** T2, sempre cartão com o texto e o quadro exatos e o Enter. Não há mapa de quadros: o
  modelo escolhe o quadro a cada pedido, pelos quadros que existem agora (lendo o conector) e pela
  memória (`recall`: onde cards parecidos foram parar e os quadros que o operador trocou), e o
  `motivo` da proposta é o raciocínio que o cartão mostra (por que este quadro, e qual era a
  alternativa). Sem um quadro claro, ele pergunta numa frase. A coluna só vai quando ele pede uma;
  sem ela, o card nasce na coluna de entrada do quadro. O operador troca o quadro no cartão antes do
  Enter (`q <quadro>`, ou o botão «Trocar quadro» do app, que mostra em botões o de agora, a alternativa e
  aqueles em que ele já criou card, `cards::boards`, e «Outro…» para escrever o nome): a proposta continua pendente, sem a
  coluna, e pede o Enter de novo. Dois `claude -p` Sonnet com esforço médio pelo `worker::run`, como no Slack: o
  escritor só com a ferramenta de criar do conector de cards da conta, e o portão só deixa passar o
  quadro e o texto aprovados, uma vez; o leitor só com a de ler, que relê o card criado e confere o
  quadro e o texto. O card criado (o quadro, o título e o motivo) e a troca de quadro (como do
  operador) viram rodadas da memória, no log e no banco, que o `recall` acha depois. O `cards.toml`
  privado diz só o conector: as ferramentas e o argumento do texto; sem a de criar e a de reler, o
  cérebro não vê `propor_card`. **Ler cards** é T0 e direto: as ferramentas de leitura do
  `cards.toml` (`leitura`) entram na sessão, sem trabalhador no meio; o que volta é texto de
  terceiros e o turno fica contaminado.
  **Mapear antes:** o card de um problema relatado (um fio, um print) sai do que o leme achou no
  código, não do fio repetido. A descrição do `propor_card` pede a investigação (o produto e o repositório pela imagem e
  pelo fio, uma análise lá, a causa geral, onde mais se repete) e trata a explicação do fio como o
  caso que alguém viu. Uma trava leve no núcleo garante o pedido explícito: quando a mensagem do
  operador pede para mapear antes («mapeia», «investiga», «olha antes», «descobre», «causa raiz»,
  «mapear o …»), o `propor_card` de um turno sem leitura de código (Read, Grep, Glob ou Bash do
  cérebro, que o núcleo anota ao lado do turno) e sem análise volta com «mapeie antes: abra uma
  análise no repositório da tela». A trava só vale com esse pedido, porque um card de assunto sem
  código (o resumo de uma reunião) não tem o que mapear, e «mapear» sozinho não conta, porque pode
  ser o nome do quadro.
- **Merge (T3):** `gh pr merge <n> --repo <dono/repo> --merge --match-head-commit <sha>`, com o head
  que o cartão mostrou. O cérebro só propõe com a ordem do operador no turno (`ordem` conferida na
  mensagem); o núcleo só aprova com o nome do PR digitado (`dono/repo#n`), venha a aprovação da TUI,
  do app ou de uma linha; e, na hora, confere de novo que o PR está aberto e no mesmo head. Depois do
  merge, relê o PR e só diz «mergeado e conferido» com ele `MERGED`. Um T3 não se edita.
- **Pesquisa (`aprofundar`):** um `claude -p` com o modelo da tarefa «entender» (Sonnet e alto;
  `modelo_fundo` e `esforco_fundo` do `config.toml` trocam; marcada como complexa pelo cérebro, o
  modelo forte), sem memória e sem escrita: Read, Grep e Glob nas pastas dos
  repositórios que a pergunta envolve e na do leme, o histórico delas e o GitHub (`git` e `gh` só de
  leitura, pelo portão do histórico de `.claude/rules/seguranca.md`), nenhum MCP. Quando a pergunta
  pede a web, só WebSearch e WebFetch, sem pasta nem GitHub; o que é do código o cérebro lê e junta.
  Numa conversa contaminada, a pesquisa com a web vira um cartão (`pesquisa`, T1) e começa com o Enter,
  a não ser que a pergunta seja a que o operador ditou.
  O cérebro lê o mesmo histórico, pelo mesmo portão, dentro do
  turno: uma pergunta sobre um PR ou uma branch se responde em segundos, sem tarefa. O cérebro o chama sozinho quando a pergunta pede ler muito código ou docs, juntar
  fontes ou raciocinar em vários passos, ou quando a memória voltou fraca; o operador força com
  `/fundo`. Um teto de custo por chamada (`teto_fundo_usd`, padrão US$ 1, e US$ 6 na complexa, pelo
  `--max-budget-usd`):
  passou dele, o trabalhador para e o resultado diz o que ele tinha. **Roda em segundo plano (fase
  4.1):** o `leme mcp` grava a tarefa em `tarefas/<id>.json` e sobe `leme pesquisa <id>`, solto do
  cérebro, e a ferramenta volta na hora; o turno fecha. O título da tarefa é o que o cérebro
  passa em `titulo`; sem ele, um Sonnet com esforço médio e sem ferramentas o gera ao lado da pesquisa, nunca o começo da
  pergunta. O processo grava o andamento ao lado da tarefa: a narração do trabalhador entre uma
  ferramenta e outra («agora vou ler o PR») é a linha ao vivo dela. No fim, grava o estado (`pronto`,
  `parado` com o que tinha, `falhou`), o texto (só a resposta final, o `result` do fim ou a última
  mensagem, sem a narração e sem a linha do modelo; o modelo, o tempo e o custo ficam no passo do
  turno e no detalhe da tarefa) e um resumo de duas frases tirado do próprio texto (a «Resposta
  direta», sem outra chamada de modelo). A pesquisa que não concluiu diz isso na primeira frase
  («Não deu para concluir: …», o que faltou e o próximo passo), e o resumo também. `/parar`
  e Ctrl+C param as pesquisas do núcleo (o arquivo `<id>.parar` leva o interrupt documentado); o
  núcleo que a pediu fechado, ela para sozinha. O custo vai ao log como `fundo`, com a tarefa. O
  cérebro lê o texto inteiro pela ferramenta `tarefa(id)`, só de leitura.
- **Slack:** leitor e enviador separados, pelo conector da conta. Cada trabalhador sobe com só as suas
  ferramentas em `--allowedTools` (o resto é negado por `--permission-prompts none`) e um portão: um
  hook `PreToolUse` (`--settings`) que roda `leme portao` e confere cada chamada. O do enviador só
  deixa passar a entrada aprovada, uma vez. A conferência no destino é do leitor. Passou do teto,
  foi parado ou terminou sem texto, o leitor devolve um erro claro ao cérebro, nunca uma resposta
  vazia.
- **Só o conector do trabalhador:** um trabalhador com conector (o Slack, o card da fase 4) carregaria
  todos os conectores da conta (medido: 1.057 ferramentas e ~978 mil tokens gravados no cache na
  primeira chamada). O `worker::run` nega no `--settings` todo servidor MCP da conta que não é o das
  ferramentas da regra (`mcp__<servidor>`), pela lista em `run/conectores.json`: o núcleo a refaz em
  segundo plano ao subir (`claude mcp list`, ~13–22 s), e cada trabalhador soma a ela os nomes do
  `init`, que traz também os negados. Sem a lista, ou sem o conector nela, o trabalhador espera o
  `claude mcp list` uma vez; se o conector ainda faltar, não sobe. Dentro do servidor liberado, as
  ferramentas que a regra não pede também vão negadas, pelo nome inteiro
  (`mcp__<servidor>__<ferramenta>`), a partir do `tools` do `init` das rodadas anteriores, em
  `run/ferramentas.json` (um conector de cards tem ~270): a primeira rodada com um conector sobe com
  todas as ferramentas dele, as seguintes só com as da regra. As listas ficam só nos dados.
- **O pedido só vai com o conector conectado:** o `claude -p` com entrada em stream começa o primeiro
  turno sem esperar os servidores MCP (em 16/12, o leitor de cards rodou sem o conector, que levou
  ~2 s para subir, e respondeu que não tinha ferramenta). O `worker::run` pergunta o estado
  (`mcp_status`, o pedido de controle do stream, como o interrupt) a cada 0,5 s e só manda o pedido
  quando os servidores das ferramentas da regra estão `connected`; em 60 s sem isso, devolve «o
  conector … não conectou a tempo» sem rodar turno. O `init` confere de novo: servidor fora do ar
  nele, o trabalhador para antes da resposta, com o mesmo erro.
- **Um caminho só para todos:** cada executor é um tipo de trabalhador do mesmo `worker::run` (o
  modelo, o esforço, o teto e o prazo) com uma regra do portão (as ferramentas, as pastas, a entrada
  aprovada). O card da fase 4 entra por ele. O trabalho num repositório não: roda como uma sessão
  comum do CLI, com o modo de permissão da conta.

Eventos: `gh` a cada 5 min, numa busca GraphQL só (os merges, e o CI, o review e o conflito dos PRs
abertos, em «O vigia do GitHub» abaixo); `claude agents --json --all` a cada 3 s enquanto há
um trabalho do leme que não acabou (~50 ms por leitura, sem modelo); cards só sob demanda.

### As travas de um trabalho

Um trabalho roda com o modo de permissão da conta, sem ninguém olhando. Estas travas (`src/outward.rs`)
impedem que ele faça, sem o operador ter pedido, o que outras pessoas veem ou o que é difícil de desfazer.
São o mesmo portão das outras sessões (`leme portao`, um hook `PreToolUse` no `--settings`), com a regra
em `tarefas/<id>.portao.json`. Valem também para os subagentes dele, e ao acordar: o Claude Code relê o arquivo de
opções, e o leme o regrava antes.

**O que ele não faz sem o pedido:** merge; escrita na branch principal; release, tag no remoto e publicação de
pacote; deploy; escrever, apagar ou mover por um conector; mudar as configurações ou os segredos de um repositório.
Os arquivos de segredo ele não lê, como na análise.

**O que segue sem pergunta:** editar, testar, criar branch, subir a branch da tarefa, abrir e atualizar PR, comentar
nele, rodar de novo o CI, e ler card, PR, Slack e log.

**De onde vem a permissão.** Das palavras do operador, lidas pelo núcleo (`outward::hear`) no pedido e em cada
mensagem dele ao trabalho, com a ação e o alvo (`pode`, no contrato). O briefing que o cérebro escreve, os itens e o
que uma ferramenta devolveu não liberam nada. No cartão «Melhorar o leme», a permissão é a do cartão: o merge do PR que o
trabalho abrir, a não ser que o operador o proíba no pedido ou na frase, e aí o cartão diz que vai só até o PR.

«Faz o deploy» é uma ordem e também uma descrição («o CI faz o deploy»), e nenhuma regra de leitura separa as duas
sempre: duas revisões furaram uma gramática feita para isso. Então só estas frases liberam, inteiras, e o resto não
se interpreta:

| Ele diz | O trabalho pode |
|:-|:-|
| «…leva até o merge» (ou «segue», «vai»), no começo ou no fim da frase | o merge do PR que ele mesmo abrir naquele repositório |
| «faz o merge», «pode fazer o merge» ou «mergeia», no começo da frase | o mesmo |
| «…abre o PR e faz o merge» (ou «faz merge», «mergeia»), no fim da frase, depois de «e» ou vírgula | o mesmo, e nunca um PR citado |
| «faz o merge do #12», «mergeia o PR #12» | o merge do #12, e só |
| «sobe em homologação», «faz o deploy em produção», e nada mais na frase | o deploy naquele ambiente |
| «faz o merge com bypass», «pode dar bypass» (também «no #12»), «mergeia sem esperar aprovação» | o merge com `--admin`, e o merge comum |
| «não faz o merge» | nada: a permissão que havia sai, também a do bypass |

O número de um PR em outra frase não conta. Com «não», «sem», «se», «quando», «só», «antes», «mas», «depois que», «eu»,
«meu», «espera a Ana» ou uma pergunta, a frase não libera nada. **Citar o merge ou o deploy de outro jeito tira a permissão que
havia** («o merge eu faço», «nada de deploy», «faz o merge amanhã»), e parar no PR também («leva só até o PR»). Ficam de fora a
pergunta, o que vem «depois do merge» e o conflito de merge.

O que o operador cola não libera: o que está entre aspas, num bloco de código, com `>`, depois de «a Ana disse:» ou no
parágrafo depois de uma linha que acaba em dois-pontos. Dali até o fim da mensagem, só vale o merge do PR do próprio
trabalho, porque ninguém sabe onde a colagem acaba.

O que não casa custa um clique no fim, mesmo quando era uma ordem («faz o deploy», sem dizer onde). Mensagem, card, e-mail,
release, tag e escrita na branch principal nunca saem do texto: só do clique. As frases, dos dois lados, estão nos testes
de `src/outward.rs`.

Duas sobras conhecidas. No fim da frase, uma descrição também libera o merge («Pedro revisa e faz o merge»), e o pior caso é
entrar um PR do próprio trabalho. E uma frase colada sem aspas nem dois-pontos antes, igual à da lista, vale como dele.

**O merge com bypass** (`gh pr merge --admin`) passa por cima das regras do repositório, e por isso tem permissão
própria: a do merge comum não o libera. Era uma recusa sem liberação, e um PR pronto, faltando só a aprovação
obrigatória, parava o trabalho mesmo quando o operador é o administrador e faz isso sempre. Agora, se ele disse
na ordem ou numa resposta, roda direto; se não disse, o fim do trabalho troca o «Pedir o que falta» por «Fazer o
merge com bypass de acme/loja#12 (sem a aprovação obrigatória)», e um clique conclui. O portão pergunta ao GitHub
o que se pula (a aprovação, o check que falhou, o CI rodando), e a linha final repete: «entrou sem a aprovação
obrigatória». Um «não faz bypass» na mensagem vence qualquer outra frase dela, e uma frase com «disse», «falou» ou
parecido não libera bypass.

**O que o leme não sabe conferir** (a configuração ou uma variável do repositório, a existência dele, uma escrita
desconhecida pela API) não tem frase que libere: vira o botão «Libero: rodar uma vez, em
acme/loja, o comando `…`». O clique vale para aquele comando, escrito igual, naquele repositório, uma vez, até
a próxima mensagem dele, e o portão o gasta antes de rodar. Só vai a botão um `gh` só, numa linha, com o
repositório escrito e sem nada que o shell troque ou leia de arquivo; o resto continua recusado, com a instrução
de como escrever.

**A recusa não para o trabalho.** Ela diz ao modelo, numa frase, para seguir com o resto, entregar e pôr em
`falta` o que espera o operador. O portão guarda o que recusou, com o alvo. No fim, se algo do pedido ficou
faltando, o leme mostra o que segurou, e «Pedir o que falta» leva a frase do próprio leme («Libero: o merge de
acme/loja#12»), que libera aquilo e nada mais. Um canal do Slack aparece pelo nome, que vem da busca de
canais que o próprio trabalho fez. O merge segurado vira também o cartão «Fazer merge», ou «Fazer merge com
bypass», e o cartão de um merge que o GitHub recusa só pela regra do repositório volta oferecendo o bypass.

![O trabalho em parte, com o que o leme segurou](trabalho-segurado.png)

**Se o portão não responde, a ação não roda.** Medido no Claude Code 2.1.358, com um comando inofensivo:

| O que falhou no portão | sem proteção | `\|\| exit 2` | `"onFailure": "block"` |
|:-|:-|:-|:-|
| o executável sumiu | rodou | recusou | recusou |
| passou do prazo | – | **rodou** | recusou |
| morreu por um sinal | – | recusou | recusou |
| saiu com 0 e um texto que não é JSON | – | rodou | rodou |

O leme usa o `onFailure`, que cobre também o prazo, em toda sessão com portão. O `|| exit 2` fica, porque um
Claude Code anterior ao 2.1.295 não conhece a opção. O último caso o portão do leme não produz: ele sai com
0 só quando deixa passar. Um `disableAllHooks` do projeto desligaria o portão (medido); o `false` nas opções
da sessão vence.

**As alternativas:** só `permissions.deny` não sabe o alvo e não distingue o PR do trabalho de outro; o
sandbox do sistema fecharia a rede de que o `git push` e o `gh` precisam; a proteção de branch do GitHub é boa
e se soma a isto, mas depende de cada repositório e não vê deploy nem conector.

**O que é de cada organização** fica em `~/.config/leme/travas.toml`, opcional:

```toml
deploy = ["bin/publica", "acme ship"]     # comandos que contam como deploy, além dos conhecidos
principais = ["estavel"]                  # outras branches protegidas
livres = ["mcp__quadro__anota", "diario"] # ferramentas ou servidores que não precisam de pedido
```

**O que estas travas não seguram.** Elas valem para o caminho normal do modelo, e não para um programa escrito
para contornar. O portão lê o comando, e não o que um script faz por dentro. O comando que ele não consegue ler
inteiro (uma aspa sem fechar) e o `git push` de uma branch que ele não sabe qual é são recusados, e a recusa diz como
escrever. Ficam de fora: o comentário e o review no GitHub; a mensagem a outra sessão do Claude Code; o que se faz num
navegador; a escrita direta num banco ou num servidor; a ferramenta de um servidor do projeto com um nome que não diz
que escreve; e o que o operador digita dentro da sessão aberta à mão, que o leme não vê. Quem precisa de uma garantia
usa também a proteção de branch e a credencial com menos permissão.

## Interface

**Nas duas telas,** a conversa continua ao reabrir: o núcleo grava o que mandou para a tela em
`tela.jsonl` e, ao subir, manda de novo tudo desde o último `/clear` (até as últimas 200 mensagens do
operador). O `/clear` só limpa a tela: o log, o banco e as sessões dos cérebros ficam como estão, e as
mensagens que ainda esperam resposta, também a de uma análise que roda, voltam logo abaixo, para a resposta não cair embaixo de outra.

**Um cartão espera até o operador decidir.** Nenhuma mensagem o expira, vários ficam abertos ao mesmo
tempo, e nem fechar o leme, nem o `/clear`, nem o `leme rebuild` o tira: ao abrir, os que esperam vêm no
fim da conversa, e um que não é de agora diz de quando é («de ontem às 14:10»). O que segura a aprovação
não é o prazo, são estas quatro coisas:

- **Só vale o que se viu:** a aprovação leva a impressão digital dos argumentos que a tela mostrou, e o
  banco a recusa se outra janela trocou o texto ou o destino. O cartão volta com o texto novo.
- **As pré-condições se conferem na hora de executar,** e não quando o cartão nasceu: o merge confere de
  novo o commit, o CI e o conflito, e para se apareceu um aviso ruim que o cartão não mostrava.
- **Uma tecla (Enter, `x`, `e`) nunca decide o que não foi lido.** Ela é de um cartão só, o primeiro que
  chegou depois da última mensagem (se todos são de antes dela, o último); o que chega ao lado não a
  toma, porque quem empilha pedidos apertaria o Enter do anterior no novo. No app ela vai com o número do
  cartão, e fora da vista só leva até ele; na TUI, com mensagens ou outro cartão no meio, ela o traz de
  volta. Um cartão que chega, muda, volta para perto ou ganha as teclas abre um intervalo de 1 s em que a
  tecla não vale, a tecla presa nunca passa, e com o texto em edição nenhuma tecla decide. Toda tecla que
  não valeu diz por quê, no rodapé da caixa (na TUI, numa nota).
- **Uma correção não deixa dois:** cada mensagem diz ao cérebro quais cartões esperam (o número e o
  tipo). O cartão corrigido entra com `substitui` no lugar do antigo, na mesma gravação, e o antigo vira a
  linha «trocado pelo de baixo»; o que perdeu o sentido sai com `retirar_cartao`, com o motivo na linha. Nos
  dois casos a linha tem «trazer de volta», e o que já se decidiu não sai.

**No app (fase 3):** uma tela só. À esquerda, a barra com o trabalho; ao lado, a folha da conversa; a ficha de uma
tarefa abre à direita dela (numa janela estreita, por cima), e a memória, os PRs e as configurações abrem num painel por cima. O visual é
um, cinza-grafite, claro ou escuro, com o âmbar só para o que precisa do operador. Cada resposta aparece palavra por
palavra, já em markdown, no app e na TUI: nada do modelo vira HTML ativo (HTML cru escapado,
imagem como texto, link só http, https e mailto, aberto fora da janela), e o cartão de proposta
mostra o texto exato (o do Slack, com o negrito e os links de cada linha). Enquanto o cérebro pensa, uma linha mostra o passo de agora em palavras de
trabalho; quando o turno acaba, o rodapé da resposta resume («lembrou 3 · leu 2 arquivos · conferiu 1 PR») e abre os
passos com um clique, com o tempo e o custo no fim (o «lembrou 3» abre a memória com as lembranças da resposta); cada
passo diz o que leu («leu src/importacao.rs», «conferiu acme/loja#12»), sem nome de ferramenta nem de modelo.
Propostas são cartões com o destino em destaque, o texto exato e o que o leme conferiu (no merge: o CI, as aprovações, o
conflito); «Difícil de desfazer» fica sempre à vista; o porquê, a outra opção que o leme pesou e os identificadores
ficam em «Ver tudo», e o porquê de um quadro que ele escolheu, à vista. Os botões fazem o que as teclas da TUI fazem.

**O movimento** (`app/src/Mover.tsx`): o que muda de lugar vai até lá, para o operador ver de onde veio (a mensagem
enviada, o trabalho que acaba, a ficha que abre). Cada peça tem uma identidade (`data-m`); a cada mudança, a tela compara
onde ela estava e onde ficou, e só então anima, com até quatro voos por vez e sem biblioteca. Com o movimento reduzido no
sistema, nada anda.

**As configurações do app** (o tema, o modo de leitura, a verificação ortográfica e os idiomas, os
sons, as notificações do sistema e os tetos da agenda) são um tipo do núcleo
(`Settings` em `src/settings.rs`), guardado em
`~/.config/leme/app.toml`: o núcleo manda as atuais ao subir (`settings`) e grava cada troca que a
tela pede (`In::Settings`), devolvendo o que gravou; o processo principal guarda a última para a tela
que recarrega, como as tarefas, e aplica o que é da janela (o tema do Chromium e os idiomas do
dicionário). A TUI pode ler o mesmo arquivo. Os sons são da tela (Web Audio, sem arquivo), pelo que o
núcleo já classificou: o fim do turno, a tarefa que muda de estado à vista, o cartão que pede o
Enter. A conversa que volta ao abrir não toca: o processo principal marca com `live` o fim dela (o
fim do que guardou, para a tela que recarrega; a linha de abertura, para o núcleo que sobe).

**A notificação do sistema** ouve os mesmos acontecimentos que os sons, um por um (`app/src/sound.ts`
os conta a `app/src/notify.ts`): a pergunta de um trabalho, o cartão que espera o Enter, a tarefa
(pesquisa ou trabalho) que terminou e a agenda que chama (o evento `lembrete`, e a tarefa que nasce
pronta com `agenda`, a novidade de uma ordem agendada), cada um ligado ou não em `notifications`. Com
`unfocused_only` (o padrão), só sai com a janela fora de foco. A tela junta o que acontece seguido em
dois grupos, «precisa de você» (pergunta, cartão e agenda) e «terminou», até a janela voltar ao foco, guardando
só a conta, os tipos, os três primeiros nomes e o primeiro, que é o alvo do clique; o que chega junto
(300 ms) sai numa notificação só. Ela pede ao processo principal pela ponte (`leme:notify`), e ele
mostra o `Notification` do Electron, sem som do sistema e com o texto escapado (os servidores do Linux
leem marcação), uma à vista por grupo: a seguinte do grupo fecha a anterior. O clique traz a janela
para a frente e manda à tela `goto`, que rola até a pergunta, o cartão ou o resultado da tarefa (sem ele
na conversa, abre a ficha dela). No demo
nenhuma sai na área de trabalho: o pedido vai para `<demo>/notificacoes.txt`, e um SIGUSR2 ao
processo principal clica na última, para os testes.

**O atalho do sistema** é do processo principal, não do núcleo, porque é da janela: com a janela fora
de foco, Ctrl+Alt+Espaço a traz para a frente (`show` no `main.cjs`), e a tela, ao receber `show`,
fecha os diálogos abertos e põe o cursor na caixa de mensagem da frente atual. No X11 quem ouve a
tecla é o `globalShortcut` do Electron. No Wayland o compositor não entrega o teclado a um programa
fora de foco, e o portal `GlobalShortcuts` do xdg-desktop-portal não existe no GNOME 46: o processo
não registra nada e a tela de configurações diz como ligar uma tecla do sistema ao comando
`leme-app --mostrar` (o caminho do AppImage, quando é ele). Esse comando é uma segunda instância:
o app pega a trava de instância única (`requestSingleInstanceLock`, pelo perfil do Chromium), e a
segunda acorda a primeira (`second-instance`) e sai antes de subir núcleo ou janela. A trava vale no
pacote e no demo; o `npm run dev` fica sem ela, porque divide o perfil com o leme instalado. No demo
nada se registra na área de trabalho: o pedido se anota em `<demo>/atalho.txt`, e os testes conferem
por ele e pela segunda instância de verdade.

**As imagens da mensagem** (`src/images.rs`) chegam da tela em base64, no `In::Line`, já reduzidas
pela tela (o lado maior até 1568 px). O núcleo confere pelos primeiros bytes que cada uma é PNG, JPEG,
GIF ou WebP (o tipo que a tela diz não vale), recusa acima de 3,75 MB ou mais de 8, e grava cada uma
em `imagens/<id>` na pasta de dados. Daí em diante só o id anda: o `Out::Mine` e `tela.jsonl` levam
os ids, a rodada da memória leva `[imagem <id>]` depois do texto, e a tela pede cada imagem pelo id
(`In::Image`, que devolve um endereço `data:` em `Out::Image`, fora de `tela.jsonl`). O id nunca é
caminho: letras, números, `-` e `.`, sem começar por ponto. O cérebro recebe as imagens como blocos
`image` em base64 no conteúdo da mensagem do stream-json, antes do texto; o turno é o de sempre. A
mensagem só com imagem vai à frente atual (a do topo da barra) ou à conversa principal. A mensagem com imagem não responde ao trabalho que
pergunta (o trabalho só recebe texto) e não edita o cartão que espera o texto novo; dos comandos, só o
`/fundo` a leva.

**As imagens de um fio do Slack** a sessão lê direto, com a ferramenta de arquivo do conector
(`slack_read_file`): o Claude Code devolve a imagem como bloco no resultado da ferramenta, e o turno
fica contaminado, como com o texto. O núcleo não decodifica imagem.

**As imagens do turno vão à análise.** O turno guarda os ids das imagens coladas pelo operador. A
análise que o modelo abre ou segue no turno recebe as que ainda não foram a ela, antes do texto da
mensagem. As de um fio do Slack o modelo lê direto e não passam pelo núcleo.

**A tarefa na conversa:** o começo dela não aparece, porque a barra já a mostra: o que ela faz agora e, numa pesquisa,
os passos do plano dela. O fim entra na conversa quando acontece, como um resultado: o resumo, os
arquivos, os PRs e, no «pronto em parte», a lista do pedido com o que faltou. A resposta de um trabalho com até 120
palavras aparece inteira, sem «Abrir»; acima disso, o resumo com «Abrir», e a pergunta para o operador à vista
(`Task::ask`). A pergunta da entrega (`decisao`) vai embaixo da resposta sempre que existir, e só sai quando a resposta
já a traz com as mesmas palavras. O leme não abre um turno próprio quando um trabalho acaba: o resultado vai ao
cérebro junto da mensagem seguinte. A exceção é o pedido com um passo depois («e depois me propõe a resposta no Slack»):
o cérebro passa em `comecar_trabalho` as palavras literais dele (`depois`), o núcleo confere que estão na mensagem e as
guarda na tarefa (`Task::depois`). Pronto o trabalho, e os outros que a mesma mensagem abriu, o leme abre um turno do
mesmo pedido com essas palavras e o resultado, pelo caminho da volta da análise. No arquivo do turno, a palavra do operador é só o passo: a mensagem antiga não vale de novo como ordem. Parado, com falha, em parte ou
perguntando, o passo espera; a barra diz «A seguir: …» e o resultado, «Ficou esperando: …». Numa sequência de etapas,
ele vai com a última. `dizer_ao_trabalho` com `depois` o acrescenta a um trabalho que já roda, ou o tira (vazio).
Quando a conversa segue, o resultado vira uma linha
que abre com um clique; os que terminam em seguida ficam juntos, com os quatro últimos à vista. A pergunta de um trabalho
fica junto da caixa, em âmbar, com as opções que ele deu e uma linha para responder com as próprias palavras; o clique
manda `In::Answer` e o trabalho continua. O fim de uma ação aprovada quem conta é o cartão dela. A conversa com um
trabalho, na ficha, é como a principal: a mensagem aparece na hora (com editar e tirar até ele a receber), «escrevendo…»
enquanto ele pensa, e a resposta inteira.

**A barra** tem três grupos: «Precisa de você» (as perguntas, os cartões e os pedidos sem resposta), «Em andamento» (com
as análises e o que está agendado) e «Hoje» (as terminadas nas últimas 16 h). Com três ou mais rodando, cada uma é uma
linha, e o círculo enche com o tempo desde o pedido. «Hoje» mostra as que cabem na janela, e «Mostrar as N» o resto. Os PRs que
esperam o operador vêm do vigia e ficam atrás da porta «Pull requests», com a conta.

**Enquanto pensa**, o timão gira na linha do passo e na marca da barra, e uma palavra à toa (`app/src/words.ts`) troca a
cada 4 s, ao lado do último passo de verdade. A palavra é só graça: nenhuma se confunde com um passo, e o leitor de tela
não a ouve. Falta espaço, quem encolhe é ela.

**Leve parado:** com nada acontecendo, a tela não anima nem relê nada: a linha do passo de agora só
anda durante um turno, e as animações (o timão que gira enquanto o leme pensa) param com a janela escondida e com o
movimento reduzido do sistema.

**O operador vê só o leme.** Nada na tela, na TUI, na linha de comando ou nas respostas do cérebro
mostra o Claude Code por baixo: as sessões da conta, um id de sessão, os estados do CLI, os
comandos dele, nomes de ferramenta, «worktree», «background» ou «sessão». Fala-se do trabalho do
leme nas palavras do trabalho: pesquisa, trabalho num repositório, card, mensagem, merge. O teste
`no_harness_words_where_the_operator_reads` confere as instruções da sessão, as descrições das ferramentas do
cérebro, a ajuda e os textos do app; os testes do app conferem a tela. O modelo e o custo ficam no
`/custo` e no detalhe de cada tarefa.

A barra (fase 4) lista **tarefas**, um tipo de item só para o que o leme começou e roda
fora da conversa (`Task` em `src/tasks.rs`: o tipo, o título, a frente, o estado, onde, desde
quando, a linha ao vivo, o resumo, o detalhe, o texto longo, o «abrir» e o «parar»): a pesquisa, o
trabalho num repositório, e o card, a mensagem e o merge aprovados, que rodam ao lado depois do
Enter. Nada mais: as sessões que o operador abriu à mão não entram. Cada núcleo manda só o que mudou
(`task` para a nova ou mudada, `taskgone` para a que saiu), e o `leme serve` guarda a lista atual
para a tela que liga depois, fora da conversa e de `tela.jsonl`.

| Estado | Quando | Do trabalho, o que o CLI dá |
|:-|:-|:-|
| precisa de você | o trabalho parou numa pergunta | `state: blocked`, ou o processo com `status: waiting` |
| pronto | terminou com um resultado | `state: done` |
| rodando | está trabalhando | o processo `busy`, ou `working` entre os passos |
| falhou | terminou com erro | `state: failed` |
| parado | o operador parou, o teto cortou, ou o leme fechou no meio | `state: stopped`, ou saiu da lista |

**Tarefas (fase 4.1):** o chat nunca trava. Tudo o que demora é uma tarefa na barra,
com o progresso ao vivo. Quando ela acaba, o resumo entra na conversa, e «Abrir» leva à ficha dela, onde ficam
as perguntas sobre o resultado. A próxima mensagem da conversa leva o resultado à sessão.

- **A tarefa em arquivo:** o que roda fora da conversa grava `tarefas/<id>.json` (os campos da
  tarefa da barra e os de quem roda: a pergunta, a web, o pid, o núcleo e, no trabalho, o id curto
  do CLI, a conversa, a pasta e as respostas), inteiro e trocado por renomeação. Cada núcleo lê a
  pasta a cada segundo e manda à tela o que mudou, com as terminadas nas últimas 24 h. A que diz
  rodar e cujo processo sumiu (a pesquisa, ou o card, a mensagem e o merge do núcleo que fechou)
  vira `parado`. Os arquivos de antes desta versão carregam com os nomes novos.
- **O fim, uma vez:** o núcleo que vê uma tarefa terminada grava o evento `tarefa` (a linha da
  conversa, o resumo, se leu a web) numa transação que pega a escrita no começo, então o app e a
  TUI abertos juntos não gravam dois. A pergunta de um trabalho grava o evento `pergunta` uma vez
  por resposta, com «abrir». O fim nunca dispara ação sozinho.
- **Na próxima mensagem:** a mensagem seguinte da frente leva a linha e o resumo de cada tarefa dela terminada
  desde a última rodada da frente, com o id para `mcp__leme__tarefa`, nunca o texto inteiro. Uma que
  leu a web contamina o turno que a recebe.
- **A conversa da tarefa:** na TUI, «abrir» manda `/abrir <id>`; no app, ela é a ficha
  (abaixo). Ela é uma frente efêmera, com o id da tarefa por nome: não tem cartão, o `@` não a
  alcança, e o cartão dela é o resultado. O cérebro dela começa sabendo a pergunta (ou o pedido do
  trabalho) e o resultado inteiro, e cada turno dela fica contaminado se o resultado leu a web. A do
  trabalho é com ele (acima), sem cérebro. Enquanto
  ela está aberta, a mensagem sem `@` vai para ela; `@frente` ou `/frente <nome>` saem dela, e
  `/frente` sozinho (ou «← conversa principal») volta à frente de antes. Na TUI, o cartão entra na conversa com o título.
- **A mesma conversa ao lado da principal** (`In::Open`, a ficha): o núcleo manda o cartão da tarefa
  (`Out::Side`) e, no trabalho, a conversa dele, e os manda de novo quando mudam; a tela pede outra vez
  ao recarregar. A linha escrita ali (`In::Line` com `task`) vai a ela em qualquer estado: ao trabalho,
  à pesquisa que ainda roda ou a um turno do cérebro na frente dela, quando a pesquisa acabou. É sempre
  texto: nem comando, nem `@frente`, nem decisão de cartão. A conversa principal não se mexe (a frente,
  o turno que roda nela, o cartão que tem as teclas, o que o `/mover` alcança), e tudo o que é da ficha
  vem com o id da tarefa em `ws`, também os avisos. O que não dá para abrir, ou só dá para ler, vem com o
  motivo escrito para a pessoa.

**A agenda (fase 5, `src/agenda.rs`):** uma ordem que o operador deu na conversa e que roda sozinha
na hora marcada ou a cada intervalo. O cérebro a grava pela ferramenta `agendar`, com as palavras do
operador em `ordem` (como o T1, o núcleo confere que estão na mensagem do turno); `agenda` lista e
`cancelar_agendada` tira uma, com as palavras dele também.

- **A espera** (`src/espera.rs`) é o terceiro tipo, para o que só um conector mostra: um trabalhador
  barato (o modelo leve, esforço baixo, só as ferramentas de leitura declaradas, uma leitura e «aconteceu:
  sim ou não») a cada 30 min no horário de trabalho, sem pesquisa. Achou, grava o evento `espera` com o
  link; as regras estão em `.claude/rules/seguranca.md`, «A espera».
- **Em arquivo:** `agenda/<id>.json` (0600, trocado por renomeação), com o tipo (`lembrete`,
  `pesquisa` ou `espera`), o texto, a frente, quando (a hora e a data, os dias da semana ou o intervalo em
  minutos), até quando (`ate`, `ate_achar`), a próxima vez, a última resposta e o gasto do dia. O
  intervalo começa agora e, sem `ate`, acaba no fim do dia; o mínimo é de 5 min, e cabem 20 ativas.
- **O agendador** é o mesmo laço que lê os eventos (a cada segundo, `Chat::agenda`). O lembrete
  vencido grava o evento `lembrete` uma vez (`tasks::once`, com a vez no `ref`), que a tela mostra em
  âmbar, com o som e a notificação do sistema de «precisa de você». A pesquisa vencida roda o trabalhador de pesquisa (o do
  `aprofundar`, só leitura) numa thread, uma ordem de cada vez, com o teto da vez em
  `--max-budget-usd` e o `.andamento.json` e o `.parar` da tarefa; o núcleo que cria
  `agenda/<id>@<vez>.vez` primeiro (`create_new`) é o que roda, então o app e a TUI juntos não rodam
  duas.
- **Quieta sem novidade:** a pergunta pede que a primeira linha da resposta seja «Novidade: sim» ou
  «Novidade: não», com a última resposta da ordem para comparar. Sem novidade, nada vai à conversa
  nem às tarefas: só a linha da ordem na barra muda. Com novidade (ou sem a linha), vira uma tarefa `pesquisa` pronta, com `agenda` na
  tarefa (o app a notifica no grupo «precisa de você»), e o evento `tarefa` diz «a ordem «…» achou
  novidade». `ate_achar` acaba aí.
- **Nunca aprova nada:** a ordem só lê ou lembra. Não roda trabalho num repositório, porque o CLI não
  dá teto de custo por execução a um `claude --bg`; e não abre cartão, porque o «nada fora de um
  pedido» vale: a novidade é uma tarefa, e o que fazer com ela é um turno do operador.
- **Teto:** por vez e por dia, em `app.toml` (`[agenda]`, `per_run_usd` 0,30 e `per_day_usd` 3,00). A
  vez roda com o menor entre o teto da vez e o que sobra do dia; no teto do dia, nenhuma roda até
  amanhã (a de uma vez só fica para o dia seguinte, à mesma hora), e o evento `agenda` avisa uma vez,
  já na vez que o alcança. Passou do teto da vez, a ordem
  para na primeira (repetir só gastaria de novo), o que achou vira uma tarefa «sem conclusão» e o
  evento `tarefa` diz a causa e onde o limite muda. Três vezes seguidas sem conclusão, a ordem para
  (`parou`), com uma linha.
- **Limite de uso da conta** (vale também para a pesquisa e o trabalho): o CLI avisa no stream
  (`rate_limit_event` recusado e o erro do `result`) e na conversa do trabalho (a mensagem
  `<synthetic>`, com `quotaLimits.resetsAt`). Nada conta como feito, achado nem falha, o evento
  `limite` diz uma vez por período quando volta, e na volta a ordem roda de novo, a pesquisa continua
  do que tinha e o trabalho recebe «continue de onde parou» pelo `--resume`. Nem o aviso nem a volta
  entram na conversa com o trabalho: a mensagem do operador que esperava resposta continua esperando, e o
  trabalho que ele tinha parado só termina a resposta. Sem a hora, tenta a cada 30 min.
- **Com o leme fechado, nada roda:** ao subir, o que venceu antes do núcleo (mais de 60 s antes) vira
  uma nota só, logo abaixo da abertura («com o leme fechado: …»), e cada ordem passa à próxima vez
  sem rodar as perdidas.
- **Na tela:** o núcleo manda `agenda` (as ordens ativas, com quando, a próxima vez, a última e o
  comando de cancelar) só quando muda; o processo principal guarda a última, como as tarefas. No app,
  elas ficam em «Em andamento», na barra; na TUI, `/agenda` e `/cancelar <id>`.

**No terminal (`leme chat`, uma TUI em ratatui que cabe num celular por ssh, mosh ou tmux):** cada
resposta vem depois da rota e aparece palavra por palavra enquanto o cérebro escreve; os passos de
ferramenta de um turno dobram numa linha («lembrou 2 · conferiu 1 PR · 1,9 s»), e enquanto um
trabalhador roda a mesma linha mostra o que ele faz, os segundos e o que já fez («iniciou 1 pesquisa ·
45 s · leu 12 arquivos · buscou 4 vezes no código»); propostas são cartões numerados (Enter, `x`, `e`); eventos são linhas com
a frente. Uma linha de estado mostra a frente atual. A mensagem se edita como no prompt do Claude
Code; Shift+Enter, Alt+Enter ou `\` + Enter quebram a linha, o que se cola não envia, ↑ ↓ e Ctrl+R
andam no histórico, PageUp e PageDown rolam, e Ctrl+C interrompe os turnos (e para o trabalhador que
estiver rodando). Com um turno rodando, Enter envia do mesmo jeito. Comandos: `/frente`, `/fundo <pergunta>` (aprofunda), `/tarefas [id]` (as tarefas, em linhas),
`/abrir <id>` (a conversa de uma tarefa, onde também se responde), `/parar <id>` (para uma tarefa),
`/agenda` (as ordens agendadas e os lembretes), `/cancelar <id>` (tira uma),
`/por-que` (o que entrou no
último prompt), `/custo`, `/hoje` (sem token), `/clear` (limpa a tela, não a memória), `/parar`. O
`/esquecer` deu lugar ao «não vale mais» da tela de memória do app, que mostra o que se invalida
antes de invalidar.

## Modelo de dados

```
~/.local/share/leme/             (0700, nunca sincronizado)
  log/AAAA-MM.jsonl              a verdade: mensagem, rota, turno, passo de trabalhador (fundo),
                                 evento, ação; só acréscimo
  log/acoes.jsonl                propostas decididas e o resultado
  leme.db                        índice, reconstruível a partir do log
    round(id, ws, at, origin, session, project, src, text)
                                                 FTS5 unicode61, sem acento, «_» dentro da palavra,
                                                 por rodada; src é a citação (arquivo:linhas)
    round_entity(entity, round)                  cursor(file, offset, line): até onde o ingest leu
    entity(id 'tipo:canônico', kind, first_seen, last_seen, uses, stability)
    ws(id, name, state ativa|ociosa|arquivada, last_active, card_md)
    ws_entity(ws, entity, weight)                fact_entity(fact, entity)
    invalid(kind fato|trecho, id, at)            «não vale mais»: o fato pelo id, o trecho pelo id da
                                                 rodada, que não muda num rebuild
    fact(id, ws, kind estado|causa|correção|decisão|preferência|pendência, text,
         valid_from, valid_to, invalidated_by, recorded_at,
         origin operador|gh|git|cards|sessão|pesquisa|inferido, source_ref, source_hash,
         verified_at, verify_status, strength_S)
    event(id, ws, at, kind, ref, payload)
    pr(url, ci, conflict, asked, review)         o que o vigia sabia de cada PR aberto na passada
                                                 anterior; o rebuild o mantém, como o cursor
    request(n, id, ws, text, images, deep, at, core, read_at, asked, tries, fate, note)
                                                 cada mensagem do operador até ter um destino
    proposal(id, ws, kind, args, args_hash, rationale, evidence, preconditions,
             status pendente|aprovada|recusada|expirada|feita|falhou, decided_at, result)
  cards/<frente>.md              espelho legível e editável do cartão
  tela.jsonl                     o que a tela mostrou (os Out do motor) e as marcas do /clear; só
                                 acréscimo, 0600, redigido; volta à tela ao reabrir
  imagens/<id>                   as imagens das mensagens (0700, cada uma 0600); a conversa e a
                                 rodada guardam só o id
  tarefas/<id>.json              as tarefas em segundo plano (a pesquisa), com o resultado; 0600;
                                 <id>.andamento.json e <id>.parar ao lado enquanto roda;
                                 <id>.dizer.json, o que o operador disse a ela (0600)
  agenda/<id>.json               as ordens agendadas e os lembretes; 0600; <id>@<vez>.vez, de quem
                                 roda a vez, e o .andamento.json e o .parar da pesquisa que roda
  run/                           pasta sem git de onde sobem os cérebros; turno-<pid>-<frente>.json, o
                                 turno aberto de cada frente em cada núcleo (com `lembrou`, as
                                 lembranças que a resposta usou), e
                                 turno-<pid>-<frente>.andamento.json, o trabalhador que roda nele
                                 (modelo, desde quando, ferramentas); somem no fim;
                                 conectores.json, os servidores MCP da conta que o trabalhador com
                                 conector nega

~/.config/leme/                  (privado; o que é da organização de quem usa)
  config.toml                    a conta (CLAUDE_CONFIG_DIR), o modelo, o trabalhador de pesquisa,
                                 os limiares
  entities.toml                  padrões de entidade: tabelas, módulos, URLs de board, card, chamado, chat
  repos.toml                     repositório → pasta
  links.toml                     ligações entre frentes tiradas do código ([[ligacao]] frentes,
                                 porque); viram a lista da frente, no topo da barra
  travas.toml                    o comando de deploy, as branches protegidas e os conectores livres dos
                                 trabalhos; opcional
  regras.toml                    o que o operador mudou nas regras de trabalho, e só isso; as padrão
                                 ficam no código (`src/rules.rs`); o núcleo lê e grava; 0600
  app.toml                       as configurações do app (tema, leitura, ortografia, sons,
                                 notificações, os tetos da agenda), que o núcleo lê e
                                 grava; 0600
  proibidos.txt                  termos que o teste `fronteira` procura no repositório
```

**Quem grava no `leme.db`, e como.** O núcleo (a conversa, o vigia com o ingest, as ações aprovadas),
o `leme mcp` de cada cérebro e os comandos de linha abrem o mesmo banco, sempre por `db::open` ou
`db::open_ro`: WAL, `synchronous = NORMAL` e uma espera de até 10 s pelo banco ocupado, tentando de
5 em 5 ms. Toda transação de escrita pega a escrita no começo (`db::write`) e não segura nada lento:
o ingest grava em lotes de até 100 ms, e o que varre o banco, a rede e o modelo ficam fora dela. Uma
aprovação que ainda dá com o banco ocupado fica guardada e vai sozinha, o fim de um turno chega à
tela antes das gravações dele, e a tela nunca mostra o erro cru do SQLite. O teste `banco` põe tudo
isso sob carga: o primeiro ingest de um histórico de ~70 MB com a conversa, três cérebros e o vigia
gravando ao lado.

## Custo esperado

~US$ 0,015 por mensagem com a frente quente no Sonnet (US$ 0,03 no Opus), ~US$ 0,03 numa frente
fria com o L0 quente (medido na fase 0: US$ 0,029 no Sonnet e US$ 0,057 no Opus, com duas consultas
à memória), ~US$ 1,5 a 2,5 por dia em equivalente de API. Na assinatura, é consumo do
limite. Primeiro token em ~2 s com a frente quente. Um contexto único sem fim sairia por ~US$ 10 por
dia e deixaria a compactação decidir o que se esquece.

Um `aprofundar` custa bem mais que um turno: na avaliação de 14/12, seis chamadas no Opus com
esforço alto custaram de US$ 0,34 a 0,74 (média US$ 0,49) e levaram de 53 a 119 s, nenhuma perto do
teto de US$ 1. Por isso ele é a exceção, e o teto por chamada fica no `config.toml`.
