# Proposta 3: o roteiro, em que o código conduz

Na proposta do roteiro o núcleo decide o procedimento de cada mensagem e o modelo só preenche os
passos. O modelo nunca decide sozinho que terminou, nem que uma coisa não existe, nem o que ler. O que
a persona de 27 mil caracteres pedia («insista antes de dizer que não achou») virou código que
não dá para esquecer.

## Por onde passa uma mensagem

1. **O motor** (`chat.rs`) roteia a frente e abre o turno como sempre (o arquivo do turno, o
   `lembrou N`, o protocolo `leme serve` intacto). Em vez de acordar um cérebro, chama
   `roteiro::turno` numa thread. Mensagem com imagem, `/fundo`, Slack, merge, agenda, «guarda» ou
   «comece um trabalho» segue pelo cérebro livre de antes (`roteiro::do_cerebro`): é o modo livre, e
   ele continua inteiro.
2. **A intenção** (`roteiro::intencao`) sai de regras, sem modelo (0 token, 0 s): `Achar(tipo)`,
   `Responder`, `Card`, `Longo`, `Conversa` e `Livre`. Um seguimento curto («e o outro?», «e
   esse?») herda o assunto do turno de antes, pelo estado.
3. **O estado da conversa** (`Estado`, em `<LEME_DATA>/roteiro/<frente>.json`) substitui os turnos
   cortados: as entidades citadas (card, PR, chamado, com id), as perguntas abertas (uma resposta «não
   achei» fica aberta), as decisões e os últimos 4 resultados. O modelo recebe o estado inteiro em
   cada chamada, então o fio de dez mensagens atrás é o mesmo de uma atrás.
4. **O procedimento.** `Achar` e `Responder` chamam `encontrar(tipo, q)`, que busca em ordem e **ao
   lado**: a memória (fatos guardados e rodadas, com id), o leitor de cards com uma lista tipada de
   buscas por texto (`my_activity` com `q`, depois `list_tag_cards` com `q`, depois o card), as
   sessões do Claude Code (`LEME_SESSOES`, em Rust puro, sem modelo) e o `gh`. Devolve os achados, as
   fontes cobertas e as que faltaram, em dados.
5. **Subir de nível no código.** Sem achado do tipo pedido, a rodada 2 pede a um Haiku outras
   palavras (sinônimo, sigla, termo em inglês) e roda as fontes de novo. Só então vem o «não achei»,
   escrito pelo **código**, com as fontes cobertas, as que falharam e o motivo. Uma pergunta que os achados
   não respondem (código, SQL) sobe para o trabalhador de pesquisa, que lê o repositório, e a
   resposta é refeita com o que ele trouxe (Opus no segundo passo).
6. **Toda afirmação com fonte.** O modelo (`compor`) devolve um JSON com a resposta, os números dos
   achados que usou e o que disse de memória. O núcleo confere cada número de card, PR ou chamado do
   texto contra os achados: o que nenhuma fonte traz sai marcado «não conferi … tome como
   lembrança», a lembrança sai separada e a última linha lista as fontes. Um número que o leitor de
   cards cita sem nenhuma ferramenta ter devolvido é marcado no achado antes de chegar ao modelo.
7. **O molde da resposta** é de 1 a 3 frases. O núcleo tira do texto o estilo que a conta força
   («Resposta direta» e afins) em vez de pedir por favor.
8. **Ação por procedimento.** «Cria um card…» roda: buscar o contexto → mapear a causa raiz no código
   (trabalhador de pesquisa, quando o pedido fala de erro, tela ou API) → listar os quadros de agora →
   Opus escreve o JSON do card → `cards::proposal` valida (quadro sem espaço, motivo) e, se recusar, o
   erro volta ao modelo uma vez → `propose_in` cria a proposta. O cartão e o Enter são os de sempre:
   o roteiro nunca escreve fora, só propõe (`actions::propose_in`, T2).

## O que morreu e o que é novo

| Morreu (no caminho do roteiro) | O que o app perdeu |
|:-|:-|
| a persona como lei (27 mil caracteres) | nada: a persona curta virou a constante `PERSONA` |
| o cérebro quente que vagueia com Read, Grep, Glob e Bash | a leitura livre do código dentro da conversa; ela passou para o trabalhador de pesquisa, com uma pergunta escrita pelo núcleo |
| a prosa dos leitores de cards como resposta | o resumo do leitor agora é matéria-prima: ninguém a repassa sem fonte |
| o `pensar_fundo` | o passo «pensou a fundo»: o procedimento escolhe o modelo (Haiku, Sonnet, Opus) sozinho |
| o `Pool` de cérebros e o `--resume` | nada: o estado é do núcleo, e o cache de prompt de 1 h deixa de ser usado |
| as regras de repositório coladas no turno (17 mil caracteres, ~46 mil tokens) | o cérebro livre ainda as recebe; o roteiro só lê o repositório pelo trabalhador de pesquisa |
| a trava `must_map` do `propor_card` | trocada pelo procedimento, que mapeia sempre que o pedido fala de erro ou tela |

