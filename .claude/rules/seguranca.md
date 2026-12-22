# Segurança: o que o núcleo garante, não o prompt

Uma regra que só está no prompt é uma regra que o modelo pode esquecer. Tudo abaixo é código do
núcleo, com teste.

## O CLI oficial, sem modificar

- O leme roda o binário oficial configurado (`claude` ou `agy`, via `backend = "claude" | "agy"`)
  como ele é, com o login do próprio usuário. Nunca lê, copia ou repassa token OAuth, e nunca chama
  a API com a credencial da assinatura.
- Só flags que aparecem no `--help` do CLI escolhido. Flag escondida não entra, e
  `--dangerously-skip-permissions` nunca entra.
- **Uma conta só:** o `CLAUDE_CONFIG_DIR` (ou o login ativo do `agy`) vale para cérebros,
  trabalhadores e agentes. Nada de rodízio de contas.
- **Portão no `agy`:** como o `agy` não tem `--restricted`/`--tools`/`--allowedTools`, o cérebro e
  os trabalhadores estreitos sobem com um plugin de workspace (`.agents/plugins/leme/` ou
  `run/w-<id>/.agents/plugins/leme-worker/`) cujo hook `PreToolUse` (`matcher: "*"`) chama
  `leme portao <regra>` em toda ferramenta. O portão aplica allowlist rígida (só leitura dentro de
  `pastas` sem segredos, `run_command` conferido por `history.rs`, web só na pesquisa com web e MCP
  do servidor/conector aprovado com argumentos conferidos) e recusa todo o resto (escrita, browser,
  subagente, MCP desconhecido, segredos). Como hooks de workspace do `agy` são *fail-open* se o
  processo sair com código diferente de `0` ou stdout inválido, no modo `agy` o `leme portao` **sempre**
  sai com código `0` e imprime JSON válido (`{"decision":"allow"}` ou
  `{"decision":"deny","reason":"portão do leme: ..."}`), inclusive em erro de parsing. Com o
  executável do leme sumido (trocado com o processo vivo), o plugin não se grava, e o hook já gravado
  imprime a negação. O caminho de uma leitura ou busca é conferido também depois de seguir as
  ligações simbólicas, dois valores para o mesmo campo são recusados, e a busca numa pasta que tem
  um arquivo de segredo dentro é recusada se os `Includes` o pegariam.
- **A autorização do `agy` é a segunda trava** (medido no 1.6.1 com um modelo de mentira). Ele não
  roda comando nem grava só porque o hook respondeu «allow»: quem libera é o `permissions.allow` do
  `--settings`, e um hook que falha é ignorado, então o que está ali roda sem o portão. Por isso o
  `allow` (`history::agy_grants`) só tem, pasta por pasta, `git -C <pasta>` com `log`, `show`,
  `diff`, `rev-parse`, `merge-base`, `ls-tree`, `cat-file`, `branch --list` e `tag --list`; o `gh`
  de leitura sem o `api`; os conectores ferramenta por ferramenta; e `write_file` só na pasta do
  trabalho. `git push` e `gh pr merge` vão no `deny`. Nunca `--mode`: em `accept-edits` a escrita
  passa em qualquer pasta. O portão recusa antes, com o motivo, o comando que o `agy` não
  autorizaria, porque a recusa do `agy` encerra o turno calado.
- **O que um hook quebrado ainda deixa no `agy`:** ler o que há nas pastas, inclusive arquivo de
  segredo, e buscar na web (o `agy` não pede autorização para nenhum dos dois); um `git log
  --output=` que grava um arquivo; no trabalho, gravar em qualquer lugar do repositório; e um
  trabalhador de conector usar a própria ferramenta sem a conferência do texto.
- **Com o `agy`, o trabalho em segundo plano está desligado** (`agents::jobs_on`): começar, executar
  uma proposta e retomar são recusados, e o cérebro nem vê a ferramenta. O chat e as análises
  seguem.
- **A análise na pasta no `agy` só lê.** O plugin do portão e o agente da análise (`leme-analise`,
  só com `read_file`, `run_command`, `manage_task` e `search_web`) entram por `--add-dir`, sem tocar
  em arquivos do repositório. O `agy` 1.6.1 não tem busca nem listagem: ela lista os arquivos com
  `git ls-tree` e os lê. Nada escreve, roda código, fala com MCP, abre subagente ou navegador. O
  teto por análise vale sobre uma estimativa tirada dos tokens (`agy::USD_PER_MTOKEN`).

