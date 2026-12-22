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
- **No `agy`, quem segura não é o hook.** O `agy` 1.6.1 ignora um hook que sai com erro, demora mais
  de 30 s, responde o que não é JSON ou não existe (medido com um modelo de mentira). Então nada pode
  depender dele, e são três as travas, todas no núcleo, com o hook mudo ou ausente:
  - **Só ferramentas do leme.** Toda sessão sobe com um agente próprio (`--agent leme`) sem
    ferramenta nativa de terminal, de busca nem de escrita: para o `agy` elas não existem. O
    `permissions.allow` do `--settings` não tem nenhum `command(...)` nem `read_file(...)`: só
    `mcp(leme_leme/*)` e, num trabalhador de conector, `mcp(<servidor>/<ferramenta>)` da ação. O
    `--settings` substitui as permissões globais do operador, que não entram.
  - **A análise e a pesquisa não têm ferramenta nativa de leitura.** Só a conversa (e o trabalhador
    de um conector) tem o `read_file`, sem autorização nenhuma: assim o `agy` só o deixa ler o que ele
    mesmo guardou e a pasta de partida, que é do leme. É por ele que a conversa vê uma imagem de mais
    de 8 mil bytes, que o `agy` grava em arquivo. Mas o `agy` deixa ler também o que guardou de
    **outras** conversas (medido); quem prende à própria é o hook.
  - **O `leme mcp --regra` confere cada chamada** (`src/agy_read.rs`): `ler_arquivo`, `listar_pasta`,
    `procurar_texto` (`git grep`) e `historico`. Arquivo só dentro das pastas da regra, também depois
    de seguir as ligações, sem segredo, sem `.git`, `.netrc`, `.npmrc` nem `.pypirc`, e a busca pula
    cada um deles. O segredo versionado também não sai do histórico: o trecho dele some do diff
    (`log -p`, `show`, `diff`, `gh pr diff`), `revisão:caminho` de um segredo é recusado, e um
    conteúdo pedido pelo id também, porque o id não diz o arquivo. O config do repositório não muda
    a saída (cor e colunas desligadas) nem faz o `git` rodar `diff.external`, driver de diff,
    `textconv`, hook, `ext::` ou o `uploadpack` do remoto. O `continuar` leva a marca de texto de
    terceiros do resultado cortado. O `historico` passa pela mesma conferência da conversa no Claude Code
    (`history::check_read`), um comando por chamada, e quem executa é o leme, sem shell. A análise e
    os trabalhadores têm só essas; a conversa, também as ferramentas do leme (memória, propostas).
  - **A sessão sobe numa pasta do leme, sem `--add-dir`.** O `agy` executa os hooks e os servidores
    MCP de `.agents/` da pasta de partida e de toda pasta acrescentada, e lê o `AGENTS.md` delas como
    instrução. Nenhum repositório é uma das duas, então nada disso roda nem chega ao modelo. Em
    troca, as instruções do repositório não carregam sozinhas na análise.
  - **Só se retoma conversa desta versão.** A sessão que um leme anterior criou no `agy` nasceu na
    pasta do repositório, com o agente padrão, e o `--resume` traria os dois de volta. O id que o
    leme grava leva a marca `agy::MARK`; sem ela, a conversa segue numa sessão nova com as últimas
    trocas, e a análise, com o último resumo dela.
- **O hook é a segunda barreira:** `leme portao <regra>` em toda ferramenta (`matcher: "*"`), que
  recusa o que não é ferramenta do leme nem o que a regra daquela sessão pede (a web só na pesquisa
  com web; o conector aprovado, com os argumentos conferidos). Ele **sempre** sai com código `0` e
  imprime JSON válido (`{"decision":"allow"}` ou
  `{"decision":"deny","reason":"portão do leme: ..."}`), inclusive em erro de parsing. Com o
  executável do leme sumido (trocado com o processo vivo), o plugin não se grava, e o hook já gravado
  imprime a negação.
- **O que o hook mudo ainda deixa no `agy`:** a pesquisa com web busca o que quiser (ela já pode); e
  um trabalhador de leitura de um conector usa a própria ferramenta sem a conferência dos argumentos (a
  escrita tem a trava própria, em «Executar uma ação aprovada»); e o `read_file` da
  conversa e do conector alcança o registro de outra conversa do `agy`, para quem souber o
  identificador aleatório dela (o `agy` não lista a pasta nem deixa ler os índices).
