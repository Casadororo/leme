# leme

Um chat só que lembra do seu trabalho e põe agentes do Claude Code para trabalhar.

Um núcleo em Rust dirige o binário oficial do Claude Code sem modificá-lo: uma sessão longa que conduz a conversa,
uma memória local que esfria sem sumir e confere na fonte antes de afirmar, e ações que rodam
direto quando são internas e pedem uma tecla quando atingem outras pessoas.

- Desenho: [`docs/desenho.md`](docs/desenho.md)
- Plano: [`docs/plano.md`](docs/plano.md)
- Como o leme trabalha: [`diretrizes/diretrizes.md`](diretrizes/diretrizes.md)
- Como desenvolver: [`AGENTS.md`](AGENTS.md) (importado por [`CLAUDE.md`](CLAUDE.md))

## A memória (fase 1)

```sh
cargo install --path .     # o binário leme em ~/.cargo/bin
leme ingest                # lê o que é novo no histórico e nos transcripts da conta
leme recall o que decidimos sobre a fila de e-mails
leme entity tabela:pedidos
leme eval                  # recall@5 nas suas perguntas (abaixo)
```

- `leme ingest` lê o `history.jsonl` e a prosa dos transcripts (`projects/**/*.jsonl`) da conta do
  `config.toml`. Descarta saída de ferramenta, raciocínio, linhas `isMeta` e de sidechain, subagentes
  e linhas acima de 120 KB; redige segredos; extrai entidades; guarda até onde leu cada arquivo. A
  última rodada de uma sessão só entra quando ela fica 30 min parada.
- Tudo vai para `~/.local/share/leme/` (0700): o log `log/AAAA-MM.jsonl` é a verdade, e o banco
  `leme.db` se refaz a partir dele com `leme rebuild`.
- **O que você manda guardar** na conversa («guarda isso», «lembra que…», «anota que…») vira um fato
  com a origem «operador», a frente e a fonte (o arquivo que o leme leu, ou a sua mensagem), e o
  `recall` o traz antes das rodadas, em qualquer frente. Só com as suas palavras no turno: ideia do
  leme e texto de terceiros nunca gravam sozinhos.
- `recall` busca em texto livre (BM25 que esfria com o tempo, `docs/desenho.md`); `entity` busca por
  chave exata, sem recência, e casa pelo final (`pr:12`, `arquivo:pedido.rb`). Os dois conferem as
  PRs, os commits e os arquivos citados com `gh` e `git` (`--sem-conferir` desliga) e aceitam `--json`
  e `-n`. O que foi marcado «não vale mais» na tela de memória do app (abaixo) não volta em nenhum
  dos dois.

### Numa sessão do Claude Code

Pela linha de comando, com a regra `Bash(leme recall:*)` (e `Bash(leme entity:*)`) nas permissões, ou
como servidor MCP somente leitura, com as ferramentas `recall` e `entity`:

```json
{"mcpServers": {"leme": {"command": "leme", "args": ["mcp"]}}}
```

### Configuração

Fica em `~/.config/leme/`, nunca no repositório (`.claude/rules/fronteira.md`). Tudo é opcional.

```toml
# config.toml
backend = "claude"         # "claude" (padrão) ou "agy" (Google Antigravity CLI, modelos Gemini)
config_dir = "~/.claude"   # a conta do Claude Code de onde vem o histórico
agy_dir = "~/.gemini/antigravity-cli" # a pasta do agy de onde vêm os transcripts (quando backend = "agy")
s_dias = 14                # S do ranking de texto livre
piso_recencia = 0.9        # o texto livre esfria até 90% do BM25, nunca abaixo
fuso_horas = -3            # fuso das datas e da hora; sem ela, o da máquina
# teto_fundo_usd = 1.0     # teto por pesquisa; sem a linha, US$ 1 (US$ 6 na complexa); escrita, vale para as duas
modelo_forte = "opus"      # no agy, padrão "gemini-4-neon-high" (aceita aliases: neon, carbon, hydrogen, helium)
esforco_forte = "xhigh"    # no agy, padrão "high"

[[verificar]]              # um comando de conferência (nenhum por padrão); veja «Pensar a fundo»
nome = "validar_consulta"
sobre = "valida o formato da consulta"
comando = ["node", "~/notas/consulta/validar.mjs", "{arquivo}"]
extensao = "sql"

[tarefas.implementar]      # troca o modelo e o esforço de um tipo de tarefa (entender, planejar,
modelo = "opus"            # implementar, revisar); sem esta seção, vale a tabela do operador
esforco = "high"           # (abaixo, «Trabalhos»; docs/medidas.md, seção 6)

# cards.toml: o conector de cards da conta (o quadro, o leme escolhe a cada pedido)
criar = "mcp__<conector>__create_card"   # a ferramenta de criar, com o nome inteiro
ler = "mcp__<conector>__get_card"        # a de reler o card criado
leitura = ["mcp__<conector>__get_card", "mcp__<conector>__board_status", "mcp__<conector>__list_boards"]
                                         # as de ler cards na conversa (só leitura)
campo_texto = "body"                     # o argumento do texto (a primeira linha é o título)
# mexer num card que existe: sem nenhuma destas três, o leme não mexe
mover = "mcp__<conector>__move_card"
comentar = "mcp__<conector>__comment_card"
decidir = "mcp__<conector>__decide_card" # aprovar e recusar; e mover um card que espera uma pessoa
# os nomes dos campos e dos valores, se o conector usar outros (abaixo, os de fábrica)
campo_card = "card_id"
campo_coluna = "column"
campo_comentario = "body"
campo_decisao = "decision"
campo_nota = "note"                      # o que falta, ao recusar
valor_aprovar = "approve"
valor_recusar = "send_back"
valor_mover = "move"
# o que o `ler` devolve (os três últimos são caminhos no JSON, com /)
le_titulo = "title"
le_coluna = "column"
le_decisao = "decision"
le_espera = "/decision_request"          # existe: o card espera uma pessoa
le_aprova = "/decision_request/decisions/approve_to"
le_recusa = "/decision_request/decisions/send_back_to"

# links.toml: frentes ligadas (o que muda numa toca a outra); viram a lista da frente, no topo do app
[[ligacao]]
frentes = ["pedidos", "fretes"]
porque = "a cotação de frete lê a tabela_pedidos"

# repos.toml: repositório → pasta do clone (o cérebro e o trabalhador de pesquisa leem essas pastas)
"acme/loja" = "~/src/loja"

# entities.toml: os padrões da sua organização
[[padrao]]                 # regex; canonico usa os grupos
tipo = "card"
regex = 'https://cards\.acme\.dev/boards/[\w-]+/cards/(\d+)'
canonico = '${1}'
estabilidade = 0.0         # a parte das menções que volta depois de 90 dias

[[schema]]                 # nomes de tabela de um schema.rb ou de um SQL
tipo = "tabela"
arquivos = ["~/src/loja/db/schema.rb"]
ignorar = ["tags"]

[[pastas]]                 # nomes de pasta, por exemplo os módulos de vendor/
tipo = "modulo"
em = "~/src/loja/vendor"

[[nomes]]                  # uma lista literal; «dono/nome» casa a palavra «nome»
tipo = "repo"
nomes = ["acme/loja"]
```

Sem configuração, valem só os padrões genéricos: PR, issue e repositório do GitHub, branch, caminho
de arquivo e commit.

### A avaliação

`~/.local/share/leme/eval/perguntas.jsonl`, uma pergunta por linha, também fora do repositório:

```json
{"id": "q01", "pergunta": "qual PR corrigiu a fila que duplicava pedidos?", "esperado": ["pull/42"], "fontes": ["history.jsonl:120"]}
```

Uma pergunta conta como lembrada se um dos 5 primeiros trechos cobre uma das `fontes` (arquivo e
linha, relativos à pasta da conta) ou contém um dos textos `esperado`. `leme eval --s-dias S --piso P`
compara rankings.

## O vigia do `gh` (fase 2)

```sh
leme vigiar                # uma passada: seus PRs mergeados viram fatos de correção, e o que
                           # mudou nos seus PRs abertos vira uma linha da conversa
leme entity pr:12          # os fatos válidos da entidade, com selo, acima das rodadas
```

- Uma passada é uma busca só no GitHub (`gh api graphql`), por todos os repositórios `dono/nome` do
  `repos.toml` de uma vez: os seus PRs abertos, os que pedem review a você e os seus mergeados.
  Medido com 14 repositórios: antes eram 14 chamadas e ~8,3 s por passada; agora, 1 chamada,
  ~3,3 s e 4 pontos da cota de 5 mil por hora do GitHub. Só o merge novo pede mais uma, o retrato.
- Os seus PRs mergeados desde a passada anterior (na primeira, nos últimos 14 dias) entram assim.
  Cada PR novo vira, sem LLM,
  um fato `correção` de origem `gh`, válido desde o merge e citando a URL e o commit de merge; as
  chaves dele (a PR e o que os padrões acham no título, no corpo e nos caminhos alterados, como
  módulos e tabelas); e um evento `merge` com o retrato da PR (título, corpo até 4 KB, arquivos,
  data e commit). Um PR que já é fato não se grava de novo.
- **Só o que pede ação sua aparece.** A pergunta que a tela responde é «tem algum PR parado por minha
  causa?». Entra: CI vermelho, conflito ou mudanças pedidas num PR seu, review pedido a você, e PR
  seu aprovado com CI verde, pronto para o merge. Cada um diz o que fazer («CI vermelho: ver o que
  quebrou», «esperando o seu review», «pronto para o merge») e conta uma vez só, pelo que mais trava.
  Rascunho seu não entra (o review pedido a você, mesmo num rascunho, entra); mudança pedida que você
  já respondeu com um commit mais novo sai (espera quem revisa); e o conflito que o GitHub volta a
  calcular, ou o CI que recomeça, não tiram o PR da lista até a leitura dizer que passou.
  No app eles ficam numa porta só, «Pull requests», embaixo na barra, com a conta: o clique abre o painel com três
  grupos, «Travados» (os seus, com o motivo), «Prontos para o merge» e «Reviews pedidos», o pedido mais novo primeiro.
  Embaixo deles, sem repetir nem contar no número, vêm os outros: «Em revisão», «Abertos» e «Entraram hoje», e no fim a
  hora da última olhada no GitHub que deu certo. Sem PR nenhum, a porta não aparece. O que o vigia viu (e o merge) deixa de ser
  linha na conversa, mas continua indo para a memória e para o resumo do dia, e a próxima mensagem de
  cada frente leva ao cérebro o que mudou, com os nomes dos PRs e sem os títulos (o de um PR alheio é
  texto de terceiros). A primeira passada só grava o estado.