## O app fala com o núcleo só pelos tubos

- O app sobe o núcleo (`leme serve`) e conversa com ele pelo stdin e pelo stdout, uma mensagem JSON
  por linha. Não há porta nem token: só o processo que subiu o núcleo tem os tubos, então nenhum
  outro processo da máquina e nenhuma página do navegador manda mensagem ao núcleo ou aprova uma ação
  no lugar do operador.
- Segredo nunca vai na linha de comando de um processo: `/proc/<pid>/cmdline` é legível por qualquer
  usuário da máquina.
- A interface não recebe nada que abra o núcleo por fora: o preload expõe só mandar e receber as
  mensagens, e o processo principal aceita mensagem só da janela do leme.
- Teste: o núcleo não tem socket de rede aberto, e nada que não seja protocolo sai no stdout dele
  (`tests/serve.rs`).

## O cérebro não age

- O cérebro é uma sessão só, que conduz a conversa. Roda com `--restricted --tools Read,Grep,Glob,Bash
  --disable-slash-commands --mcp-config <leme> --allowedTools mcp__leme,<os começos do histórico e as
  leituras de cards e Slack> --add-dir <as pastas do repos.toml, a do leme e as extras>`: lê a
  memória, o código e os docs dessas pastas, o histórico delas, o GitHub (o portão do histórico,
  abaixo), os fios do Slack e os cards, e pede ações ao núcleo. Quem age são
  trabalhadores estreitos, cada um com só as ferramentas da sua ação. A única saída do cérebro para
  fora continua sendo a proposta (texto e destino exatos + Enter).
- **Sobe numa pasta vazia** (`<dados>/cerebro`), como os trabalhadores. A regra do portão, o turno e
  os marcadores ficam na `run/`, que nenhuma ferramenta dele alcança, nem para ler: está nas `negar`
  da regra, com as conversas do Claude Code, e uma busca numa pasta que as contém também é recusada.
- **Conversas antigas só pelo núcleo** (`ler_conversa`): devolve pedidos e respostas, sem o que as
  ferramentas trouxeram, com os segredos redigidos, e contamina o turno. Das conversas do próprio
  cérebro ele lê só o resultado grande que o CLI salva (`tool-results`), e a leitura contamina.
- **O portão cobre toda ferramenta:** um hook `PreToolUse` com matcher `.*` (`leme portao`) só deixa
  passar as de leitura, as do leme e os comandos de leitura do histórico; qualquer outra, de qualquer
  conector, é recusada (`tests/portao.rs`). Leitura de conector contamina o turno, pelo hook e pelo
  núcleo ao ver a chamada: um hook que não roda não bloqueia no CLI, e o turno não fica limpo.
- **Só os conectores que ela lê conectam:** os outros da conta saem por `deniedMcpServers` e por
  `permissions.deny`. Sem leitura de conector configurada, `--strict-mcp-config` e
  `ENABLE_CLAUDEAI_MCP_SERVERS=false`.
- No `agy`, a sessão usa o mesmo portão e não lê conector: propõe pelo cartão.
- **Pensar a fundo** (`pensar_fundo`) só troca o modelo e o esforço do próprio processo, pelos
  pedidos de controle do stream-json: as ferramentas, o portão e os segredos negados ficam os mesmos.
- **Conferir** (`verificar`) roda só os comandos que o operador listou em `[[verificar]]` no
  `config.toml` (nenhum por padrão), pelo nome, sem shell, com prazo, num turno aberto por ele. O
  cérebro manda só o texto, que vai num arquivo; texto que cita arquivo de segredo não roda, a saída
  volta redigida e o turno fica contaminado. A ferramenta de comandos continua só com o `git` e o `gh`
  de leitura.
- **Segredos:** uma regra de permissão do `--settings`, igual no cérebro e nos trabalhadores, nega o
  Read e o Grep em `.env*`, `*.pem`, `*.key`, `id_rsa*`, `id_ed25519*`, `*credentials*`,
  `*secret*`, `.kamal/secrets*` e `tmp/local_secret.txt`. A busca numa pasta inteira também pula
  esses arquivos (testado com isca). O Glob ainda lista os nomes.