- **Com o `agy`, o trabalho em segundo plano está desligado** (`agents::jobs_on`): começar, executar
  uma proposta, retomar e o `leme _trabalho` são recusados, e o cérebro nem vê a ferramenta. O chat
  e as análises seguem. Religar tem condições (`docs/plano.md`).
- **A análise na pasta no `agy` só lê.** Ela não grava, não roda código, não fala com outro MCP, não
  abre subagente e não tem web. O teto por análise vale sobre uma estimativa tirada dos tokens de
  cada passo (`agy::USD_PER_MTOKEN`); o `usage` do `result` é o acumulado da conversa e não se soma.

## O app fala com o núcleo só pelos tubos

- O app sobe o núcleo (`leme serve`) e conversa com ele pelo stdin e pelo stdout, uma mensagem JSON
  por linha. Não há porta nem token: só o processo que subiu o núcleo tem os tubos, então nenhum
  outro processo da máquina e nenhuma página do navegador manda mensagem ao núcleo ou aprova uma ação
  no lugar do operador.
- Segredo nunca vai na linha de comando de um processo: `/proc/<pid>/cmdline` é legível por qualquer
  usuário da máquina.
- Das permissões do Chromium, a janela só recebe o microfone, no pedido e na consulta: a câmera vem com o
  mesmo nome e é recusada.
- O app instalado ignora as variáveis de desenvolvimento (`VITE_DEV_URL`, `LEME_DEMO`): uma variável
  herdada do terminal não troca a página que fala com o núcleo, nem os dados. O demo do pacote só abre
  com `--leme-demo=<pasta>`. Teste: `app/e2e/app.spec.ts`.
- A interface não recebe nada que abra o núcleo por fora: o preload expõe só mandar e receber as
  mensagens, e o processo principal aceita mensagem só da janela do leme.
- **O texto do modelo nunca vira HTML ativo.** Ele repete texto de terceiros, e a janela fala com o
  núcleo. São três travas, e nenhuma depende da outra: `markdown.ts` escapa todo texto e só escreve as tags
  do markdown (todo `dangerouslySetInnerHTML` passa por ele); a janela só recarrega a própria página, e só o
  clique num link abre um endereço, no navegador; e a interface vem de `leme://app/`, que só serve `dist/`, então o
  `'self'` da CSP não alcança um arquivo do disco. Teste: `app/e2e/markdown.spec.ts`.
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
- No `agy`, a sessão tem só as ferramentas do leme (acima) e não lê conector: propõe pelo cartão.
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
  | T1 interno e reversível | começar um trabalho num repositório | só pedido pelo operador (abaixo, «Quando a palavra do operador basta»); direto e cancelável, ou cartão + Enter. A ideia do leme não vira ação nem cartão: vira uma frase de oferta na resposta |
  | T2 visível a outras pessoas | mensagem no Slack, abrir card, comentário em PR ou card | cartão com o texto e o destino exatos + Enter; editou, pede de novo |
  | T3 difícil de desfazer | merge, deploy, mover, arquivar ou decidir card, apagar | ordem explícita + o nome do alvo digitado (o núcleo recusa a aprovação sem ele, venha de onde vier) |

- **Nada fora de um pedido:** o núcleo recusa ação ou proposta que não nasceu num turno aberto por
  mensagem do operador. Parado, o leme não sugere nada.
- **Turno contaminado:** se entrou texto de terceiros no turno (Slack, a web que o aprofundar leu,
  card alheio), qualquer saída para fora no mesmo turno pede Enter, mesmo a que rodaria direto. O
  texto continua no contexto da sessão, então o turno **seguinte** da mesma frente herda a marca: um
  trabalho ou uma análise pedidos nele viram cartão. Um fato guardado num turno marcado não volta
  como conferido pelo operador.
- **Pré-condições** de uma proposta são conferidas de novo na hora de executar.
- **Log de ações** só de acréscimo, com o que foi pedido, aprovado e feito.

## Quando a palavra do operador basta (`src/order.rs`)

Vale para o que roda sem cartão: começar um trabalho e abrir ou seguir uma análise. Quem entende a
frase é o modelo; o núcleo confere só o que é dele conferir, sem lista de palavras:

- **A citação (`ordem`) é literal,** palavra inteira, e da mensagem deste turno.
- **Sem negação nem adiamento** («não», «espera», «depois»): na abertura da mensagem, numa mensagem
  curta, ou logo antes do que foi citado, na mesma oração.
- **Um «sim» curto** (menos de 8 caracteres citados) precisa de uma resposta anterior nesta frente, e
  num trabalho a oferta tem de nomear o repositório.
- **Sem texto de terceiros** neste turno nem no anterior. Se a sessão já leu algum antes, um juiz
  (modelo rápido, sem ferramenta, que vê só a mensagem e a resposta anterior) confirma que a mensagem
  pede aquilo. A análise não se marca pela própria resposta: segui-la não pede Enter.
- **Na dúvida, cartão com Enter.** O leme nunca pede uma palavra certa nem explica esta conferência.
- **O pedido que um impedimento de fora segurou** (a pasta fechada, uma falha do CLI) fica guardado
  por frente, por 2 horas, com os argumentos com que nasceu. Nascido limpo, começa sem novo «sim»
  quando o impedimento sai; nascido de texto de terceiros, só pelo cartão. Recusar o cartão, ou dizer
  «não», «espera» ou «depois», o descarta.

## Liberar uma pasta (`src/trust.rs`)

- O CLI não abre trabalho numa pasta sem a confiança respondida. O leme mostra um cartão que diz o
  que liberar significa, e **só o Enter daquele cartão** grava a marca. Só para uma pasta do
  `repos.toml` que é um repositório git e não é a pasta pessoal nem uma acima dela.
- A escrita muda só `projects[<pasta>].hasTrustDialogAccepted` no `.claude.json` da conta, com o
  mesmo diretório de trava do CLI (`<arquivo>.lock`), relendo sob a trava e trocando o arquivo por
  inteiro (temporário + rename). É um formato interno do CLI (o 2.1.355 não tem comando nem flag para
  isso): se ele mudar, o trabalho volta a ser recusado e a mensagem de sempre aparece.

## O que o projeto pede e ninguém aprovou

- Um servidor MCP do `.mcp.json` sem resposta faz o `claude --bg` parar num diálogo que ninguém vê. O
  leme **nunca aprova**: começa o trabalho sem o servidor (`disabledMcpjsonServers` no `--settings`,
  só daquela sessão) e diz isso na resposta.
- «Comecei» só se diz depois do primeiro passo da sessão. Parada antes dele, a linha diz o que falta
  e oferece tentar de novo ou cancelar.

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
- **No `agy`, a escrita só é autorizada com o hook respondendo.** A autorização de enviar ou criar
  vale mesmo com o hook mudo, e só ele confere o destino, o texto e a vez única. Então, antes de cada
  escrita, o leme abre o `agy` com o mesmo plugin e nenhuma autorização, e o modelo chama uma leitura
  que o portão tem de negar. Sem a recusa do hook vista no stream (ausente, mudo, lento, lixo, erro,
  modelo que não chamou, prazo), nada é autorizado, e o cartão diz que não enviou e por quê. A prova
  vale só para aquele envio.
- **«Feita» só com a marca do portão.** No `agy`, a marca conta só a chamada ao conector, e uma
  escrita vista no stream sem a marca (o hook falhou depois da prova) é `incerta`: a tela diz que
  pode ter saído e onde conferir, sem «tentar de novo». O merge quem faz é o leme, pelo `gh`, com o
  head conferido: não passa pelo `agy`.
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
- **Filtros só depois de um `|`,** e só no cérebro do Claude Code (no `agy`, nenhum:
  o `historico` recebe um comando por chamada): `head`, `tail`,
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
  `tag` só listam; `ls-remote` só com o nome de um remoto do repositório do operador. Nada de `fetch`, `checkout`, `reset` nem
  `push`: o estado remoto vem do `gh`.