![O painel «Pull requests» sobre a conversa: em cima, os que pedem ação («Travados», «Prontos para o merge» e «Reviews pedidos»); embaixo, «Em revisão», «Abertos» e «Entraram hoje», com a hora da última olhada; na barra, a porta «Pull requests 4»](docs/prs.png)

- **O resumo do dia:** na primeira abertura do dia, com o leme fechado desde um dia antes, a
  primeira passada do vigia vira um cartão na conversa, sem sugerir nada. «Espera você» traz as perguntas, os
  cartões, os PRs que dependem de você, cada um com o título (é ele o link) e o que fazer, e o trabalho que falhou ou parou sem você mandar; «Saiu», o que foi mergeado, aprovado ou comentado
  e os trabalhos que terminaram enquanto o leme esteve fechado; «Vem hoje», o que a agenda ainda roda. O que você
  resolve sai da lista. O cartão toma o lugar das linhas que ele resume, vira uma linha no dia seguinte, e o `/hoje`
  continua. Sem nada novo nos PRs, não há cartão. Para a conversa abrir sem ele, desligue «Abrir o dia com o resumo» nas
  configurações. O vigia roda antes do ingest e pede os
  retratos dos merges até 6 de uma vez: medido com 30 merges desde ontem, o resumo chegou 10 s depois
  de abrir (eram 22 s com um retrato por vez). Cards que mudaram de coluna e menções no Slack ficam de
  fora: cada leitura é uma chamada de modelo a cada abertura, que o leme não faz sem um pedido seu
  (o leitor do Slack mediu US$ 0,012–0,02 e 24–45 s, em `docs/medidas.md`; o de cards, US$ 0,26 a
  frio, e as ferramentas de leitura dele não dizem o que mudou de coluna).

![A conversa ao abrir num dia cheio: o cartão «Desde ontem às 19:07», com «Espera você» (uma pergunta, um trabalho que falhou e os PRs, pelo título, com o link) e «Saiu» (os PRs que entraram e os trabalhos que terminaram)](docs/resumo.png)
- Fatos e eventos vão para o mesmo log e voltam com `leme rebuild`, com os mesmos ids. Nada se apaga:
  um fato se invalida.

## O chat (fase 2)

```sh
leme frente pedidos        # cria ~/.local/share/leme/cards/pedidos.md: escreva o objetivo e as chaves
leme chat                  # a conversa, numa TUI que cabe num celular por ssh ou tmux
leme chat --demo /tmp/leme-demo   # a mesma TUI com o demo do `leme serve`, sem chamar o modelo
```

![A TUI do leme a 100 colunas: a pergunta, a rota, a resposta, os passos dobrados, o aviso de turno contaminado, o cartão de envio e, embaixo, a linha de estado com a frente e a mensagem sendo escrita](docs/tui.png)

- Há uma conversa só, e quem conduz é o modelo: uma sessão longa do Claude Code, retomada quando o
  app reabre, com o contexto que o próprio CLI compacta. O leme não escolhe assunto, não corta turnos
  e não injeta memória nem regras na mensagem. `@frente` e `/mover` separam um assunto, se você
  quiser. O que o núcleo decide, em código, é o que pode escrever: nada sai sem o seu Enter.
- Ela lê direto (Read, Grep, Glob e comandos de só leitura) as pastas do `repos.toml`, a do próprio
  leme e as de Configurações › Leitura, com os arquivos de segredo negados em todas, além dos fios do
  Slack e dos cards. Consulta a memória e não escreve nem roda nada que mude algo. Parada há 55 min,
  o processo morre e a conversa volta pelo `--resume` da mesma sessão.
- **As regras dos repositórios.** O prompt leva o índice das seções de `AGENTS.md`, `CLAUDE.md`,
  `CLAUDE.local.md` e `.claude/rules/` de cada pasta, e o modelo lê a seção antes de escrever um SQL,
  um comando ou um formato sobre um termo seu. Sem regra escrita, diz que não conhece o processo, em
  vez de inventar.
- **Guardar na memória:** «guarda na memória o essencial» depois de ler um arquivo grava o fato, e a
  conversa mostra «Guardei na memória: …» depois da resposta. O «Desfazer» da linha marca o fato
  como «não vale mais», como a tela de memória, e risca o texto.

  ![O pedido de ler as regras da loja e guardar o essencial: a resposta curta, o rodapé «lembrou 1 · guardou 1 fato» e, embaixo, a linha «Guardei na memória: A consulta de pedidos da loja lê a tabela_pedidos sem UNION e sem HAVING, com um nome de aba por consulta.», com o «Desfazer»](docs/memoria-guardada.png)
- A mensagem leva só o que o núcleo sabe e o modelo não: o que uma tarefa em segundo plano trouxe,
  as análises abertas e o que mudou nos PRs.
- O modelo e o esforço da sessão são do `config.toml`: `modelo_sessao` e `esforco_sessao` (no `agy`,
  com o sufixo `_agy`). O padrão é o Sonnet com esforço alto.
- A cada 5 min, ao lado da conversa, rodam o `ingest` e o vigia do `gh`.
- Cada turno vai para o log: a rodada (mensagem e resposta, redigidas, com a frente) e um registro
  com custo, tempo e o cache do começo do turno. Do 3º turno de um cérebro em diante, um começo que
  escreve mais de 4 mil tokens acende «cache quebrou».
- Comandos: `/frente [nome]`, `/mover <frente>`, `/fundo <pergunta>`, `/tarefas [id]`,
  `/abrir <id>`, `/parar [id]`, `/agenda`, `/cancelar <id>`, `/por-que`, `/custo`, `/hoje`, `/clear`,
  `/sair`.
- **A resposta aparece palavra por palavra** enquanto o cérebro escreve (a primeira chega em ~1 s,
  `docs/medidas.md`), no lugar da linha dos passos, e o texto inteiro a substitui. No app, o texto
  aparece num ritmo de leitura (~65 letras por segundo, mais rápido quando fica para trás, nunca mais
  de 1,5 s atrás do que chegou), e o texto inteiro continua a revelação de onde ela parou: o cérebro
  escreve ~280 letras por segundo, e sem o ritmo a resposta parecia vir de uma vez. Só o texto inteiro
  vai para o log, o banco e `tela.jsonl`. Interrompido no meio, o que já tinha chegado fica como a
  resposta do turno.
- **Um trabalhador demorado não deixa a tela parada:** enquanto ele roda, a linha dos passos mostra o
  que ele está fazendo e o que já fez, em palavras, com os segundos contando
  (`lendo · 45 s · leu 12 arquivos · buscou 4 vezes no código`), sem nome de ferramenta nem de modelo. Essa
  linha não se guarda.
- **A conversa continua na tela ao reabrir.** O que a tela mostra vai para `tela.jsonl` (só
  acréscimo, 0600, redigido), e ao abrir o leme mostra de novo tudo desde o último `/clear`, até as
  últimas 200 mensagens suas e o que veio depois de cada uma. Os passos ao vivo não se guardam: fica
  a linha do fim do turno, com o aviso de turno contaminado quando houve.
- **Um cartão que esperava continua esperando**, no fim da conversa, e diz de quando é («de ontem às
  14:10»): fechar o leme não decide por você. No merge, o CI se confere de novo antes de executar.
- **`/clear` limpa a tela, e só ela**: grava a marca em `tela.jsonl`, e reabrir continua vazio. O log,
  o banco e a sessão do modelo não mudam, então ele continua lembrando da conversa, e a memória
  continua achando tudo pelo `recall`.
- A linha de estado, entre a conversa e a mensagem, mostra a frente atual e o que as teclas fazem
  naquele momento.
- A edição segue o prompt do Claude Code: Alt+Backspace ou Ctrl+W apagam a palavra antes do cursor,
  Ctrl+U e Ctrl+K o resto da linha antes e depois dele, Ctrl+A e Ctrl+E (ou Home e End) vão ao
  começo e ao fim, e Alt ou Ctrl com as setas andam por palavra.