- **Níveis, decididos no núcleo:**

  | Nível | Exemplos | Como roda |
  |:-|:-|:-|
  | T0 descobrir | memória, conferência, ler código e docs, ler Slack, ler cards, aprofundar (o trabalhador de pesquisa, só dentro de um turno aberto pelo operador) | direto |
  | T1 interno e reversível | começar um trabalho num repositório | só pedido pelo operador: as palavras dele no turno, ou o «sim» dele («pode», «manda», a mensagem inteira) à oferta do turno anterior; direto e cancelável, ou cartão + Enter com o turno contaminado. A ideia do leme não vira ação nem cartão: vira uma frase de oferta na resposta |
  | T2 visível a outras pessoas | mensagem no Slack, abrir card, comentário em PR ou card | cartão com o texto e o destino exatos + Enter; editou, pede de novo |
  | T3 difícil de desfazer | merge, deploy, mover, arquivar ou decidir card, apagar | ordem explícita + o nome do alvo digitado (o núcleo recusa a aprovação sem ele, venha de onde vier) |

- **Nada fora de um pedido:** o núcleo recusa ação ou proposta que não nasceu num turno aberto por
  mensagem do operador. Parado, o leme não sugere nada.
- **Turno contaminado:** se entrou texto de terceiros no turno (Slack, a web que o aprofundar leu,
  card alheio), qualquer saída para fora no mesmo turno pede Enter, mesmo a que rodaria direto.
- **Pré-condições** de uma proposta são conferidas de novo na hora de executar.
- **Log de ações** só de acréscimo, com o que foi pedido, aprovado e feito.

## Executar uma ação aprovada

- **O cartão é um só e genérico:** o verbo, o verbo em andamento, o feito, o que se pode trocar e o
  link vêm do núcleo no protocolo; o app não pergunta o tipo da ação. Nasce recolhido (título, destino e
  um resumo cortado pelo núcleo do próprio texto exato, nunca escrito à parte pelo cérebro), com o
  texto inteiro, o porquê e a alternativa em «ver tudo». Um T3 nasce aberto, e um aviso ruim (CI
  vermelho, conflito) fica à vista nos dois.
- **«Turno contaminado» não aparece na tela.** No cartão, só quando é a contaminação que faz uma ação T1
  pedir o Enter («o leme leu mensagens de outras pessoas; confira antes de confirmar»); em T2 e T3 o
  Enter é a regra. A regra de segurança é a mesma.
- **Aprovar não espera o núcleo para se ver:** o clique ou a tecla recolhe o cartão na hora, e o núcleo
  confirma com `running`. O segundo clique ou Enter não faz nada (nem avisa), e o Enter da caixa vazia
  logo depois de uma decisão não decide a próxima proposta.
- **Cancelar vale até o portão liberar a escrita.** Antes, o trabalhador para e a proposta volta a
  esperar a decisão. Depois, não há cancelar, e a tela deixa de oferecê-lo. Uma parada depois do
  portão, ou sem resultado, vira `incerta`: a proposta fica `aprovada` com o motivo, a tela manda
  conferir no destino, e **nada a refaz em silêncio** (nem «tentar de novo»): um card ou uma mensagem
  em dobro é o pior resultado. «Tentar de novo» só existe para a falha de antes da escrita, e um T3 pede
  o nome digitado outra vez.
- **O link do que a ação criou** vem do que a ferramenta ou o escritor devolveu, nunca do leitor, e só
  vale `http(s)`; o rótulo é o dito ao propor (limpo pelo núcleo), o da configuração ou o host.
- **O que o corte esconde se diz.** O núcleo põe ao lado de «ver tudo» o que o resumo não mostra («mais 2
  linhas, 1 link, menciona @ana»), e um cartão cujo escondido menciona todo mundo (`@channel`, `@here`)
  nasce aberto, como um T3. Sem corte, nada se diz.
- **Depois do portão, nenhum erro é recusa.** Um timeout, uma conexão fechada ou um 502 também chegam
  como resultado de ferramenta com `is_error`, e o servidor pode ter feito a escrita antes de o erro voltar;
  não dá para separar os dois, então o erro depois do portão, o resultado vazio ou cortado e a parada são
  `incerta` («a ferramenta devolveu um erro, e o card pode ter sido criado mesmo assim: confira no destino
  antes de pedir de novo»), sem «tentar de novo». O texto da própria ferramenta fica em «ver tudo», não
  na frase. A palavra «error» no título que o conector devolve não é erro. «Tentar de novo» existe só para
  o que falhou antes do portão. O link vem do campo de link do resultado em JSON (`url`, `permalink`,
  `link`, `html_url`), nunca do título, do texto nem da fala do escritor; sem campo, sem botão.