- **O repositório que veio dentro de outro** (num PR, numa dependência) tem um config que manda no `git`:
  roda programa, fala com um servidor, grava arquivo. As duas camadas são uma função só para os dois backends (`src/git.rs`):
  - **`git::check`, no portão e na busca do `agy`:** o repositório de uma pasta da regra, com os worktrees
    e os submódulos dele, é do operador e passa. Outro só passa se fica dentro das pastas e se o
    config dele só tem **o que está na lista do que é permitido** (`git::KNOWN`: o que clone, worktree,
    submódulo e clone raso gravam). A lista nunca é do que é proibido: o `git` tem centenas de chaves, e
    um teste põe cada uma que o `git` instalado conhece num repositório de fora e exige a recusa. O
    repositório nu achado pelo caminho não passa. Na dúvida, recusa, e a recusa diz ao operador que ele
    pode acrescentar a pasta nas configurações **só se confia nela**, porque isso libera o config dela.
    Nenhuma exceção dispensa o resto da conferência:
    - o clone de um worktree pode ficar fora das pastas, se foi ele que registrou o worktree;
    - a raiz dos arquivos (`core.worktree`) tem de ser a do próprio repositório, como num submódulo;
    - a pasta do git não tem ligação (fora os hooks, que não rodam) nem objetos emprestados de outro
      clone (`alternates`);
    - o que o `git` responde sobre o repositório só vale inteiro: um nome de pasta com quebra de linha
      ou fora do UTF-8 é recusado;
    - nenhum nome do índice é absoluto nem tem `..` (o `git` não os confere ao ler);
    - `ls-remote` nele, nunca: o servidor quem escolhe é o repositório.
  - **O endereço de um remoto não chega ao modelo,** nem no clone do operador, porque pode levar a
    credencial: nada de `--get-url`, de `ls-remote` sem o nome, de `%(push:remotename)`,
    `%(upstream:remotename)` nem `@{push}`; e o `ls-remote` é recusado quando o endereço traz só um
    usuário, porque um erro do `git` o mostraria.
  - **O `git` não entra em submódulo,** que tem o config dele, nem no clone do operador: o `guard` força
    `diff.submodule=short`, e o `git diff` do modelo num repositório com submódulo só passa com
    `--ignore-submodules=dirty` (ou `all`), porque o `.gitmodules` vence o config e só a linha de comando
    vence os dois. O submódulo que mudou de commit continua aparecendo.
  - **`git::guard`, no ambiente** de todo `git` do leme e do `claude` do cérebro e dos trabalhadores:
    `safe.bareRepository=explicit`, `fsmonitor`, hooks e assinatura desligados, sem `ext::`. Vai pelo
    `GIT_CONFIG_PARAMETERS`: o `GIT_CONFIG_COUNT` de um `env` das configurações do Claude Code vence o do
    leme (medido numa sessão real). Um trabalho, uma análise e um comando do `[[verificar]]` rodam sem
    ele, com o `git` como o operador o configurou.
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

No `agy` ela só lê, como descrito em «O CLI oficial»; o que segue é o do Claude Code, e os
pontos sobre o pedido do operador, a resposta que contamina o turno e os tetos valem nos dois.

- Uma sessão do Claude Code na pasta de um repositório do `repos.toml`, com as permissões da conta e
  as da pasta (as mesmas dos trabalhos) e os segredos negados no `--settings`. Nunca com uma flag que
  desliga as permissões.
- Só num turno aberto pelo operador e com as palavras dele (`ordem`, conferida no núcleo, «Quando a
  palavra do operador basta»): com texto de terceiros ao alcance, a análise só abre ou segue pelo
  cartão com o texto exato que iria a ela. Analisar e testar localmente é T0, como a pesquisa; a
  primeira mensagem diz a ela que não abre PR, não faz commit nem push e não manda mensagem, e o que
  sai para outras pessoas continua pelo cartão + Enter.
- A resposta dela contamina o turno: ela lê conectores e a web.
- Tetos de custo por análise (`--max-budget-usd`) e por dia, e um máximo de abertas, nas
  Configurações; um prazo por pedido, com o interrupt documentado e, depois, o fim do processo.

## Memória

- Um fato guardado num turno com texto de terceiros ao alcance leva a fonte «a partir de …», e o
  `recall` o devolve à parte, para conferir, e não como fato conferido pelo operador.
- A origem de um fato (`operador`, `gh`, `git`, `cards`, `sessão`, `pesquisa`, `inferido`) é
  marcada pelo núcleo, nunca pelo modelo. Só o que o operador disse e o que `gh` e `git` confirmam
  é confiável.
- Nada se apaga: um fato se invalida (`valid_to`, `invalidated_by`).