Novo: `src/roteiro.rs` (intenção, estado, `encontrar`, `compor`, `conferir`, o card por procedimento),
`actions::propose_in` (a proposta a partir do turno dado), `LEME_SESSOES`, `LEME_INGEST=0`,
`LEME_ROTEIRO=0` (liga o cérebro de antes para tudo), `LEME_CONTA` (troca a conta Claude sem editar o `config.toml`).

**Ainda com o cérebro livre:** mensagem com imagem, `/fundo`, Slack (ler e enviar), merge, agenda,
guardar na memória, começar trabalho. Mensagem com imagem ficou de fora porque o roteiro não lê a
imagem do fio. Os outros, porque `comecar_trabalho`, `propor_envio` e os demais pedem uma ordem nas palavras
do operador, conferida por `actions::asked`, e o roteiro ainda não as monta. É a maior dívida desta
proposta.

## Os modelos e os tetos

| Passo | Modelo e esforço | Teto por chamada |
|:-|:-|:-|
| as buscas de card (leitor) | Haiku, baixo | US$ 0,50, 150 s |
| reescrever a busca | Haiku, baixo | US$ 0,05, 40 s |
| conversa | Haiku, baixo | US$ 0,80, 240 s |
| achar e responder | Sonnet, médio (Opus, médio no segundo passo ou no modo livre) | US$ 0,80, 240 s |
| mapear código | o da pesquisa do `config.toml` (`aprofundar`), com o teto dela | o `cap_usd` da pesquisa |
| escrever o card | Opus, médio | US$ 1,00, 300 s |

Toda chamada é um processo do Claude Code com a pasta de trabalho dentro de `LEME_DATA/run` e as
mesmas contas de hoje. `LEME_DATA/roteiro/chamadas.jsonl` guarda uma linha por chamada (modelo e
custo); o custo oficial é medido de fora.

## Os riscos

- **Rigidez.** Um pedido que não cabe nos procedimentos cai em `Livre`, que também busca
  (memória + sessões + cards), compõe em Opus e, se o modelo diz o que falta, sobe para a pesquisa.
  Um pedido de uma ação que o roteiro não monta cai no cérebro de antes. Ou seja: o pior caso é o
  comportamento de hoje, nunca um «não sei fazer isso».
- **Quanto código custa uma intenção nova.** Uma regra em `intencao` (~5 linhas), um braço em
  `turno` (~20 linhas, reusando `encontrar` e `compor`) e um teste. Uma ação com Enter custa mais, ~60
  linhas (o `card` é o molde).
- **Latência.** O procedimento de achar mede-se abaixo: o leitor de cards é o passo mais lento
  (Haiku + conector, 40–60 s) e roda ao lado das fontes locais. A conversa responde em 3–8 s. O
  card completo, com a pesquisa de código e o Opus, passa de 2 minutos.

## Como acrescentar

**Uma fonte ou conector novo.** Uma função `fn x(cfg, q, cob, out)` que acrescenta `Achado`s (com o
nome da fonte e os ids) e registra em `cob.cobertas` ou `cob.faltaram` o que alcançou, e uma linha em
`encontrar`. O resto (conferência de número, linha de fontes, «não achei» com a lista do que foi
coberto) já vale para ela. Um conector de cards trocado muda só o `cards.toml`.

**Uma ação nova com Enter.** Um braço em `Intencao`, um procedimento que monta os argumentos com o
modelo e os valida por uma função do módulo da ação (`cards::proposal` é o molde), e
`actions::propose_in`. Nível, cartão, portão e execução ficam como estão em `actions.rs`.

**Outro harness ou modelo no lugar do Claude Code.** Toda chamada de modelo passa por duas funções:
`modelo` (uma chamada sem ferramentas) e `worker::run` (uma com ferramentas e portão). Um polo
Gemini implementa o mesmo contrato (um texto entra, um texto e um custo saem; as ferramentas por um
MCP), e o procedimento não muda. O que o roteiro **não** faz é depender do modelo para decidir o fluxo,
então um modelo mais fraco piora a redação, não o procedimento.

## O que foi medido

Num `LEME_DATA` à parte, com a cópia do banco e `LEME_INGEST=0`, o caso de 18/12 («um card
implementando as API no portal… encontre e me fale o estado dela») achou o card 18072 sozinho, na
primeira rodada, em 3 execuções: 70 s e US$ 0,17 (conta principal), 55 s e US$ 0,06 (conta 3). O
seguimento «e qual PR entregou isso?» resolveu «isso» pelo estado, subiu para a pesquisa e achou o PR,
em 124 s e US$ 0,16. «oi» leva 3 s e US$ 0,001. «Existe um card sobre feriados marciano» (que não
existe) disse que não achou, e onde procurou, em 168 s e US$ 0,17; «e o outro?» seguiu o fio.

Não verificado: o card completo (`Intencao::Card`) com o modelo de verdade, porque a conta principal
bateu o limite semanal no meio da prova (as duas tentativas devolveram a mensagem do limite, que o
procedimento hoje mostra como «não consegui montar o card»); só os testes de unidade cobrem a
intenção, o estado, a conferência de números e a raiz das sessões. A imagem de um fio também não é lida
pelo roteiro (cai no cérebro livre).