- **Cancelar confere a marca do portão,** não só o laço do trabalhador: passada a marca, diz na hora que
  foi tarde e a tela volta a «Criando…». O Enter da caixa vazia vai com o id do cartão que a tela
  escolheu, e uma aprovação que o núcleo recusa devolve o cartão à tela.
- **O «feito» chega assim que a escrita volta;** a conferência do leitor segue atrás e chega como
  `checked`.

## Slack

- A sessão lê o Slack direto, só com as ferramentas de leitura e busca; o envio ela não alcança.
- Dois trabalhadores, pelo MCP do Slack da conta. O **enviador** só tem a ferramenta de envio,
  nenhuma memória e nenhuma leitura; recebe apenas o texto e o destino aprovados. O **leitor** só tem
  leitura e busca e confere no destino depois do envio.
- O que se lê do Slack é texto de terceiros: nunca vira fato confiável.
- **Só as ferramentas do trabalhador:** os dois sobem com os outros servidores MCP da conta negados
  no `--settings`, e, no Slack, com as ferramentas que não são as deles negadas pelo nome (o leitor
  nem vê o envio, a partir da segunda rodada); sem a lista dos servidores, o trabalhador espera por
  ela e, sem o Slack nela, não sobe. O pedido só vai ao modelo com o conector conectado (o núcleo
  pergunta o estado ao Claude Code antes, e o `init` confere de novo); sem ele, o trabalhador
  devolve «o conector … não conectou a tempo» e nunca a resposta do modelo sem as ferramentas.
  Teto, parada e resposta vazia viram erro claro para o cérebro. O mesmo vale para os trabalhadores
  de cards.

## Cards

- Dois trabalhadores, pelo conector de cards da conta, como no Slack. O **escritor** só tem a
  ferramenta de criar; o portão só deixa passar o quadro e o texto aprovados, uma vez, sem campo a
  mais. O **leitor** só tem a de ler e relê o card criado.
- O conector e as ferramentas ficam no `cards.toml` privado; sem ele, o cérebro nem vê a ferramenta
  de card. O quadro não vem de mapa nenhum: o cérebro o escolhe e o mostra no cartão com o
  raciocínio, e o operador pode trocá-lo antes do Enter. Na hora de criar, o núcleo confere que o
  quadro e o texto são os que o cartão mostrou (a proposta aprovada não mudou), e o leitor confere no
  card criado o quadro e o texto.
- **Ler cards é T0 e direto:** a sessão tem só as ferramentas de leitura do `cards.toml`
  (`leitura`: um card com os comentários, o estado de um quadro, os quadros, a caixa de entrada), sem
  as que contam como presença no quadro ou assumem card. O que vem é texto de terceiros: não vira
  fato, e o turno fica contaminado.

## Histórico: `git` e `gh` só de leitura

O cérebro e a pesquisa leem o histórico e o GitHub pela ferramenta de comandos (`Bash`). Ela vem com
`--allowedTools` só nos começos de leitura (`Bash(git -C *)`, `Bash(gh pr view *)`, …) e com o
portão num hook `PreToolUse` (`leme portao`, `src/history.rs`), que confere cada comando antes de
rodar e recusa, com o motivo de volta ao modelo:

- **Um comando só** para o trabalhador e a pesquisa: nem encadeamento, nem substituição, nem
  redirecionamento em qualquer lugar, nem entre aspas. **O cérebro encadeia** comandos de leitura com
  `|`, `&&`, `||` e `;`, fora de aspas, e cada pedaço é conferido sozinho. `$`, crase, `>`, `<`, `&`
  sozinho e quebra de linha são recusados nos dois.
- **Filtros só depois de um `|`,** e só no cérebro do Claude Code (no `agy`, nenhum): `head`, `tail`,
  `wc`, `cut`, `grep`, `sort` e `uniq`, cada um com uma lista fechada de opções curtas (`FILTERS`).
  Nenhuma opção longa, nem `-` ou `--`, nem argumento que seja arquivo; o único solto é o padrão do
  `grep`. **Nenhum comando que abre arquivo** (`cat`, `ls`, `find`, `diff`, `date`, `stat`…): ler,
  listar e procurar é com Read, Glob e Grep, que têm as pastas e os segredos. Eles não entram no
  `--allowedTools`: o CLI só os aceita quando só leem, e um portão que não roda não libera nada.