- Shift+Enter quebra a linha onde o terminal tem o protocolo de teclado do kitty. Alt+Enter e `\`
  seguido de Enter quebram em qualquer terminal, inclusive no teclado do celular. O que se cola
  entra inteiro, com as quebras, e não envia.
- ↑ ↓ trazem as mensagens anteriores, guardadas redigidas em `historico-chat.jsonl`; Ctrl+R busca
  nelas. PageUp e PageDown rolam a conversa, sem mouse.
- Ctrl+C (ou `/parar`, ou Esc com a linha vazia) interrompe o turno pelo interrupt do stream-json,
  sem matar o cérebro, e para o trabalhador que estiver rodando. Parado, Ctrl+C pede confirmação
  para sair, e Ctrl+D sai com a linha vazia. Esc limpa a linha.

### A resposta em markdown

![A resposta do demo na TUI a 100 colunas: o negrito e o itálico no parágrafo, os títulos «Onde está» e «O que falta» em negrito e cor, a tabela alinhada como texto com o cabeçalho em negrito, a lista de tarefas com [x] e [ ], o caminho em código, o bloco de código recuado, a citação com a barra e o link sublinhado com o endereço entre parênteses](docs/tui-markdown.png)

- O cérebro responde em markdown, e a TUI o desenha: títulos em negrito e cor, negrito, itálico,
  riscado, código em linha e em bloco, listas numeradas, com marcador e de tarefa (`[x]`, `[ ]`),
  citação com a barra, linha horizontal e tabela alinhada como texto. Um link mostra o endereço
  entre parênteses quando o texto é outro.
- HTML cru aparece como texto, e uma imagem aparece como `[imagem: texto] (endereço)`, sem carregar
  nada. Uma quebra de linha da resposta é uma quebra de linha.
- A resposta que ainda está chegando, palavra por palavra, já sai formatada, no app e na TUI. O
  markdown pela metade desenha o que já dá: uma cerca de código aberta é código até o fim, e um `**`
  sem par fica como está.
- O cartão de proposta mostra o texto exato que vai sair. Só o de uma mensagem do Slack se formata, dentro de cada linha,
  e o endereço de um link fica à vista.

### Slack e o cartão de envio

![A mesma conversa a 40 colunas, a largura de um celular: o cérebro leu o fio, propôs o texto, o turno ficou contaminado e o cartão pede Enter; as linhas do cartão quebram mantendo o recuo](docs/tui-celular.png)

- O modelo lê o Slack direto, pelo conector da conta, com as imagens do fio. O que volta é texto de
  terceiros e deixa o turno contaminado.
- Dali em diante, na mesma conversa, começar um trabalho, conferir uma consulta e pesquisar na web viram
  um cartão que espera o seu Enter: o texto das outras pessoas continua lá e pode ter escrito o pedido.
  Uma pesquisa que você dita («pesquisa na web a versão do Rust») começa direto. A conversa nova leva as
  últimas trocas da anterior, então isso segue valendo nela, mesmo depois do `/clear`.
- Para mandar uma mensagem, o cérebro só propõe (`propor_envio`). O leme recusa a proposta que não
  nasceu num turno aberto por uma mensagem sua. A proposta vira um cartão com o destino e o texto
  exatos: Enter envia, `x` recusa, `e` edita (e o cartão pede o Enter de novo). O cartão espera até você
  decidir: dá para conversar no meio e ter vários abertos. As teclas são de um por vez, o que as mostra,
  e o que chega depois não as toma. Se ele não está à vista, a tecla só o traz de volta, e logo depois de
  um cartão aparecer ou mudar, ou com o texto dele em edição, ela não vale: uma linha embaixo da caixa diz por quê. Se você corrige o pedido, o leme tira o cartão antigo e diz
  por quê; depois de ler mensagens de outras pessoas ele não tira nenhum, e quem recusa é você.
- No Enter, o leme confere de novo que a proposta está aprovada e com o texto que você viu. Então o
  enviador, outro trabalhador que só pode chamar o envio do Slack, uma vez, manda a mensagem com a
  entrada aprovada no lugar da que o modelo escreveu. Depois um leitor confere no destino.
- Tudo vai para `log/acoes.jsonl`, só de acréscimo: a proposta, a edição, a decisão e o resultado.

### Aprofundar

![Um /fundo: a resposta com as fontes, o passo do trabalhador dobrado na linha do turno e o custo dele à parte no /custo](docs/fundo.png)

- Quando a pergunta pede ler muito código ou docs, juntar várias fontes ou raciocinar em vários
  passos, ou quando a memória voltou fraca, o cérebro chama `aprofundar`: o leme sobe o trabalhador
  de pesquisa, um `claude -p` com o modelo e o esforço da tarefa «entender» (Sonnet, alto, por
  decisão do operador; `modelo_fundo` e `esforco_fundo` trocam), só de leitura e sem memória. A
  pergunta que o cérebro marca como complexa (muitas partes, risco alto, causa desconhecida ou
  desenho novo) vai no modelo forte (Opus, xhigh). Ele lê as pastas dos repositórios
  que a pergunta envolve e a do leme ou, quando o cérebro pede, só a web, e devolve a resposta com as
  fontes (`arquivo:linha`, URL), que o cérebro usa para responder. Quem busca na web não lê o seu
  código: se a pergunta precisa dos dois, o cérebro lê o código e junta os dois na resposta.
- Se a conversa já leu texto de outra fonte (Slack, card, web, a saída de uma conferência), a pesquisa na
  web vira um cartão com a pergunta inteira, e só começa com o seu Enter. A que lê só o seu código
  começa na hora.
- `/fundo <pergunta>` força: a mensagem vai ao cérebro com a ordem de aprofundar.
- A pesquisa roda fora da conversa, como tarefa da barra (abaixo), e o passo dobra na linha do
  turno com o tempo e o custo dela; o custo do fim da linha é o do turno inteiro
  (`lembrou 1 · pesquisei (48 s · US$ 0,41) · 55,1 s · US$ 0,444`). O modelo fica no
  detalhe da tarefa. O passo vai ao log à parte do turno, o `/custo` mostra quanto as pesquisas
  gastaram, e o app recebe o passo também como dado (`deep` no fim do turno).
- Cada chamada tem um teto de custo (`teto_fundo_usd`; sem a linha no `config.toml`, US$ 1, e US$ 6
  na complexa). Ao passar dele, a pesquisa para, fica «sem conclusão» na barra, e o que ela já tinha
  fica marcado como incompleto. O «Parar» da ficha dela, `/parar` e Ctrl+C também a
  param.
- O que veio da web deixa o turno contaminado.
- `leme fundo <pergunta>` roda o trabalhador sozinho, em todas as pastas e sem web.

### Pensar a fundo e conferir

![O turno difícil: a consulta respondida pelo leme e o rodapé «pensou a fundo 1 vez · lembrou 1» aberto, com os passos, o tempo e o custo](docs/pensar-fundo.png)

- Num pedido difícil, como uma consulta SQL que segue as regras de um repositório ou o erro que você
  trouxe dela, o modelo pensa a fundo: o resto daquele turno roda no modelo forte
  (`modelo_forte`, padrão Opus, com `esforco_forte`, padrão xhigh), na mesma conversa e sem reiniciar
  nada. O turno seguinte começa no modelo de sempre, e o cérebro pensa a fundo de novo só se o fio
  continua difícil. A resposta é do leme; no rodapé dela aparece «pensou a fundo».
- Para ele conferir o que escreveu antes de responder, liste no `config.toml` os comandos de
  conferência que ele pode rodar (nenhum por padrão). O comando vai inteiro, em lista, sem shell; o
  leme grava o texto num arquivo e põe o caminho no lugar de `{arquivo}`:

  ```toml
  [[verificar]]
  nome = "consulta_leitura"
  sobre = "roda a consulta no banco local, só leitura, com 30 s de teto"
  comando = ["psql", "-X", "-v", "ON_ERROR_STOP=1", "-U", "leme_leitura", "-d", "loja_dev", "-f", "{arquivo}"]
  extensao = "sql"
  prazo_s = 40               # padrão 30 s
  ambiente = { PGOPTIONS = "-c default_transaction_read_only=on -c statement_timeout=30000" }
  ```

  Só os nomes da lista rodam, só num turno aberto por uma mensagem sua, e a saída volta redigida. Se
  a conversa já leu texto de outras pessoas (Slack, card, web, conversa antiga), a conferência vira um
  cartão com o texto exato, e só roda com o seu Enter.
- **Quem garante que o comando só lê é o usuário do banco.** Crie um que só tem `SELECT` e não é
  superusuário, como o `leme_leitura` do exemplo. O `default_transaction_read_only` ajuda contra um
  engano, mas não garante nada: a própria consulta pode desligá-lo.

  ```sql
  CREATE ROLE leme_leitura LOGIN NOSUPERUSER PASSWORD '…';
  GRANT USAGE ON SCHEMA public TO leme_leitura;
  GRANT SELECT ON ALL TABLES IN SCHEMA public TO leme_leitura;
  REVOKE CREATE ON SCHEMA public FROM PUBLIC;  -- só antes do PostgreSQL 15
  ```

  Num comando com `psql`, o leme recusa um texto com `\`, porque ela abre os comandos do próprio
  programa, e um deles roda o shell. Outros clientes, como o `mysql` e o `sqlite3`, têm comandos
  parecidos que o leme não conhece: use a opção deles que os desliga.

### A análise na pasta de um repositório

Ela é só do `backend = "agy"`. No Claude Code, o que ela fazia (investigar, medir, rodar e testar num
repositório) é um **trabalho**: um agente que aparece na barra e com quem você conversa. O que segue
é o comportamento com o `agy`.

![Duas análises na loja: cada pedido com a resposta de que a análise abriu e, quando ela acaba, a do que ela achou. Na barra, as duas; a que parou se retoma ou se encerra por ali](docs/analise.png)

- Um pedido de várias etapas dentro de um repositório do `repos.toml` (seguir um procedimento de lá,
  ler o schema e os dados, rodar e testar localmente, iterar) vira uma **análise na pasta**: o leme
  abre o Claude Code na pasta do repositório, com as instruções, as regras, os procedimentos e os
  conectores daquela pasta e conversa com ele por trás. Ele diz que começou, e a conversa segue livre:
  quando a análise acaba, ele responde na voz dele. Você continua falando só com o leme; no rodapé
  da resposta aparece «trabalhou numa análise no <repositório>», e o tempo e o custo ficam nos passos. Quem para a
  análise não recebe resposta dela.
- Quem decide abrir é o cérebro, só com as suas palavras no turno (texto de Slack, card ou web não
  abre nem guia uma análise), e sem pedir «pode»: analisar e testar localmente é como pesquisar. A
  análise não abre PR, não faz commit nem push e não manda mensagem; mudar código para um PR continua
  sendo um trabalho, e o que sai para outras pessoas continua pedindo o seu Enter.
- Com `backend = "agy"`, o trabalho em segundo plano está desligado: o leme avisa e segue com o chat
  e as análises.
- Com `backend = "agy"`, a análise só lê: o código, os docs, a busca por texto e o histórico (git e
  gh), por ferramentas do próprio leme. Ela sobe numa pasta do leme, e não na do repositório, porque
  o `agy` executaria os hooks e os servidores que o repositório trouxesse; por isso as instruções, as
  regras e os conectores daquela pasta não carregam. Ela não roda teste nem outro comando, não grava
  arquivo, não consulta banco, não busca na web e não lê Slack nem cards, e o teto de custo é
  estimado pelos tokens.
- A mensagem que segue o assunto (o resultado de uma consulta, um erro, «agora melhora a performance
  e testa local») vai para a mesma análise, com o contexto que ela não tem. O que você escreve
  enquanto ela trabalha chega a ela na próxima pausa, como na conversa com o trabalho.
- Parada o tempo das Configurações (padrão 15 min), ela escreve na memória da frente um resumo do que
  fez e para; fica na barra, em «Hoje», com «retomar» e «encerrar». A próxima mensagem do
  assunto, ou «volta naquela análise do rastreio», a retoma de onde parou, com o que ela já sabia.
  Fechar o leme para as análises e deixa todas para retomar.
- Tetos nas Configurações: o custo de cada análise e o do dia, com aviso perto do fim, e quantas
  ficam abertas ao mesmo tempo (para abrir mais uma, a parada há mais tempo para). As permissões são
  as da sua conta e as da pasta, com os arquivos de segredo negados; nunca com as permissões
  desligadas.

## O núcleo para o app (fase 3)

```sh
leme serve                              # lê do stdin e escreve no stdout, um JSON por linha
leme serve --demo /tmp/leme-demo        # o mesmo, com dados e um claude sintéticos
```

- O chat da TUI, sem a tela: o mesmo motor (`src/chat.rs`) pelos tubos do processo. Cada linha do
  stdin é uma mensagem da tela, e cada mensagem do núcleo sai numa linha do stdout; aviso e erro vão
  para o stderr. Cada mensagem é um JSON com o tipo em `t`: a tela manda `line` (uma linha, como na
  TUI), `decide` (aprovar, recusar ou editar um cartão pelo id) e `stop`; o núcleo manda a rota, os
  passos do turno, o texto, o fim do turno com tempo e custo, o cartão, a decisão, os eventos, as
  notas, as tarefas da barra (`task`, nova ou mudada, e `taskgone`) e as ordens agendadas (`agenda`). Os tipos saem do Rust para
  `app/src/protocol/` no `cargo test`.
- **Sem porta e sem token.** Só o processo que subiu o núcleo tem os tubos dele: nenhum outro
  processo da máquina, de nenhum usuário, e nenhuma página aberta no navegador conversa com ele nem
  aprova uma ação no lugar do app. Até a versão com WebSocket, o token ia na linha de comando do
  núcleo, que qualquer processo lê em `/proc/<pid>/cmdline`, e quem tinha o token entrava pela porta.
- O fim do stdin termina o núcleo e os cérebros: o app que o subiu fechou ou morreu.
- `--demo <pasta>` monta na pasta a configuração, duas frentes e um `claude` de mentira, que responde
  sempre o mesmo pelo caminho de verdade (a rota, o MCP do leme, a resposta em markdown com título,
  tabela, lista de tarefas, código, citação e link, o turno contaminado, o cartão e o enviador com o
  portão). Um merge chega como evento logo depois da primeira abertura da pasta. É com
  ele que rodam os testes do app e os prints, e a TUI também o aceita (`leme chat --demo`).

## O app desktop (fase 3)

Electron com a interface em React + TypeScript + Vite, e o núcleo como processo filho (`leme serve`).
Como desenvolver está em [`.claude/rules/app.md`](.claude/rules/app.md); tudo roda sem janela.

![O app no tema claro: à esquerda, a barra; na folha da conversa, a pergunta num balão, a resposta em markdown (parágrafo com negrito e itálico, títulos, tabela, lista de tarefas, código, citação e link) e o rodapé «lembrou 5»](docs/app.png)

- **Na primeira vez,** o leme mostra as pastas de trabalho que achou nos lugares de costume (`~/dev`, `~/Documents/GitHub`…),
  sem abrir nenhum arquivo delas, e você marca as que ele pode ler. «Escolher outra» abre a janela de pasta do sistema, e
  «Começar» grava as marcadas no `repos.toml`. Quem escreve antes de escolher segue sem pastas.

  ![A primeira abertura: «Oi. O que eu posso ler?», as pastas achadas com a caixa de marcar e há quanto tempo cada uma foi mexida, «Começar com 2 pastas» e «Escolher outra»](docs/primeiro-uso.png)

- **Sem a barra do sistema:** no alto vai uma barra fina do leme, com o nome e o botão que alarga a lateral, e ela
  arrasta a janela. Minimizar, maximizar e fechar continuam os botões do sistema; se ele não os der, a janela volta
  à barra dele.
- **Uma tela só:** a barra à esquerda, com o seu trabalho, e a conversa ao lado. O detalhe de um trabalho abre
  numa ficha, à direita, sem cobrir a conversa; memória, pull requests e configurações abrem num painel por cima dela.
- **A barra** tem três grupos: «Precisa de você» (uma pergunta, um cartão, um pedido), «Em andamento» (com os passos à
  vista até dois trabalhos; mais que isso, uma linha cada, e o círculo diz quanto falta) e «Hoje» (o que terminou nas
  últimas 16 horas). O clique leva até a coisa ou abre a ficha. Ctrl+B a alarga, e cada linha passa a dizer o que faz
  agora ou como terminou.
- **Na conversa só fica o que se lê:** o que você disse, a resposta palavra por palavra, o cartão, a pergunta e o
  resultado. Enquanto o leme pensa, uma linha diz o passo de agora; no fim, o rodapé resume («conferiu 4 PRs · subiu 4
  trabalhos») e abre os passos, com o tempo e o custo. Os cartões têm os botões e as teclas da TUI (Enter na caixa vazia
  envia, `x` recusa, `e` edita).
- **O resultado entra quando sai.** Um trabalho que termina traz o resumo, os arquivos e o PR; a conversa segue, e ele
  vira uma linha, que o clique abre. Os que terminam em seguida ficam juntos.
- **O que muda de lugar se move até lá:** a mensagem que você manda, o trabalho que passa de «Em andamento» para
  «Hoje», a ficha que abre. Com «reduzir movimento» no sistema, nada anda.
- **O trabalho é conferido antes de chegar a você.** O pedido vira uma lista de itens, à vista na ficha
  dele. Quando ele para, o leme abre as provas de cada item: o que falta volta ao trabalho, até duas
  vezes; o que passa sozinho (um ambiente ocupado, um CI rodando) espera e tenta de novo; e o que não
  deu chega como «pronto em parte», com o que ficou de fora e por quê (`docs/protocolo.md`). «Pedir o que falta» manda
  os itens que faltaram ao próprio trabalho, e ele continua; «Deixar como está» recolhe o resultado, que fica assim
  também quando você reabre o leme. A resposta curta do trabalho aparece inteira no resultado; a comprida vem em
  resumo, com «Abrir», e a pergunta para você fica à vista. Pediu um passo para depois («e depois me propõe a resposta
  no Slack»)? Quando o trabalho termina, o leme faz o passo sozinho, e o que sai para outras pessoas espera o Enter.

  ![O resultado de um trabalho «pronto em parte»: a resposta, a lista do pedido, com dois itens feitos e, em âmbar, o que faltou e por quê, e os botões «Pedir o que falta» e «Deixar como está»](docs/trabalho-em-parte.png)
- **O leme se conserta.** Reclame dele como de qualquer programa, com um print e meia frase («isso aqui poderia
  recolher»): se o repositório do leme está nas suas pastas, aparece o cartão «Melhorar o leme», com o que vai
  mudar e a foto. O Enter leva até o merge, e uma trava confere o que sai, porque o repositório é público e a
  sua conversa não. Sem o repositório, ele só anota.

  ![O cartão «Melhorar o leme»: a frase do que vai mudar, a foto que o operador mandou, em miniatura, e os botões «Começar», «Editar» e «Recusar»](docs/melhorar-o-leme.png)
- **Precisa de você, na conversa:** a pergunta do trabalho fica junto da caixa, em âmbar, com as opções que ele deu e
  uma linha para responder do seu jeito. Um clique responde ali mesmo, e o trabalho continua.
- **Várias mensagens seguidas.** Mande a segunda sem esperar a primeira: ela entra na resposta em
  andamento, na próxima pausa do leme, e ele responde as duas. A que ele não chegou a ler espera acima da
  caixa, à vista, e vai em seguida. Cada mensagem se grava ao chegar e só sai da conta quando tem um
  destino: respondida, virou um trabalho ou um cartão, ou espera você. Fechar o app no meio não perde
  nenhuma: ao abrir, ele segue com as que ficaram.
- **O que espera você fica marcado.** Uma pergunta que o leme fez e você não respondeu aparece embaixo da
  sua mensagem («precisa de você», com «já resolvi») e na barra, junto das perguntas e dos cartões. O clique na barra
  leva até ela.

  ![O pedido «olha esse print, o total está cortado» com «precisa de você · já resolvi» embaixo, e a mesma linha em «Precisa de você», na barra](docs/pedido-espera.png)
- **A caixa de mensagem** tem o «A fundo» (manda a pergunta como pesquisa, o `/fundo`).
- **Um visual só, claro e escuro:** cinza-grafite, com uma cor de destaque e o âmbar reservado ao que precisa de você.
  Segue o tema do sistema, ou o que você escolher nas configurações. A resposta fica numa coluna de 720 px. A fonte
  (Inter) vai dentro do app: nada vem da web, e ele abre sem rede.
- **Nada do que vem do modelo vira HTML ativo**, porque a resposta pode trazer texto de terceiros
  (Slack, web): HTML cru sai escapado, uma imagem vira o texto alternativo e o endereço, como texto
  (nenhuma imagem remota carrega), e só `http`, `https` e `mailto` saem como link. O clique abre o
  navegador do sistema: a janela nunca navega nem abre outra. No demo, o link só se anota em
  `<pasta>/links-abertos.txt`, sem abrir nada.
- **O cartão de proposta mostra o texto exato**, porque é o que vai ser enviado. O de uma mensagem do Slack mostra o
  negrito, o itálico, o código e os links como chegam lá; se isso esconderia alguma palavra, mostra o texto cru.
- **A ficha de uma tarefa** (o clique na barra, ou o «Abrir» da conversa) mostra o resumo, os passos (numa pesquisa), os arquivos, os
  PRs, as fontes, o que foi pedido a quem fez, o modelo e o custo e, embaixo, a conversa com ela. Enquanto a
  pesquisa roda, a caixa dela leva o que você escreve a ela; a do trabalho é uma conversa com ele, em
  qualquer estado (abaixo).
- **O custo de cada trabalho** fica no fim da ficha dele e entra na soma do `/custo`. Quando o Claude Code já gravou o
  total da sessão, é esse número; até lá (ele grava quando a sessão fecha, o que pode levar uma hora), ou quando o
  total gravado cobre só parte da conversa, o leme soma o uso de cada resposta pelos preços publicados pela Anthropic
  e diz «cerca de». Sem o preço do modelo, mostra os tokens. Trabalhos antigos podem ficar sem custo.

![Uma pesquisa rodando na barra: o título, o que ela faz agora, os três passos com o de agora em destaque e a fonte que já leu](docs/pesquisa-rodando.png)

![A mesma pesquisa pronta: o resultado entrou na conversa, com o título, o resumo, quanto levou e o «Abrir»; na barra, ela passou para «Hoje»](docs/pesquisa-pronta.png)

![Uma pesquisa que termina sem conclusão: o resultado diz onde parou (o commit veio de um repositório que o leme não lê) e o próximo passo](docs/pesquisa-sem-conclusao.png)

![A ficha de uma pesquisa pronta, ao lado da conversa: o título, onde rodou e quanto levou, e a conversa com ela, com a pergunta que você fez depois e a resposta](docs/conversa-da-tarefa.png)

![A mesma tela no tema escuro](docs/app-escuro.png)

![O cartão de uma mensagem no Slack esperando a decisão: o destino em destaque, o texto exato, o aviso de que ele usa mensagens de outras pessoas e os botões Enviar, Editar, Recusar e Ver tudo](docs/app-cartao.png)

- Enter envia, Shift+Enter quebra a linha, Esc para o turno em andamento: o texto congela na hora, e
  «Interrompida.» aparece embaixo do que já tinha chegado. O chat nunca trava.
  Ctrl+, abre as configurações, Ctrl+M a memória e Ctrl+B alarga a barra. Ctrl+V cola uma imagem
  na mensagem.
  Ctrl+Alt+Espaço traz o leme de qualquer programa (abaixo).

![O app no meio de um turno: a pergunta, a resposta chegando no ritmo de leitura e o botão de parar na caixa de mensagem](docs/app-escrevendo.png)
- A resposta de uma análise que acaba depois de você já ter perguntado outra coisa vai para o fim da
  conversa, com o pedido citado em cima; o clique na citação leva até ele.

![A resposta de uma análise que chegou depois de outra pergunta: no fim da conversa, com o pedido citado em cima dela](docs/resposta-depois.png)
- Fechado e reaberto, o app volta com a conversa, como a TUI: o mesmo `tela.jsonl`, desde o último
  `/clear`, e os cartões que ainda esperam a sua decisão vêm no fim.
- **O app e a TUI abertos ao mesmo tempo** sobem um núcleo cada um, sobre os mesmos dados. Os dois
  gravam no mesmo `tela.jsonl`, uma linha inteira por escrita, então o arquivo não se corrompe. As
  duas telas não se sincronizam ao vivo: cada uma mostra a sua conversa, e ao reabrir mostra o que
  as duas gravaram, na ordem em que gravaram (um merge que as duas viram aparece uma vez). O
  `/clear` de uma limpa a reabertura das duas, mas não a outra tela que está aberta. Cada núcleo
  tem o seu turno (`run/turno-<pid>.json`): uma pergunta feita no app enquanto a TUI responde outra
  não apaga nem contamina o turno da TUI, e os cartões de cada um saem certos.

![Três cartões que esperam desde a véspera, um envio no Slack, um merge e um card: na barra, os três em «Precisa de você»; na conversa, cada um diz «de ontem às …»](docs/cartoes-esperando.png)

### A memória à vista: ver e corrigir

- **O painel «Memória»** abre pela porta embaixo na barra ou Ctrl+M (Esc fecha), com quatro listas:
  - as **frentes**, com o cartão de cada uma para ler e editar;
  - os **fatos**, com o selo da conferência, a origem (você, GitHub, histórico, card, trabalho,
    conversa), a fonte e a data;
  - as **entidades**, com quantas vezes apareceram e quantos fatos têm; o clique busca por ela;
  - e a busca no topo, em texto livre ou por chave (`pr:215`, `tabela:tabela_pedidos`), que traz os
    fatos, os trechos de conversa, as entidades e as frentes que casam.

  Cada lista para em 50 e diz «mostrando 50 de N».
- **O «lembrou N» de uma resposta** conta as lembranças que pesaram nela (os fatos e os trechos de
  conversa que a memória trouxe) e abre o painel em «Pesou nesta resposta», com elas.
- **«Não vale mais»**, num fato ou num trecho, tira a lembrança das próximas respostas: o `recall` e
  o `entity` deixam de trazê-la, e o fato sai do fim da mensagem. Vale também para o que você mandou
  guardar na memória. Nada se apaga: a lembrança fica riscada no histórico, com a data, e «Voltar
  a valer» desfaz. A marca vai para o log e o
  `leme rebuild` a refaz.
- **O selo** de um fato que cita um PR é conferido com o `gh` quando o painel abre, em segundo plano, e
  fica guardado por um dia.
- **O cartão editado no painel** vai para `cards/<frente>.md`. Se o arquivo mudou enquanto você
  editava, nada se grava: o painel avisa, mostra a versão de agora, e o seu texto continua na caixa.
- **Pela conversa,** «o que você lembra sobre o 215?» responde com os fatos, um por linha, com a
  data, o selo e a fonte.

![O painel «Memória» aberto pelo «lembrou 5» de uma resposta: em «Pesou nesta resposta», os fatos e os trechos, cada um com a origem, a data e a fonte, um deles com o selo «mergeado ✓» e outro riscado, com «Voltar a valer»](docs/memoria.png)

![As frentes no painel, com o cartão de «Pedidos duplicados» aberto em edição](docs/memoria-cartao.png)

![A busca «pr:215»: os dois fatos do acme/fretes#215, o trecho de conversa que o cita e a entidade, com quantas menções e fatos tem](docs/memoria-busca.png)

### Imagens na mensagem

![A caixa de mensagem com duas miniaturas acima do texto, cada uma com o «×» para tirar](docs/imagens-na-caixa.png)

- Uma imagem entra na mensagem colada (Ctrl+V), arrastada para a caixa ou pelo botão de anexar. Cada
  uma aparece em miniatura acima do texto, com o «×» para tirar. Uma mensagem pode ter só imagem.
- Na conversa, a mensagem mostra as miniaturas, nunca «[Imagem #1]». Um clique abre a imagem grande,
  e o Esc fecha.
- O cérebro recebe cada imagem junto com o texto e a enxerga como o Claude Code enxerga um print. A
  tela reduz antes de mandar o que passa de 1568 px no lado maior, o que o modelo enxerga sem cortar.
- As imagens ficam em `~/.local/share/leme/imagens/` (a pasta 0700, cada arquivo 0600). A conversa e
  a memória guardam só a referência; a conversa que volta ao reabrir pede cada imagem de novo para
  mostrar a miniatura.
- Só com imagem, sem texto, a mensagem vai à frente em que você está, a do topo da barra.
- As imagens de um fio do Slack o modelo lê direto, pelo conector; o turno fica contaminado como com
  o texto do Slack.
- O trabalho que o leme começa no turno (e, no `agy`, a análise) recebe as imagens que você mandou.
  As de um fio do Slack não vão para o trabalho: o leme as descreve no pedido.

![A mensagem na conversa com as duas miniaturas acima do texto, e a resposta](docs/imagens-na-conversa.png)

![A imagem aberta grande sobre a tela escurecida](docs/imagem-aberta.png)

### Configurações, sons, notificações, leitura e o atalho

![O painel curto das configurações: «Avisar com som quando algo precisa de mim», «Enviar o ditado sem conferir», «Abrir o dia com o resumo» e «Todas as configurações»](docs/configuracoes.png)

- **Configurações** pela porta embaixo na barra ou Ctrl+, (Esc fecha): um painel com as três chaves do dia a dia e
  «Todas as configurações», a tela inteira, com as seções à esquerda e uma linha por configuração:
  - **Aparência:** o tema, claro, escuro ou o do sistema;
  - **Conversa:** o modo de leitura (abaixo);
  - **Leitura:** as pastas que o leme lê além das dos repositórios, uma ficha por pasta, e o campo
    que acrescenta outra (`~/notas`). O índice de cada uma vai com a conversa, e o leme procura nelas
    antes de dizer que não sabe; os arquivos de segredo continuam negados, e a sua pasta pessoal
    inteira não entra. Acrescente só uma pasta em que você confia, porque o leme passa a aceitar as
    configurações que vieram nela;

    ![A tela inteira das configurações, na seção Leitura: as pastas que o leme lê além dos repositórios, uma ficha por pasta, e o campo para acrescentar outra](docs/configuracoes-leitura.png)
  - **Editor:** a verificação ortográfica da caixa de mensagem, ligada, e os idiomas dela, português
    do Brasil e inglês de começo. Na primeira vez, o Chromium baixa cada dicionário do servidor do
    Google e o guarda no perfil do app; enquanto um não baixa, a linha do idioma diz que ele está sem
    dicionário, e o leme tenta de novo sozinho;
  - **Sons:** o volume e, para cada acontecimento, ligar ou desligar, escolher entre quatro sons
    (gota, sino, bolha, acorde) e ouvir;
  - **Notificações:** a notificação do sistema para cada caso (um trabalho pergunta algo, um cartão
    espera o seu Enter, uma tarefa terminou, a agenda chama você) e «só com a janela fora de foco»,
    tudo ligado de começo;
  - **Agenda:** os tetos de custo das ordens agendadas, por vez e por dia (a agenda, abaixo);
  - **Análises** (só com o `agy`): quanto tempo parada uma análise na pasta fica antes de parar (padrão 15 min), os
    tetos de custo de cada uma (US$ 10) e do dia (US$ 30) e quantas ficam abertas ao mesmo tempo (3)
    (a análise na pasta, acima);
  - **Atalho:** a tecla do sistema que abre o leme (abaixo) e, quando o leme não a ouve, como ligá-la
    pelo sistema;
  - **Sobre:** a versão, como está a atualização e o botão que abre a janelinha dela.
- Quem guarda é o núcleo, em `~/.config/leme/app.toml` (0600): o app pede cada troca pelo protocolo
  e mostra o que o núcleo devolve. O arquivo se edita à mão, e um campo que falta vale o padrão.
- **Sons**, gerados na hora pelo Web Audio, sem arquivo de som, curtos e baixos: quando uma resposta
  termina e quando algo precisa de você (a pergunta de um trabalho, o cartão que espera o Enter, a
  hora de um lembrete),
  ligados de começo; e quando uma tarefa termina, desligado de começo. Acontecimentos juntos tocam um
  som só, o que mais pede você. Nunca toca pela conversa que volta ao abrir, ao recarregar ou quando
  o núcleo sobe de novo.
- **Notificação do sistema** só para o que precisa de você e o que terminou: a pergunta de um
  trabalho, o cartão que espera o Enter, a tarefa que terminou e a agenda (a hora de um lembrete, a
  novidade de uma ordem agendada). Sai com a janela fora de foco; com o
  leme na frente, fica o som. Seguidas, elas se juntam numa só, como os avisos da conversa («2
  precisam de você», «3 terminaram: 2 trabalhos e 1 pesquisa»), até você voltar à janela. O clique
  traz o leme para a frente, na pergunta, no cartão ou na tarefa (a primeira do grupo). Como o som,
  nunca sai pela conversa que volta ao abrir ou recarregar.
- **Três modos de leitura:** *acompanhar quando estiver no fim* (o padrão) segue o fim só se você já
  estava nele; *acompanhar sempre* vai ao fim a cada coisa nova; *ficar no lugar* nunca anda
  sozinho. Fora do fim, o que chegou conta num botão «N novas ↓» acima da caixa, que leva até lá. O
  texto que chega palavra por palavra conta como coisa nova, e a sua mensagem sempre leva ao fim.

- **Ctrl+Alt+Espaço abre o leme** de qualquer programa: a janela vem para a frente, com o cursor na
  caixa de mensagem, na frente em que você estava; as configurações ou a imagem aberta fecham, e o
  que você escrevia fica. No X11 o leme registra a tecla sozinho. No Wayland o sistema não deixa um
  programa ouvir o teclado, e quem liga a tecla é o próprio sistema: em Configurações › Teclado ›
  Atalhos personalizados, crie um atalho com o comando `leme-app --mostrar` (no AppImage, o caminho
  dele com `--mostrar`; a configuração mostra o comando certo). O mesmo vale se outro programa já usa
  Ctrl+Alt+Espaço.
- **Um leme aberto por vez:** abrir de novo (pelo menu, pelo terminal ou pelo `--mostrar`) traz o que
  já está aberto, sem subir outro núcleo.

![Ficar no lugar: a resposta chega abaixo da vista e a conversa não anda; acima da caixa de mensagem, o botão «1 nova ↓»](docs/novas.png)

- **A barra alarga** pelo botão dela ou Ctrl+B. Numa janela estreita, ela é uma faixa só com os símbolos, e alargada passa por
  cima da conversa.

![A barra larga: cada trabalho em andamento diz o que faz agora, e cada um terminado, como terminou](docs/barra-larga.png)

- **Sem barra de menu.** Copiar, colar, recortar, desfazer e selecionar tudo seguem nas teclas de
  sempre, e o botão direito traz os mesmos, com as sugestões do dicionário na palavra errada e
  «Adicionar ao dicionário». O que vinha do menu virou atalho: Ctrl+= e Ctrl+- (zoom), Ctrl+0 (o
  tamanho normal), F11 (tela cheia), Ctrl+R (recarregar), Ctrl+W ou Ctrl+Q (fechar).

### Voz

O microfone (Ctrl+Shift+M) usa um motor de voz que roda no seu computador e não vem no pacote. Sem
ele, clicar no microfone, usar o atalho ou ligar nas configurações uma opção que depende dele abre um
cartão acima da caixa, com o tamanho do download (cerca de 499 MB no Linux x64) e o botão «Baixar e
instalar»; o microfone nem é aberto. O andamento aparece no próprio cartão, fechar não para o download,
e no fim ele oferece «Gravar agora»: nada grava sozinho. Se falhar, ele diz o motivo e oferece «Tentar
de novo».
Com o cartão fechado, ele volta sozinho no fim; se você estiver escrevendo ou gravando, vem uma linha
com o botão «Abrir», sem tirar o foco.
O estado é conferido no disco a cada clique, e fechar o leme no meio não deixa um motor pela metade.

O ditado reconhece sozinho a língua em que se fala (25 da Europa, com o português e o inglês) e espera ouvir os
termos comuns de quem trabalha com código e os nomes que o leme conhece: repositórios, quadros, módulos e frentes.
O modelo é o [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), da NVIDIA (CC-BY-4.0).

Pelo terminal, o mesmo se faz com `leme voz baixar` (`leme voz status` mostra o estado); os arquivos
ficam em `modelos/`, dentro da pasta de dados. Quem prefere o próprio motor põe o comando em `[voz]`
no `config.toml` (`comando_stt`, sem shell) e nunca vê o cartão.

![O cartão do motor de voz acima da caixa: «Baixando o motor de voz», «133 de 499 MB. Pode continuar usando.», a barra e «Fechar»](docs/voz-motor-baixando.png)

### O dia cheio: nada cresce sem teto

![O demo num dia cheio: na conversa, os terminados em seguida, uma linha cada, o pedido, a resposta «Subi 4 trabalhos…» e a pergunta de um deles junto da caixa; na barra, essa pergunta em «Precisa de você» e 13 trabalhos em andamento, cada um com o círculo do quanto falta](docs/dia-cheio.png)

- **A conversa não enche.** O começo de um trabalho não aparece nela: a barra já o mostra. Os que terminam em seguida
  viram uma linha cada, os quatro últimos à vista e «N prontos antes». Avisos seguidos viram uma linha.
- **A barra cabe na janela:** com três ou mais em andamento, cada um é uma linha, com o círculo do quanto falta. «Hoje»
  mostra os que cabem e «Mostrar as N». Os PRs que esperam você ficam na porta deles, com a conta.
- `LEME_DEMO_DIA=cheio` sobe o demo com esse dia (12 trabalhos, 2 pesquisas, 12 prontas, 30 PRs).
- `LEME_DEMO_PRS=entrou` sobe o demo com um PR de cada estado no painel, e a aprovação e o merge de dois
  PRs que nasceram de um trabalho.
- `LEME_DEMO_FECHADA=1` sobe o demo com a pasta da loja fechada: o primeiro trabalho nela mostra o cartão de liberar.
- `LEME_DEMO_PRIMEIRO=1` sobe o demo como na primeira vez: nenhuma pasta escolhida, e uma pasta pessoal de mentira com
  três repositórios para achar.

### A barra e a ficha (fase 4)

![A janela estreita (900 px) num dia cheio: a barra vira uma faixa com os símbolos, e a conversa fica com o resto](docs/barra-estreita.png)

- À esquerda da conversa, o que o leme começou e roda fora dela, como tarefas: a **pesquisa** (o
  `/fundo`), o **trabalho** num repositório, e o **card**, a **mensagem** e o **merge** aprovados.
  Cada item diz o que está fazendo, se precisa de você e o que entregou. Nada mais entra: o que
  você abriu à mão no seu terminal fica no seu terminal.
- Seis estados: **precisa de você** (o trabalho parou numa pergunta), **pronto**, **sem conclusão**
  (a pesquisa que esbarrou numa parede e diz onde), **rodando**, **falhou** e **parado**. O que
  precisa de você vem primeiro, e o clique leva à pergunta, na conversa.
- O clique abre a ficha: o texto inteiro, os passos, os arquivos, os PRs, o modelo e o custo, e a conversa com
  ela. **Parar** para a pesquisa ou o trabalho (a pesquisa devolve o que tinha).
- Na TUI, `/tarefas` mostra a mesma lista, e `/tarefas <id ou parte do nome>`, o detalhe de uma;
  `leme tarefas` faz o mesmo na linha de comando. `/parar <id>` para uma.
- Pela conversa também: «para a pesquisa do lote» faz o cérebro achar a tarefa e pará-la, com as
  suas palavras.

#### As frentes ligadas

![O topo da barra na frente pedidos: o nome da frente aberto na lista, com «fretes» (a cotação de frete lê a tabela_pedidos) e «geral», a conversa principal](docs/frente.png)

- Fora da frente geral, o nome dela aparece no topo da barra. O clique lista as ligadas a ela no `links.toml`
  (acima), com o porquê, e a escolhida passa a ser a da conversa (`/frente <nome>`). Quando o leme troca de frente
  sozinho, a sua mensagem traz «voltar para …».
  Na TUI, a linha de estado mostra `pedidos ↔ fretes`.

#### Começar um trabalho num repositório

![O operador pede um trabalho na loja: a mensagem diz «virou trabalho», com «Parar» ao lado, o leme responde que começou, e o trabalho entra na barra, com o que faz agora](docs/trabalho.png)

- Peça na conversa («começa um trabalho na loja para corrigir a importação»): o cérebro escreve o
  briefing e o leme começa o trabalho na pasta do repositório (`repos.toml`), com o modelo e o
  esforço do tipo da tarefa e o modo de permissão padrão da sua conta. Por baixo, é um `claude --bg`
  com o nome `leme · <nome>`, numa cópia só dele dentro do repositório, que segue o `CLAUDE.md`
  daquela pasta e, se ela tem o jeito dela de separar os trabalhos, o jeito dela;
  na tela, é uma linha da barra, com a ficha dele.
- Numa pasta em que você ainda não deixou o Claude Code trabalhar, o pedido vira um cartão que diz o que liberar
  significa. «Liberar de vez» (o Enter) a deixa aberta para os próximos; «Só desta vez» vale para esse trabalho, e a
  pasta fecha de novo quando ele acaba; com «Não», nada começa.

  ![O cartão da pasta fechada: o pedido do trabalho, o aviso do que liberar significa e os botões «Liberar de vez», «Só desta vez», «Não», «Editar» e «Ver tudo»](docs/cartao-liberar.png)

- Quando ele termina, a tarefa fica «pronto» com um resumo de duas linhas, o resultado entra na conversa
  com a resposta (ou o resumo, se ela for comprida), os arquivos e o PR, e a ficha mostra a última mensagem dele inteira. A conversa recebe o
  resumo na próxima mensagem. O resumo é de um Sonnet com esforço médio, sem ferramenta nenhuma, que só lê a
  última mensagem.
- O leme acompanha os trabalhos que começou a cada 3 s, no app e na TUI, só enquanto há um que não
  acabou (~50 ms por leitura, nenhuma chamada ao modelo).

![O mesmo trabalho pronto: a sua resposta com a pergunta citada e o resultado, com a resposta, os dois arquivos que mudou e o PR aberto; na barra, ele passou para «Hoje»](docs/trabalho-pronto.png)

- **Quando o trabalho precisa de você**, ele termina a vez dele com a pergunta e, se couber, até 4
  opções (o briefing pede isso). A tarefa fica «precisa de você» com a pergunta à vista, e a
  conversa a mostra em âmbar, junto da caixa, com as opções e uma linha para responder com as
  suas palavras. A resposta vai ao trabalho sem passar pelo cérebro, e ele continua de onde parou. O
  «Abrir» da pergunta leva à ficha, com a conversa inteira (abaixo). Você nunca abre um terminal para isso.

![Um trabalho parado numa pergunta: em âmbar, o título, a pergunta, as opções «Ficar com o primeiro» e «Ficar com o último» e a linha «ou responda do seu jeito»; na barra, ele está em «Precisa de você»](docs/pergunta.png)

- O tipo da tarefa escolhe o modelo e o esforço, por decisão do operador (`docs/medidas.md`, seção
  6):

  | O quê | Modelo e esforço |
  |:-|:-|
  | entender e implementar (o padrão), e a pesquisa | Sonnet, alto |
  | revisar | Opus, alto |
  | planejar, o trabalho ou a pesquisa marcados como complexos, o turno difícil e as análises | Opus, xhigh |
  | o muito simples: título, resumo, Slack e cards | Sonnet, médio |

  Haiku só quando você o escreve, no pedido ou no `config.toml`, ou o escolhe em Configurações › Regras (nem os subagentes do Claude Code o
  usam por conta própria), e nenhum padrão usa esforço baixo.
  «Começa um trabalho no Opus» força outro modelo; «a partir de agora usa Opus para isso», ou
  Configurações › Regras, muda dali para a frente, e vale também para o que for marcado como
  complexo; o `[tarefas.<tipo>]` do `config.toml` troca o padrão de um tipo.
- Quando a ideia é do leme, ele a diz numa frase no fim da resposta («se for para corrigir já, abro
  um trabalho na loja que…»), sem cartão. «pode», «manda» ou «sim» na mensagem seguinte começam o
  trabalho como pedido seu; se você mudar de assunto, a oferta morre.
- Quando a conversa leu texto de terceiros (Slack, web, ou uma lembrança que o traz, como a de uma sessão
  de trabalho), o trabalho pedido vira um cartão com o briefing
  exato: Enter (o botão «Subir») começa, `e` edita o briefing, `x` recusa.
- O briefing vai num arquivo em `~/.local/share/leme/agentes/`: o pedido, o cartão e os fatos da
  frente, e as regras da rotina «Delegar a um agente em background» de `diretrizes/`.
- Se a pasta do repositório ainda não está liberada, nada começa e o leme diz o que fazer: abrir
  `claude` nela uma vez e aceitar a pergunta de confiança.
- `leme trabalho <repo> <pedido>` começa um trabalho pela linha de comando.

#### As regras de trabalho

![A seção Regras das configurações, com as que vêm com o leme, cada uma com a chave de ligar](docs/configuracoes-regras.png)

- O leme já vem com estas: um trabalho por PR, com ajudantes só para procurar, ler e conferir; cada
  trabalho na sua cópia, dentro do repositório; o modelo e o esforço por tipo de trabalho; e o leme
  limpa o que abriu quando o PR fecha, ou um dia depois se não houve PR.
- Mude em Configurações › Regras, e vale na hora, ou pela conversa («a partir de agora usa Opus para
  isso», «não faz mais cópia»), e aí a mudança vira um cartão que espera o seu Enter. Cada uma diz se é
  a padrão ou a sua e volta ao padrão num clique. Dá para acrescentar as suas e desligar uma: o texto
  que você escreveu fica guardado e volta quando você a liga.
- O que você mudou fica em `~/.config/leme/regras.toml`, e uma versão nova do leme não toca nele.
- Uma regra vale no trabalho seguinte e na próxima mensagem. Ela não libera nada: o seu Enter e os
  bloqueios continuam iguais, e a pesquisa na web nunca recebe as suas regras.
- A limpeza nunca descarta: com arquivo sem commit, commit que não foi enviado, PR aberto ou sessão
  rodando (também a que você abriu num terminal, dentro da cópia), ela fica. O que o git ignora, como
  um `.env.local`, sai com a cópia. O trabalho que já saiu ainda responde: se você escreve a ele, uma cópia
  nova volta ao mesmo lugar, e a sua pasta não é tocada. Se ela não puder ser criada, o trabalho não
  acorda, e o leme diz por quê. Num repositório com um jeito próprio de separar os trabalhos, a cópia quem
  cria é o trabalho: sem ela, ele acorda na sua pasta, avisado de criar outra antes de mudar algo.

#### A conversa com o trabalho

![A ficha do trabalho que precisa de você, ao lado da conversa: os arquivos, o PR, a mensagem dele e a pergunta com as opções; embaixo, a caixa da conversa com ele](docs/pergunta-aberta.png)

- A ficha traz, embaixo, uma conversa direta com o trabalho:
  o que você escreve aparece na hora, ele responde ali, e a troca inteira fica guardada, também depois
  de fechar o app. Vale com ele rodando, parado numa pergunta ou já acabado, e quantas mensagens você
  quiser seguidas.
- Se ele está no meio de uma ferramenta, a mensagem espera a pausa dele, e até lá você a edita ou tira.
  A que não chegou fica na conversa com o motivo e **tentar de novo**.
- Acima dela, o resumo, o plano (recolhido quando ele acaba), só os arquivos que ele mudou desde que começou, os PRs
  do pedido e os que ele abriu, e o que foi pedido a ele.
- Pela conversa principal também: «diz ao trabalho das settings: só o backend» faz o cérebro achar o
  trabalho e levar as suas palavras; uma ideia dele não vai.
- Por baixo, o leme para a vez do trabalho (`claude stop`) e o acorda com a mensagem
  (`claude --bg --resume <conversa> <texto>`): a mesma conversa, com o mesmo modelo e esforço.
- Na TUI, `/abrir <id>` abre a mesma conversa; editar, tirar e tentar de novo, só no app.

![A ficha de um trabalho que roda: duas mensagens que ele ainda não recebeu, «só o backend» e «a tela de configurações fica para outro PR», cada uma com editar e tirar](docs/trabalho-conversa-antes-da-pausa.png)

#### Dizer à pesquisa que roda (fase 5)

- Enquanto uma pesquisa roda, a caixa da ficha dela fala com ela: o que você escreve ali
  vai a ela na próxima pausa, o fim da ferramenta que está rodando, e ela segue com isso. Se ela já
  tinha terminado, escreve o resultado de novo, com a mensagem.
- Até a pausa, a mensagem espera numa fila acima da caixa, com **editar** e **tirar**. Lida, ela sai da
  fila, e a conversa diz «você disse «…» · lida». Várias vão juntas, numa só; a pesquisa que acabou
  antes marca «não foi: a tarefa acabou antes».
- Até 20 mensagens por ler, de até 8000 caracteres cada.

#### Abrir um card

![O operador pede um card para a dedup em lote: o cartão mostra o quadro que o leme escolheu, o texto exato com o título, «Por quê: …» e os botões Criar card, Trocar quadro, Editar, Recusar e Ver tudo](docs/card.png)

- Peça na conversa («abre um card para a dedup em lote»). O leme escolhe o quadro a cada pedido,
  sem lista fixa: olha os quadros que existem agora e o que a memória diz de
  onde cards parecidos foram parar. O cartão mostra o quadro e o porquê, com a alternativa que ele
  pesou. Sem um quadro claro, ele pergunta numa frase.
- Card de um problema que alguém relatou (um fio, um print) sai mapeado: o leme descobre de que
  tela e de que repositório é o problema, lê o código lá e escreve no card a tela, o
  componente, o arquivo, a causa geral, onde mais o padrão se repete e o que fazer. A explicação do
  fio é o ponto de partida, não a causa. Se você pediu para mapear antes («mapeia», «investiga»,
  «olha antes») e ele tentar propor sem ter lido código, o próprio leme recusa e
  manda mapear.
- Criar card é visível a outras pessoas, então vira sempre um cartão com o texto e o quadro exatos:
  Enter cria, `e` edita o texto, `q <quadro>` troca o quadro, `x` recusa. O botão «Trocar quadro» mostra o
  de agora, a alternativa e aqueles em que você já criou card, a um clique, e «Outro…» para escrever o nome.

  ![O mesmo cartão com «Trocar quadro» aberto: os quadros em botões, o de agora marcado, e «Outro…»](docs/card-quadros.png)

- Quem cria é um trabalhador com só a ferramenta de criar do conector de cards da sua conta, e o
  portão só deixa passar o quadro e o texto aprovados. Depois, outro trabalhador relê o card e
  confere o quadro e o texto; o cartão mostra o resultado («card criado e conferido: …»).
- Cada card criado fica na memória com o quadro e o motivo, e cada troca de quadro também, como sua:
  é assim que o leme aprende onde as coisas vão.
- O conector vem do `cards.toml` (acima): sem a ferramenta de criar e a de reler, o leme não oferece
  card.
- Cole o link ou diga o número de um card na conversa e o modelo o lê direto, com os comentários (ou
  o estado do quadro, a caixa de entrada), pelas ferramentas de `leitura` do `cards.toml`. Ponha ali só
  ferramentas de leitura, e nenhuma que conte presença no quadro ou assuma card. O que volta é texto
  de terceiros, como o do Slack.

#### Mergear um PR (T3)

![O cartão de um merge, marcado «Difícil de desfazer»: o PR, o que o leme conferiu (CI verde, 1 aprovação, sem conflito, 3 arquivos, +46 −7), o campo com o nome do PR digitado e o botão «Fazer merge»](docs/merge.png)

- Mande na conversa («mergeia o acme/loja#32»). Merge é difícil de desfazer: o leme só propõe com a
  sua ordem no turno, e o cartão só aprova com o nome do PR digitado, no campo do cartão ou na caixa
  de mensagem. Enter sozinho não aprova, e um T3 não se edita.
- O merge vai no head que o cartão mostrou (`gh pr merge --match-head-commit`): se alguém empurrou um
  commit depois, nada é mergeado e o leme diz o head novo. Depois, ele relê o PR e confere que entrou.

```sh
npm --prefix app ci --ignore-scripts        # o Electron baixa o binário dele na primeira execução
npm --prefix app run dev                    # compila o núcleo, sobe o Vite e o Electron headless (CDP na 9222)
LEME_DEMO=/tmp/leme-demo npm --prefix app run dev   # o mesmo, com o núcleo do demo
npm --prefix app run typecheck
env -u DISPLAY -u WAYLAND_DISPLAY npm --prefix app run test:e2e
npm --prefix app run dev:window             # a janela de verdade, só quando você quiser vê-la
```

- O processo principal sobe o núcleo (`leme serve`) e é o único que fala com ele, pelos tubos. A
  interface manda e recebe as mensagens do protocolo pela ponte do preload (o IPC do Electron), e
  nada mais: ela não sabe onde está o núcleo nem tem como abri-lo por fora.
- O processo principal guarda o que a interface precisa para se refazer: a conversa desde o último
  `/clear` (começando pela que o núcleo trouxe de `tela.jsonl` ao subir), sem os pedaços de texto, e
  as tarefas como estão. A interface que recarrega pede isso de novo e recebe, depois, o que vier.
- Em desenvolvimento, o núcleo vem de `target/debug/leme`: um `cargo build` novo o reinicia, e a
  interface recebe a conversa do núcleo novo; o Vite troca a interface na hora.
- Com o `npm run dev` no ar, o MCP `leme-app` do `.mcp.json` enxerga a janela pela 9222.

### A agenda: ordens que se repetem e lembretes (fase 5)

![O app com quatro ordens dadas na conversa, cada uma com a resposta curta do leme; na barra, as que esperam a vez, com quando rodam, e a que achou novidade em «Hoje»](docs/agenda.png)

- **Uma ordem dada na conversa** («durante o deploy de hoje, de 15 em 15 minutos, confere a versão no
  ar e me chama quando subir»; «toda segunda às 9h, os meus PRs abertos há mais de 3 dias») fica
  guardada e roda a pesquisa (o trabalhador só de leitura do aprofundar) na hora marcada ou a cada
  intervalo. Sem novidade, fica quieta: nada na conversa nem nas tarefas, só «sem novidade» na linha
  dela. Achou, vira uma tarefa pronta na barra, com a linha «a ordem «…» achou novidade» na conversa
  e a notificação do sistema de «precisa de você».
- **A ordem guardada nunca aprova nada:** ela só lê. O que sai para outras pessoas continua pedindo o
  Enter (ou o nome digitado) num turno seu. Por isso uma ordem roda a pesquisa, e nunca um trabalho
  num repositório: achou algo para corrigir, você pede o trabalho a partir da tarefa.
- **Uma ordem que busca na web** não se agenda num turno que já leu texto de outra fonte. Mande só o
  pedido, numa mensagem à parte.
- **Lembrete**, no mesmo agendador: «me lembra de conferir a versão no ar às 17:30». Na hora, uma linha
  com o sino na conversa («Lembrete: conferir a versão no ar»), o som e a notificação do sistema de
  «precisa de você» (Configurações › Notificações, «A agenda chama você»).
- **Espera:** «me avisa quando o protótipo do card 12 ficar pronto». A pesquisa só vê repositórios,
  GitHub e a web, então o que mora num conector é olhado por um trabalhador à parte, só com as
  ferramentas de leitura da conta: as de `leitura` do `cards.toml` e as do `esperas.toml`
  (`~/.config/leme/esperas.toml`):

  ```toml
  # Só ferramentas de leitura, pelo nome inteiro (mcp__<conector>__<ferramenta>).
  leitura = ["mcp__prototipos__listar", "mcp__prototipos__ver"]
  ```

  Ela olha a cada 30 min (no mínimo 15), de segunda a sexta das 8h às 19h, e acaba quando acontece, ou
  em 7 dias se você não disser outro fim. Achou: uma linha na conversa, com o link, o som e a
  notificação de «precisa de você». Ela só avisa, nunca age. O que os conectores não alcançam o leme
  diz na hora e oferece um lembrete com hora; login vencido ele avisa uma vez e volta a olhar sozinho
  quando você entra de novo. Com o `agy`, não há espera.
- **Ver e cancelar:** «o que está agendado?» e «cancela a do deploy» na conversa; na barra, em «Em
  andamento», a ordem com quando roda e «cancelar». Na TUI,
  `/agenda` e `/cancelar <id>`.
- **Acaba sozinha:** «até achar», «até as 18:00», «hoje». Uma ordem de intervalo sem fim dito acaba no
  fim do dia. O intervalo mínimo é de 5 min, e cabem 20 ordens ativas. Três vezes seguidas sem
  conclusão (a pesquisa que não concluiu, um erro), ela para e diz isso numa linha.
- **Com o leme fechado, nada roda.** Ao abrir, uma linha só, logo abaixo da abertura, diz o que passou
  («com o leme fechado: o lembrete «revisar o PR do frete» era hoje às 19:25»), e cada ordem segue da
  próxima vez, sem rodar as que perdeu.
- **Teto de custo** por vez (US$ 0,30) e por dia (US$ 3,00, todas as ordens somadas), em Configurações
  › Agenda. Passou do teto por vez, a ordem para
  de se repetir, diz o motivo numa linha e guarda o que achou, marcado como incompleto; no teto do
  dia, nenhuma roda até amanhã (a de uma vez só fica para o dia seguinte, à mesma hora), e o leme
  avisa uma vez.
- Roda uma de cada vez, e com o app e a TUI abertos juntos, só um dos núcleos roda cada vez.
- **Acabou o limite de uso da conta:** nada conta como feito. O leme diz numa linha que o limite
  acabou e quando volta, e segue sozinho quando ele volta: a ordem roda de novo, a pesquisa continua
  do que tinha e o trabalho num repositório retoma a mesma conversa. Com o leme fechado na hora, o
  trabalho retoma ao abrir; a pesquisa para.

![A conversa ao abrir: «com o leme fechado: o lembrete «revisar o PR do frete» era hoje às …»; depois, a ordem de toda segunda, a pergunta «o que está agendado?», a resposta e, no fim, o lembrete que chegou na hora](docs/agenda-conversa.png)

### Instalar e atualizar

Cada release (uma tag `v*`) traz o `.deb` e o AppImage na página de Releases do repositório.

- **AppImage:** baixe, `chmod +x leme-*.AppImage` e abra. Não precisa do `libfuse2` nem de nada
  instalado.
- **`.deb`:** `sudo apt install ./leme_*_amd64.deb`. O app fica no menu como «leme» e no terminal
  como `leme-app`, para não tomar o nome do `leme` da linha de comando.
- **A atualização é sozinha, se você quiser:** ao abrir e a cada 4 horas, o app procura uma release nova
  no GitHub, sem precisar de login. Com «Atualizar sozinho» ligado (o padrão), baixa e avisa, e ela entra
  quando você fecha o app. Desligado, só avisa: nada baixa nem entra sem o clique. O AppImage se troca
  sozinho; o `.deb` pede a senha.
- **A janelinha de atualização** abre pelo botão «Versão X» da barra lateral, quando há versão nova, ou
  em Configurações › Sobre. Ela mostra a versão instalada e a nova, o que mudou, a última procura e o
  botão da vez: «Procurar agora», «Baixar a X», o andamento do download e «Reiniciar e atualizar». Se há
  algo em andamento, ela diz antes do clique o que acontece com ele.
- O perfil do Chromium (cache, cookies) fica em `~/.config/leme-app`, fora da configuração do leme.

```sh
npm --prefix app run dist        # compila o núcleo em release e gera .deb e AppImage em app/release/
LEME_APP=$PWD/app/release/linux-unpacked/leme-app \
  env -u DISPLAY -u WAYLAND_DISPLAY npm --prefix app run test:e2e    # os testes no app empacotado
```

## Licença

[FSL-1.1-MIT](LICENSE.md) (Functional Source License 1.1, com o MIT como licença futura), uma licença
«fair source», não «open source» no sentido da OSI.

- Qualquer pessoa ou empresa pode usar, modificar e redistribuir o leme de graça, inclusive no
  trabalho.
- Não pode vender o leme nem oferecer um produto ou serviço que concorra com ele.
- Cada versão vira MIT dois anos depois de lançada.