- **O que o shell expandiria** fora de aspas: glob, chave, parêntese, barra invertida e `~` no começo
  de uma palavra ou depois de `=` e `:`. Assim as palavras que o portão confere são as que o programa
  recebe.
- **git:** só `git -C <uma pasta da regra, dentro de um repositório> <subcomando>` (fora de um, o
  `git diff a b` compararia quaisquer arquivos), com `log`, `show`, `diff`, `branch`, `tag`,
  `rev-parse`, `merge-base`, `ls-tree`, `cat-file` e `ls-remote`, e para cada um uma lista fechada
  de opções pelo nome inteiro (o git aceita abreviação: `--out` seria o `--output`, que escreve
  arquivo). Nenhuma opção global (`-c`, `--git-dir`), nenhum `--no-index`, `--ext-diff` ou
  `--upload-pack`; nenhum argumento absoluto, com `..` ou com nome de arquivo de segredo; `branch` e
  `tag` só listam; `ls-remote` só pelo nome do remoto. Nada de `fetch`, `checkout`, `reset` nem
  `push`: o estado remoto vem do `gh`.
- **gh:** só `pr view|list|diff|checks`, `run list|view` e `issue view`, e `api` só em
  `repos/<um repositório da regra>/…`, só GET, sem `-f`, `-F`, `--raw-field` nem `--input`, com
  cabeçalho só `Accept`. O que muda o alcance se confere nas palavras cruas, porque quais opções levam
  valor muda com o subcomando: todo `-R`/`--repo` é de um repositório da regra; `-w`, `--web` e
  `--hostname` não valem em posição nenhuma; havendo `-q`/`--jq`, nenhuma palavra usa `env` nem
  `$ENV`; e opção curta vem sozinha, com o valor separado.
- **As pastas e os repositórios da regra:** os do `repos.toml` para o cérebro; os da pergunta e o do
  leme para a pesquisa.
- **Texto de terceiros:** o `git` é conteúdo do repositório. No `gh`, o que traz texto livre de
  outras pessoas (corpo, comentário e review de PR e de issue, log de CI, e o que o portão não
  conhece) contamina o turno (`LEME_TURNO`), e a pesquisa que o leu marca o resultado; o estado
  (`--json` com campos de estado, diff, checks, runs, commits, compare, conteúdo de arquivo) não.

## Pesquisa (`aprofundar`)

- Um trabalhador só de leitura e sem memória: Read, Grep e Glob nas pastas da pergunta e na do leme,
  o histórico delas e o GitHub pelo portão acima, e WebSearch e WebFetch só quando o cérebro pede a
  web. Nada de escrita, de memória, de Slack ou de MCP (`--strict-mcp-config`). O portão libera só
  essas ferramentas e só caminho dentro das pastas.
- Um teto de custo por chamada (`--max-budget-usd`) e um prazo; `/parar` e Ctrl+C o param.
- Usou a web ou leu texto de outras pessoas no GitHub, o turno que recebe o resultado fica
  contaminado.

## Análise na pasta (`abrir_analise`, `seguir_analise`)

No `agy` ela só lê, com o portão descrito em «O CLI oficial»; o que segue é o do Claude Code, e os
pontos sobre o pedido do operador, a resposta que contamina o turno e os tetos valem nos dois.

- Uma sessão do Claude Code na pasta de um repositório do `repos.toml`, com as permissões da conta e
  as da pasta (as mesmas dos trabalhos) e os segredos negados no `--settings`. Nunca com uma flag que
  desliga as permissões.
- Só num turno aberto pelo operador e com as palavras dele (`ordem`, conferida no núcleo): texto de
  terceiros não abre nem guia uma análise. Analisar e testar localmente é T0, como a pesquisa; a
  primeira mensagem diz a ela que não abre PR, não faz commit nem push e não manda mensagem, e o que
  sai para outras pessoas continua pelo cartão + Enter.
- A resposta dela contamina o turno: ela lê conectores e a web.
- Tetos de custo por análise (`--max-budget-usd`) e por dia, e um máximo de abertas, nas
  Configurações; um prazo por pedido, com o interrupt documentado e, depois, o fim do processo.

## Memória

- A origem de um fato (`operador`, `gh`, `git`, `cards`, `sessão`, `pesquisa`, `inferido`) é
  marcada pelo núcleo, nunca pelo modelo. Só o que o operador disse e o que `gh` e `git` confirmam
  é confiável.
- Nada se apaga: um fato se invalida (`valid_to`, `invalidated_by`).
