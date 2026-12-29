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
    cada um deles. O segredo versionado também não sai do histórico, pelo mesmo corte do Claude Code
    («Histórico», abaixo). O config do repositório não muda
    a saída (cor, colunas e nomes de arquivo relativos desligados) nem faz o `git` rodar `diff.external`, driver de diff,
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
- Das permissões do Chromium, a janela só recebe o microfone, no pedido e na consulta, e a tela cheia, no
  pedido (o F11): a câmera vem com o mesmo nome do microfone e é recusada.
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
  núcleo ao ver a chamada, porque o hook pode não rodar.
- **O portão não falha aberto.** No Claude Code, só o código 2 de um hook bloqueia. Com outro código, um
  pânico, a morte por sinal, o executável sumido, uma saída que não é JSON ou o prazo estourado, a
  ferramenta roda como se não houvesse portão (medido em sessões reais, 2.1.355). Então, em toda sessão
  com portão (`worker::hook`):
  - toda falha do hook recusa a ferramenta, também o prazo estourado (`"onFailure": "block"`); num Claude Code
    anterior ao 2.1.295, que não o conhece, toda saída que não é 0 vira 2 (`|| exit 2`);
  - o portão responde «não» sozinho em 10 s, contados do começo dele, e também quando entra em pânico; o
    prazo do hook na configuração é de 60 s. No `agy`, o mesmo «não», em JSON, antes dos 30 s dele;
  - a sessão só abre se o portão recusar uma pergunta de teste;
  - **o portão não é a única trava.** A ferramenta de comandos só tem permissão para o `leme _ler`, que
    confere sozinho. A escrita aprovada (mensagem, card) não está no `--allowedTools`: a permissão dela
    vem só da resposta do portão, e sem resposta o Claude Code a nega. O Read, o Grep e o Glob ficam nas
    pastas da sessão pelo `--restricted`, com os segredos negados no `--settings`. Sem o portão, sobra a
    leitura de um conector ou da web sem a conferência dos argumentos.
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
  - **Com texto de terceiros na conversa, pede o Enter** (T1): o cartão mostra o comando e o texto exato.
    A contaminação que só as próprias conferências trouxeram não conta, senão corrigir a consulta e
    conferir de novo pararia a cada vez; qualquer outra origem volta a pedir.
  - **O texto que o operador aprova é o que ele lê** (`actions::plain_text`): um caractere de controle,
    fora a quebra de linha e a tabulação, ou um invisível do Unicode é recusado, na conferência, na
    pergunta que vai à web, na mensagem do Slack, no card e no pedido de um trabalho. Vale ao propor, ao editar e de novo ao
    executar. O U+FE0F e o U+200D passam só onde desenham um emoji; a bandeira feita de caracteres
    invisíveis (Inglaterra, Escócia, Gales) é recusada.
  - **No `psql`, texto com `\` não roda:** ela abre os comandos do programa, e um deles roda o shell.
    Que a consulta só leia, quem garante é o usuário do banco (só `SELECT`, nunca superusuário), e não
    o `default_transaction_read_only`, que o próprio texto desliga.
- **Segredos:** uma regra de permissão do `--settings`, igual no cérebro e nos trabalhadores, nega o
  Read e o Grep em `.env*`, `*.env`, `*.env.*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`,
  `*credentials*`, `*secret*`, `.netrc`, `.npmrc`, `.pypirc`, `.aws/`, `*.tfvars*`, `*kubeconfig*`,
  `.kube/config`, `.git/config`, `.kamal/secrets*` e `tmp/local_secret.txt`, e nas
  cópias deles (`.bak`, `.old` e `~` no fim). É uma lista só (`brain::secrets`): vale também no nome citado num
  comando, no corte do diff, na busca de conteúdo e no `agy`. A busca numa pasta inteira também pula
  esses arquivos (testado com isca). O Glob ainda lista os nomes. O modelo do arquivo de ambiente (`.env.example`,
  `.sample`, `.template`) não é segredo: o histórico o mostra, se o nome acaba aí e não é o de uma pasta. O Read e o Grep ainda o negam, e a busca de conteúdo
  o pula, porque a regra de permissão e a exclusão do `git` não têm exceção.
- **Níveis, decididos no núcleo:**

  | Nível | Exemplos | Como roda |
  |:-|:-|:-|
  | T0 descobrir | memória, conferência, ler código e docs, ler Slack, ler cards, aprofundar (o trabalhador de pesquisa, só dentro de um turno aberto pelo operador; com a web, só com a conversa limpa ou com a pergunta ditada pelo operador) | direto |
  | T1 interno e reversível | começar um trabalho num repositório; mudar uma regra de trabalho (com as palavras dele, sem valer o «sim», e sempre cartão + Enter); uma conferência ou uma pesquisa na web numa conversa contaminada | só pedido pelo operador (abaixo, «Quando a palavra do operador basta»); direto e cancelável, ou cartão + Enter com a conversa contaminada (um trabalho ali começa direto com a ordem completa dele, abaixo). A ideia do leme não vira ação nem cartão: vira uma frase de oferta na resposta |
  | T2 visível a outras pessoas | mensagem no Slack, abrir card, comentário em PR ou card, publicar uma versão do leme; responder, mover e decidir um card que existe | cartão com o texto e o destino exatos + Enter; editou, pede de novo |
  | T3 difícil de desfazer | merge, deploy, arquivar card, apagar | ordem explícita + o nome do alvo digitado (o núcleo recusa a aprovação sem ele, venha de onde vier) |

  Mover e decidir um card pedem a ordem dele neste turno, o card lido e o Enter, sem o nome digitado: o
  operador trata o quadro como a conversa, e digitar o número a cada card fazia o leme mandá-lo resolver no
  quadro. O Enter fica porque aprovar pode disparar merge ou deploy lá.
- **Nada fora de um pedido:** o núcleo recusa ação ou proposta que não nasceu num turno aberto por
  mensagem do operador. Parado, o leme não sugere nada.
  - **O passo pedido para depois de um trabalho** (`Task::depois`) abre um turno quando o trabalho fica pronto, uma
    vez só (dos trabalhos da mesma mensagem, o de menor id leva). No arquivo do turno, a palavra dele é só o passo:
    a mensagem antiga, inteira, não vale de novo como ordem de parar, agendar nem guardar. As palavras são as dele, literais, da mensagem que o pediu, e não valem como ordem nova: o turno é uma
    volta, nasce contaminado (o resultado é texto não conferido), tudo o que sai é cartão com Enter, nenhum trabalho
    começa nem continua sem o Enter, e nada vai ao trabalho (`dizer_ao_trabalho` é recusado). O revisor do trabalho
    não cobra o passo, que é do leme (`Contract::do_leme`). O turno que parou no meio
    (o leme fechou ou caiu) é refeito com o aviso de conferir o que já foi feito.
  - **A etapa seguinte de um pedido** (`agents::next_stage`) abre um trabalho sem turno novo, com o que o
    operador já pediu: os itens dela foram gravados quando o primeiro trabalho começou, o briefing leva o
    pedido dele, a permissão é a que o pedido deu e ele não tirou depois (só o merge do PR que ele abrir:
    bypass e deploy não passam adiante), e a pasta se confere de novo. Parado o anterior, ou com uma fala dele
    ainda por ler, nada começa. Cada etapa, a que começou e a que não, vai ao log de ações.
  - **Sozinha, só a que o modelo escreveu numa conversa limpa** e sem pergunta, «não» ou «espera» dele na
    conversa do trabalho, fora de uma melhoria do leme. **Só com o clique** (`agents::start_stage`, `In::Next`),
    ou com a ordem dele na conversa (abaixo): a escrita numa conversa com texto de outras pessoas, a que o próprio trabalho
    declarou (`etapas` na entrega), a que já ficou esperando uma vez e todas as que vêm depois de um clique. O botão leva o texto inteiro da etapa, o
    núcleo só aceita o clique sobre o texto que está esperando, e a etapa é uma linha, sem caractere invisível.
    O clique começa só ela; a permissão não vem do texto, e o botão avisa quando ela leva o merge.
  - **Pedida na conversa, é a mesma etapa** (`order::asked_stage`): um trabalho que o modelo começaria no
    repositório de uma etapa que espera volta a ele uma vez, com o id dela (`etapa`, no `comecar_trabalho`); com
    duas esperando, a resposta manda perguntar de qual ele fala, e o núcleo só começa a que a mensagem nomeia
    (uma palavra do nome do trabalho, que os nomes dos outros não têm; «etapa» e «próxima» não contam). Ela começa só quando a leitura à parte
    diz que o trecho manda fazer essa etapa (`etapa`), também na conversa limpa, porque o texto não é do modelo
    e uma ordem sobre outro assunto não a começa; e só com o que começaria um trabalho sem Enter, fora de uma
    melhoria do leme. Começa pelo caminho do clique: o texto é o que o botão mostra, o nome, o briefing e os
    itens do modelo não contam, todas as mensagens do turno vão ao trabalho, o que ele tirou nelas não passa, o
    passo pedido para depois vai junto, o que o portão segurou no trabalho anterior continua no botão dele, e o
    botão da etapa some. No resto, a resposta manda ao botão. Fica aberto: um trabalho que o modelo abra em outro
    repositório sem dizer `etapa`, ou depois de dizer que é outro.
  - **O clique só vale para o que ele leu:** o «como se confere» de uma etapa que esperou o clique não vai ao
    trabalho novo, e a pergunta dela aparece junto do botão antes de ir ao briefing. A etapa e a pergunta que o
    modelo escreve têm até 300 letras; acima disso, o pedido volta a ele.
  - **A pasta fechada no clique** vira o cartão de liberar, do núcleo (`offer_release`), um por etapa: o Enter
    confere que a etapa ainda espera antes de abrir a pasta, e começa pelo mesmo caminho do clique. O modelo não o
    começa, e ele não se edita: o pedido é montado ao começar.
  - Numa melhoria do leme, o clique vale pelo cartão: a frase da trava é só a do cartão mais o texto da etapa,
    e o que ele disse na conversa do trabalho anterior conta como dito ao trabalho e não sai.
  - Fica aberto: um «não» dito na conversa principal, que o modelo não repassar ao trabalho com
    `dizer_ao_trabalho`, não segura a etapa que começa sozinha.
- **Turno contaminado:** se entrou texto de terceiros no turno (Slack, a web que o aprofundar leu,
  card alheio), qualquer saída para fora no mesmo turno pede Enter, mesmo a que rodaria direto. Quem
  muda o turno o trava antes (`actions::edit_turn`): o núcleo, o portão e o `leme mcp` o gravam ao mesmo
  tempo, e uma gravação apagaria a marca da outra.
- **A marca é da conversa, não só do turno** (`actions::Kept`, um arquivo por sessão em
  `run/conversas/`): o texto continua no contexto do cérebro nos turnos seguintes, então o trabalho, a
  conferência, a pesquisa na web e a ordem da agenda com a web continuam pedindo o Enter (`third_party`).
  - **Dura enquanto o texto pode estar lá:** ao retomar a sessão, ao reabrir o app e na sessão nova que
    leva as últimas trocas de uma marcada. A conversa resumida pelo Claude
    Code (a compactação) continua marcada, porque o resumo é o modelo que escreve, com o texto à vista. Acaba
    só numa conversa nova que não leva nada da marcada; o `/clear` só limpa a tela. **Na prática ela não
    acaba sozinha:** toda conversa nova leva as últimas trocas, e a marca vem com elas. Sai só se o operador
    marcar essas trocas como «não vale mais» e a conversa recomeçar sem troca nenhuma.
  - **Vem com a memória** (`memory::mark`): o que o `recall`, o `entity` e o `abrir_memoria` devolvem, e o texto do que o
    operador marcou «não vale mais», passam à conversa a marca de onde vieram. Não marcam a palavra do operador (os
    pedidos do histórico e o fato que ele mandou guardar), o que o `gh` e o `git` confirmam nem a troca de uma conversa
    limpa do leme. O trecho de uma sessão de trabalho marca sempre: quase toda sessão leu um PR, um conector ou a saída
    de um comando. No `ler_conversa`, vale a marca da conversa lida; a de um trabalho e a lista marcam.
  - **Vai com a tarefa** (`limpa`, em `tasks::Saved` e na ordem da agenda): o pedido de uma pesquisa quem
    escreve é o cérebro, então a conversa que abre a tarefa, a que recebe o resultado e o turno que a lê
    ficam com a marca da conversa que a pediu. A pergunta de um trabalho conta como o resultado dele.
  - **A resposta que corre ao lado parte da marca da conversa.** Ela é uma cópia da sessão principal, com o texto que
    a principal já leu: nasce com a marca dela, e a pega de novo quando o Claude Code confirma a mensagem, porque a
    principal pode ter lido algo entre uma coisa e outra (`actions::inherit_at`). O que a cópia leu marca a principal
    quando a troca dela chega lá. A cópia não vai ao disco (`--no-session-persistence`).
  - **Na dúvida, marcada:** a sessão sem arquivo (a de antes desta versão) ou com o arquivo ilegível.
  - **O que o operador ditou dispensa o Enter** na pesquisa e na ordem da agenda com a web
    (`actions::dictated`): numa mensagem de uma linha, o texto é tudo o que vem depois de «pesquisa» (ou
    «busca», «procura»), até o fim dela, e sai como ele o escreveu. A ordem é uma lista fechada, no começo da
    frase, sem negação, dois-pontos nem aspas antes dela. Um pedaço da mensagem não conta, porque quem escolhe o trecho é o cérebro. O núcleo não distingue o
    que ele digitou do que colou numa linha só. Não vale para o trabalho, a conferência nem
    a análise, porque ali o texto é do cérebro.
  - O aviso da tela continua olhando só o que o próprio turno leu.
- **Pré-condições** de uma proposta são conferidas de novo na hora de executar.
- **Log de ações** só de acréscimo, com o que foi pedido, aprovado e feito.

## Quando a palavra do operador basta (`src/order.rs`)

Vale para o que roda sem cartão: começar um trabalho e abrir ou seguir uma análise. Quem entende a
frase é o modelo; o núcleo confere só o que é dele conferir, sem lista de palavras:

- **A citação (`ordem`) é literal,** palavra inteira, e da mensagem deste turno.
- **Sem negação nem adiamento** («não», «espera», «depois»): na abertura da mensagem, numa mensagem
  curta, ou logo antes do que foi citado, na mesma oração.
- **Cada mensagem do turno se confere inteira,** também a que chega com ele rodando. Um «não» curto
  ou um «espera» que chega depois do pedido segura o trabalho num cartão, e a análise não abre.
- **Um «sim» curto** (menos de 8 caracteres citados), com qualquer palavra, precisa de uma resposta
  anterior nesta frente. Se ela ofereceu algo, quem lê é o modelo; o núcleo exige, num trabalho, que ela
  nomeie o repositório. O que já estava na fila quando ela saiu não a responde. Numa conversa marcada, o «sim» curto não abre nem segue uma análise.
- **Com duas respostas por responder, uma mensagem curta não diz a qual delas é o «sim».** O trabalho vira cartão com
  Enter, e a análise não segue; a mensagem que diz mais vale como sempre (`order::which`). São duas por responder as que
  correram ao mesmo tempo, mesmo com outra pergunta dele no meio. Cada resposta em andamento tem o seu turno, a sua trava
  e a sua oferta.
- **O «não» que ainda não chegou a quem responde já vale** (`order::hearing`): a mensagem da frente que espera na fila,
  ou que uma cópia ainda lê, segura o trabalho num cartão e não deixa a análise abrir nem um trabalho parado tentar de
  novo, se nega, adia ou começa mandando parar («cancela», «esquece»; lista curta, `order::drops`, só para a que ninguém
  leu ainda: na lida, quem entende é o modelo).
- **Duas respostas ao mesmo tempo não pedem a mesma coisa duas vezes** (`actions::record`). O que uma propõe com outra já
  tendo proposto algo da mesma espécie volta ao modelo uma vez, na mesma gravação do banco, para ele dizer se é o mesmo
  pedido. A mensagem que completa ou corrige um pedido em andamento vai a quem o atende: quem diz isso é o modelo, e na
  dúvida ela se junta, porque agir duas vezes é pior do que demorar.
- **Para investigar, sem o repositório dito ou em forma de pergunta** (`order::his`, `Contract::investiga`): na
  conversa marcada, o trabalho de tipo «entender» começa sem Enter, preso a investigar, em dois casos. Sem o
  repositório na mensagem, no que o modelo escolher entre os do `repos.toml`, com a pasta já liberada, e a resposta
  diz qual foi. Com o pedido em forma de pergunta («consegue olhar…?», «dá para medir…?»), com ou sem o
  repositório dito; «dá para saber se…?» e «vale a pena…?» continuam perguntas. O resto da conferência continua: as
  palavras são dele, mandam, e a leitura à parte confirma. Se a mensagem fala em navegador, tela ou web, é cartão, e
  com o Enter o trabalho tem os dois. Também é cartão a mensagem que libera merge, bypass ou deploy; e a mesma
  ordem, sem o repositório dito, não começa um trabalho em cada um. Ele nasce preso («As travas de um
  trabalho»). O tipo quem escolhe é o modelo: um pedido de mudar código
  marcado como «entender» começa, mas não publica nada.
- **Na conversa marcada** (`actions::third_party`), o texto que o modelo escreve pode ter saído do que outra
  pessoa escreveu. A análise não vira cartão: perde a web (abaixo, «Análise na pasta»). Um trabalho só começa
  sem Enter com a **ordem completa** dele (`order::his`); o resto vira cartão, e o operador lê o texto.
  - **Quem diz que é ordem só vê as palavras dele:** uma leitura à parte, sem ferramentas, sem conversa e sem
    memória, com a resposta num formato fechado (manda ou não, em qual repositório, quantos trabalhos). Falhou,
    estourou o prazo ou respondeu fora do formato: cartão.
  - **Antes dela, o núcleo recusa** o trecho curto, o negado, o citado (entre aspas, depois de «>», num bloco
    de código ou de «a Ana disse:»), o que vem depois de dois-pontos (menos «na loja: …», só o lugar), o que está numa pergunta, o desmentido por uma mensagem depois e a volta de
    uma análise, que reabre uma mensagem de antes. Depois dela, confere de novo se ele mandou parar enquanto
    ela lia.
  - **O repositório** é o que a mensagem diz; sem nenhum, só o dos trabalhos desta frente, e se é um só. O
    que o modelo escolheu não conta (`Contract::escolhido`), nem o das etapas que vêm dele, para um texto de outra
    pessoa não o escolher uma vez e valer nas seguintes.
  - **O pedido do trabalho são as palavras dele** (e os itens, o trecho). O que o modelo escreveu, o cartão e os
    fatos da frente vão citados, como contexto não conferido, e o nome não vai no título do briefing. O que o
    trabalho pode mandar para fora continua saindo só das palavras dele (`outward::granted`), e aqui só o
    que também está no trecho dele: o «faz o merge» de um pedido não vale para o outro.
  - **A mesma ordem não começa dois:** o trabalho guarda o trecho, e o mesmo, na mesma mensagem (ele repetiu, a
    rede caiu, o leme reabriu), não abre outro enquanto aquele não acaba.
  - **O que ela não vê:** o texto que ele colou sem aspas conta como dele. «Melhorar o leme» continua sempre
    cartão.
- **Na dúvida, cartão com Enter.** O leme nunca pede uma palavra certa nem explica esta conferência.
- **O pedido que não começou é o cartão que espera** (a pasta fechada, uma falha do CLI), sem prazo e
  com os argumentos com que nasceu. **O núcleo nunca o começa sozinho:** ele só lembra ao modelo, a cada
  mensagem da frente, que o pedido espera. Se a mensagem diz que o impedimento saiu, o modelo chama
  `comecar_trabalho`, e o pedido nascido limpo começa sem novo «sim», com as mesmas conferências acima; o
  nascido de texto de terceiros, ou numa conversa que o leu depois, só com o Enter. Se ele desistiu, o
  modelo tira o cartão (`retirar_cartao`), e com ele o pedido.
- **Um pedido, um trabalho:** quem começa pela mensagem tira o cartão antes, e só um dos dois vale. A
  mensagem que chega depois do Enter, com o trabalho começando ou no ar, não sobe o segundo. O mesmo pedido
  com outro nome volta ao modelo uma vez, para ele dizer se é o que espera, e um «sim» com outro nome nunca
  começa o que está no cartão. Depois que o CLI começou, nenhuma falha do leme vira erro: ele diz que
  começou e o que não conseguiu gravar.

## As travas de um trabalho (`src/outward.rs`)

O que elas cobrem, as medidas e o que fica de fora estão em `docs/desenho.md`, «As travas de um trabalho».

- **O trabalho que só investiga** (`Contract::investiga`, o que começou sem Enter por um dos dois casos de «Quando
  a palavra do operador basta») tem duas
  travas a mais, no portão:
  - **Sem rede pelo modelo,** enquanto viver e também ao acordar: WebSearch, WebFetch e os conectores de navegador,
    de busca na web e de página publicada (as opções da sessão também os negam). No terminal, só o `curl` para esta
    máquina, com opções que não mudam o destino nem leem endereços de um arquivo, e numa linha sem proxy; `wget`,
    `ssh`, `scp`, `rsync`, um navegador e afins, não. O `git` só fala com o remoto já configurado, pelo nome: nada de
    `clone`, de endereço escrito nem de trocar o de um remoto. O `gh` não vai a outro servidor, e o `gh api` não
    aceita endereço inteiro.
  - **Sem publicar até ele mandar:** commit, push, merge local (também o `pull` que não é só avanço), PR, comentário e
    qualquer escrita pelo `gh` vão para a lista do que o leme segurou. A frase do botão ou uma ordem dele («pode abrir
    o PR», «faz o commit») solta, e um merge liberado também; «abre o PR 212» é olhar, e não solta. A etapa seguinte,
    que começa pelo clique, não herda a trava.
  - O contrato que existe e não se lê conta como «só investiga».
  - O que ela não vê: um script que abre um socket. É o mesmo limite das outras travas.
- **O trabalho não faz sozinho** merge, escrita na branch principal, release, tag, deploy nem escrita por
  conector, e não lê segredo. Quem recusa é o portão, em toda chamada, também na dos subagentes e depois de acordar.
- **A permissão nasce só das palavras do operador,** com a ação e o alvo, e quem a grava é o núcleo. O texto do
  modelo (o briefing, os itens, a entrega), o que uma ferramenta devolve e o que o operador cita de outra pessoa não
  liberam nada. A frase que cita o merge ou o deploy e não está na lista («não faz o merge», «o merge eu
  faço») a tira.
- **Só uma lista curta de frases exatas libera** o merge («leva até o merge», «faz o merge do #12») e o deploy («sobe em
  homologação»). Não acrescente leitura de frase: o que não casa custa um clique. Mensagem, card, release, tag e
  escrita na branch principal só saem do clique.
- **O merge com bypass (`gh pr merge --admin`) é uma permissão, como o merge,** e não uma recusa: quem é
  administrador faz isso de propósito, e um trabalho parado só pela aprovação obrigatória não tinha saída. Vale por
  PR e por trabalho, sai da frase dele («com bypass», «pode dar bypass», «mergeia sem esperar aprovação») ou do
  botão «Fazer o merge com bypass de …», que diz o que se pula. Quem libera o bypass libera o merge; o contrário,
  não. Um «não faz bypass» em qualquer frase da mensagem vence, e o que outra pessoa disse não libera. O fim do
  trabalho diz o que o merge pulou. No cartão de merge da conversa, que continua pedindo o nome do PR digitado, o
  bypass vem das palavras dele no turno, ou o cartão volta oferecendo-o quando o GitHub recusa só pela regra do
  repositório.
- **«Até o merge» vale para o PR que o trabalho abriu:** criado depois do começo dele, de uma branch que ele
  subiu. Outro PR, só com o número dito.
- **O que o leme não sabe conferir vai a um clique, no comando exato.** Mudar a configuração, uma variável ou a
  existência de um repositório (`gh repo`, `gh variable`, `gh secret delete`), e uma escrita pela API que o leme
  não classifica eram recusas sem saída, mesmo sendo ações do operador. Agora o botão mostra o comando inteiro, e
  o clique libera aquele, escrito igual, naquele repositório, uma vez, até a próxima mensagem dele. Ele aprova o
  que lê, então só vai a botão **um `gh` só, numa linha, com o repositório escrito**: nada que o shell troque
  (variável, `$(…)`, glob, `~`, `\`), outro comando, redirecionamento, arquivo (`@`, `--input`, `-f` das
  variáveis, `--source`), segredo, caractere invisível ou mais de mil letras. Gravar o valor de um segredo
  (`gh secret set`) é do terminal dele, e a escrita no Slack é pelo conector, que tem o botão dele.
  Continuam sem clique ler segredo e escrever nos arquivos em que o leme guarda o que foi liberado.
- **A recusa não vira pergunta.** O trabalho segue e entrega; o leme mostra o que segurou, e um clique libera
  aquilo e nada mais.
- **O trabalho não escreve a própria permissão:** os arquivos da pasta `tarefas/` e o `travas.toml` são recusados,
  e outra sessão do Claude Code só sobe com as mesmas travas. **No Windows, pelo Bash, isso ainda não vale** para o
  caminho escrito com `/`: a trava compara o texto, com `\`.
- **Isto segura o caminho normal do modelo,** e não um script escrito para contornar.

## Melhorar o leme (`src/improve.rs`)

Todo trabalho no repositório do próprio leme (o do `repos.toml` cujo pacote se chama `leme`) é «Melhorar o
leme». O repositório é público, e a conversa que explica o pedido não é.

- **Sempre cartão com Enter,** também com a ordem clara e a conversa limpa (`order::improves`). O núcleo confere
  que as palavras são do operador, neste turno: as que só outra pessoa escreveu não viram cartão. Ele não sabe
  se elas reclamam do leme; quem lê é o modelo. Então, numa conversa marcada, o cartão avisa e mostra as
  palavras do operador ao lado da frase.
- **O modelo escreve só a frase do cartão.** A cena, a foto e o merge (`pode`) são do núcleo, e o que o modelo
  mandar no lugar deles não vale. A cena fica à vista em «ver tudo», e o trabalho a lê num arquivo 0600 ao lado
  do briefing. A memória da frente não vai.
- **A trava não é o briefing.** Quem diz que ela vale é a pasta, na hora de começar. São dois pontos, e nos dois
  ela vê o que sai de fato, venha de que comando ou programa vier:
  - **o `pre-push` do git** (`improve::push`), ligado por `core.hooksPath` no ambiente da sessão: lê cada commit,
    nome e arquivo que o remoto não tem, inteiros (também o que um commit seguinte apaga, o que o git acha
    binário e o nome de um arquivo só renomeado), e o nome da branch. Tag, arquivo que não é texto nem imagem e imagem nova fora de `docs/` não vão;
  - **um `gh` do leme na frente do verdadeiro** (`improve::gh`): recebe os argumentos depois do shell, com os
    arquivos que eles citam e a entrada. O que só lê passa. O que publica é só `pr`, `issue`, `run` e, na API, os
    PRs, as issues e as execuções: release, gist, workflow e conteúdo de arquivo são recusados. Quem o põe no PATH
    é um gancho `SessionStart`, pelo `CLAUDE_ENV_FILE`, e o próprio shell da sessão grava a prova de que ele
    está lá.
  - **O hook `PreToolUse`** (`improve::check`) recusa o que passaria por fora dos dois: pular o `pre-push`, outro
    `gh`, a API por `curl`, um conector do GitHub que escreve, e qualquer `gh` sem aquela prova.
- **O que não sai:** um termo do `proibidos.txt`; o que está na conversa, no que o operador disse ao trabalho, na
  janela que a foto pode mostrar (as últimas mensagens, os trabalhos, os PRs), no briefing ou no `repos.toml`, e
  que a principal do repositório nunca teve; e a foto do operador. A comparação ignora caixa e acento, abre
  o `\u00e3` de um JSON e acha o nome colado a outra palavra. O que tem cara de nome só é público se a principal
  o tem como palavra inteira («Sinatura» não é o «assinatura» de lá). A palavra da frase que ele aprovou no
  cartão pode sair, se não tem cara de nome; o rótulo de um botão, menu ou aba não tem. Na dúvida (um
  registro sumiu, o prazo estourou, o leme saiu do lugar), nada sai.
- **O que ela não vê:** o que está escrito dentro de uma imagem nova, e a foto do operador recortada ou salva de
  novo; a palavra comum que é nome de alguém e que a principal já tem («Ana», «Vale»); o nome em minúsculas que
  só a janela mostrava, fora da cena, ou que cabe numa palavra da principal («sinatura»); e quem quiser driblá-la
  de propósito. O `proibidos.txt` cobre os nomes. No Windows, o `gh` do leme na frente do verdadeiro ainda não
  foi provado: sem a prova da sessão, o `gh` é recusado.

## Publicar uma versão do leme (`src/release.rs`)

Só o repositório do próprio leme (`improve::repo`). Publicar é T2: cartão com o número e as notas exatas, e o
Enter.

- **Quando o cartão aparece:** quando o operador pede, com as palavras dele neste turno (`order::publishes`;
  com texto de terceiros na conversa, a citação precisa falar de publicar), ou quando um «Melhorar o leme» entra
  na principal. É um cartão só, que se atualiza; o que ele tirou não volta pelas mesmas mudanças. Um trabalho,
  um texto do Slack, um card ou uma página não o fazem aparecer.
- **As notas são públicas:** quem as escreve é um modelo sem ferramenta nenhuma, e a trava do «Melhorar o leme»
  (`improve::notes`: `proibidos.txt`, o que só está na conversa e no `repos.toml`) vale na proposta, na edição e
  de novo no Enter. Elas não levam número de PR, commit nem link.
- **O Enter confere de novo:** a principal é a do cartão, `lint`, `test` e `app` verdes nela e o número maior
  que o último. Só então o núcleo cria a tag anotada naquele commit, com as notas na mensagem, pela API do
  GitHub (`gh api`), sem mexer no clone. A escrita que falha sem dizer se a tag existe é conferida; sem
  resposta, é `incerta`.
- **Depois do Enter o núcleo acompanha** pela tarefa `versao`, gravada antes da tag: fechar o leme não perde
  nada. Um passo que falha roda de novo uma vez. O Windows não segura: com o Linux publicado, a versão está
  pronta, e o cartão seguinte não espera. A linha termina em «A versão X está pronta», dizendo se o pacote do
  Windows entrou, ou no motivo. Publicar nunca reinicia o app.

## Liberar uma pasta (`src/trust.rs`)

- O CLI não abre trabalho numa pasta sem a confiança respondida. O leme mostra um cartão que diz o
  que liberar significa, e **só o Enter daquele cartão** grava a marca. Só para uma pasta do
  `repos.toml` que é um repositório git e não é a pasta pessoal nem uma acima dela. A pasta cujo `.git` é
  uma ligação, ou usa o de outra pasta (`commondir`), também não: a liberação da outra valeria nela.
- A escrita muda só `projects[<pasta>].hasTrustDialogAccepted` no `.claude.json` da conta, com o
  mesmo diretório de trava do CLI (`<arquivo>.lock`), relendo sob a trava e trocando o arquivo por
  inteiro (temporário + rename). É um formato interno do CLI (o 2.1.355 não tem comando nem flag para
  isso): se ele mudar, o trabalho volta a ser recusado e a mensagem de sempre aparece.
- **«Só desta vez» vale para o trabalho daquele cartão.** O leme guarda que abriu a pasta antes de abri-la,
  e a fecha assim que o trabalho acaba (`trust::close_once`); se o leme estava fechado, quando ele voltar.
  - A permissão é do trabalho, e não da pasta: outro trabalho nela não começa nem continua (`trust::check`,
    em `agents::launch` e ao retomar), e o pedido dele vira o cartão dele. A pasta que ninguém liberou se
    recusa ali mesmo, sem esperar o CLI: até ele olhar, o cartão de outro trabalho poderia abri-la.
  - O CLI só aceita a marca da pasta até a raiz do repositório (medido no 2.1.356), e o leme confere igual: a da
    pasta que guarda os clones não libera nenhum deles.
  - O registro e a marca mudam e se leem com a mesma trava na mão. Ele guarda o arquivo da conta e o nome da
    pasta lá, e só sai depois de a marca sair: com o arquivo ilegível ou a conta trocada, a próxima passada
    tenta de novo.
  - Continuar aquele mesmo trabalho abre a pasta de novo, sem outro cartão, até ele acabar outra vez.
  - Enquanto ela está aberta, um `claude` aberto à mão na pasta não faz a pergunta de confiança.
  - A pasta que o operador liberou de vez, antes, durante ou depois, o leme nunca fecha.

## As pastas do primeiro uso (`src/first.rs`)

- Até a pessoa escolher, o leme só lista os lugares óbvios, um nível, e lê a data do `.git` de cada pasta. Não abre
  arquivo nenhum delas, não segue as ligações que acha ali, e a tela diz onde ele olhou. As conversas antigas
  do Claude Code também esperam a escolha, ou a primeira mensagem de quem segue sem escolher.
- Só o clique em «Começar» grava as pastas, só as da lista e só enquanto é o primeiro uso. O modelo não tem
  ferramenta para isso.
- A pasta pessoal, uma acima dela e uma escondida dentro dela (`~/.config`, `~/.ssh`, `AppData`) são recusadas, também quando
  escolhidas à mão. Do `.git/config` da pasta escolhida sai só o `dono/nome`, porque o endereço pode ter a
  credencial.

## O que o projeto pede e ninguém aprovou

- Um servidor MCP do `.mcp.json` sem resposta faz o `claude --bg` parar num diálogo que ninguém vê. O
  leme **nunca aprova**: começa o trabalho sem o servidor (`disabledMcpjsonServers` no `--settings`,
  só daquela sessão) e diz isso na resposta.
- «Comecei» só se diz depois do primeiro passo da sessão. Parada antes dele, a linha diz o que falta
  e oferece tentar de novo ou cancelar: nos botões, ou com quaisquer palavras do operador, e o modelo diz
  qual das duas elas pedem. Pela conversa, o núcleo confere como num começo (`order::way_out`): numa
  conversa marcada, tentar de novo é só no clique, e cancelar também, no turno que leu. Desistir daqui
  aceita uma palavra só («esquece»), se ela é a mensagem inteira: nada roda, e a tela diz quem tirou e por
  quais palavras. O cartão que espera sai com `retirar_cartao` (abaixo).

## Executar uma ação aprovada

- **O cartão é um só e genérico:** o verbo, o verbo em andamento, o feito, o que se pode trocar e o
  link vêm do núcleo no protocolo; o app não pergunta o tipo da ação. O texto exato está sempre à vista (nunca um
  resumo escrito à parte pelo cérebro): inteiro até 320 px, e acima disso rola dentro do cartão, com «ver tudo». O
  porquê, a alternativa e o nível («visível a outras pessoas») ficam em «ver tudo»; o porquê de um quadro que o leme escolheu, à vista. Um T3 nasce
  aberto, e «Difícil de desfazer» e um aviso ruim (CI vermelho, conflito) ficam à vista sempre.
- **«Turno contaminado» não aparece na tela com esse nome.** O cartão diz em palavras: numa ação T1, que é a
  contaminação que pede o Enter («o leme leu mensagens de outras pessoas; confira antes de confirmar»); em T2 e T3, em
  que o Enter é a regra, que o texto usa mensagens de outras pessoas. A regra de segurança é a mesma.
- **O cartão espera até o operador decidir.** Mensagem nova, outro cartão, `/clear` e fechar o leme não o
  expiram. Quem segura a aprovação é o núcleo: ela só vale para os argumentos que a tela mostrou (o
  `args_hash` vai no próprio `UPDATE`, e a aprovação guardada com o banco ocupado leva o dela), e as
  pré-condições se conferem na hora de executar (o merge também para se apareceu um aviso ruim que o
  cartão não mostrava).
- **O cérebro tira e troca cartão que espera** (`retirar_cartao`; `substitui` nas ferramentas que propõem), sem as
  palavras do operador e também num turno que leu texto de terceiros: nada é executado, a linha diz o motivo, e
  «trazer de volta» devolve o cartão como estava (`actions::restore`, só do operador e só para o que o leme tirou).
  O novo de uma troca nasce pendente, com o Enter e o aviso de sempre, e a tecla apertada na hora da troca, ou o
  nome de um T3 digitado ali, não vale para ele. Depois de um cartão sair (aprovado, rodando,
  feito ou `incerta`, ou o pedido que seguiu pela mensagem), nenhum outro da mesma cadeia de trocas volta, se
  confirma nem tenta de novo (`actions::sent_beside`): seriam duas mensagens ou dois cards iguais. O cartão de versão tirado não volta se já há outro esperando, nem o de um trabalho que já começou. Continuam fechados: aprovar, editar por ele e tirar o que já se decidiu ou está rodando. Um
  trabalho não tem turno, e não alcança nenhum dos dois.
- **Uma tecla nunca aprova o que não foi lido:**
  - As teclas são de um cartão só, o que as mostra. O que chega ou muda ao lado não as toma: ele fica com
    elas até se decidir.
  - O app manda sempre o id desse cartão, também no `x` e no merge, e só com ele à vista; senão a tecla
    só leva até ele. Coberto por um painel ou pela ficha, ele não está à vista. O núcleo não escolhe cartão pelo app: da caixa dele vêm só mensagens e comandos.
  - Um cartão que chega, muda, volta para perto ou ganha as teclas abre um intervalo (`ENTER_GUARD`) em
    que a tecla não vale, e a tela diz por quê. A tecla presa nunca passa: o app ignora a repetição, e na
    TUI, que não a distingue, cada tecla ignorada renova o intervalo.
  - Com o texto ou o quadro em edição no cartão, a tecla não decide: ela levaria o que está gravado, e não
    o que se escreve. O foco volta à edição, com «salve ou cancele a edição antes».
- **Aprovar não espera o núcleo para se ver:** o clique ou a tecla recolhe o cartão na hora, e o núcleo
  confirma com `running`. O segundo clique ou Enter não faz nada (nem avisa).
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
- **O que o corte esconde se diz.** O cartão cujo texto rola diz ao lado de «ver tudo» que ele continua, com os links e
  as menções que o núcleo achou no que não coube («o texto continua e tem: 1 link, menciona @ana»), e um cartão cujo escondido menciona todo mundo (`@channel`, `@here`)
  nasce aberto, como um T3. Sem corte, nada se diz.
- **Depois do portão, nenhum erro é recusa.** Um timeout, uma conexão fechada ou um 502 também chegam
  como resultado de ferramenta com `is_error`, e o servidor pode ter feito a escrita antes de o erro voltar;
  não dá para separar os dois, então o erro depois do portão, o resultado vazio ou cortado e a parada são
  `incerta` («a ferramenta devolveu um erro, e o card pode ter sido criado mesmo assim: confira no destino
  antes de pedir de novo»), sem «tentar de novo». O texto da própria ferramenta fica em «O que a ferramenta respondeu», não
  na frase. A palavra «error» no título que o conector devolve não é erro. «Tentar de novo» existe só para
  o que falhou antes do portão. O link vem do campo de link do resultado em JSON (`url`, `permalink`,
  `link`, `html_url`), nunca do título, do texto nem da fala do escritor; sem campo, sem botão.
- **Cancelar confere a marca do portão,** não só o laço do trabalhador: passada a marca, diz na hora que
  foi tarde e a tela volta a «Criando…». Uma aprovação que o núcleo recusa devolve o cartão à tela.
- **O «feito» chega assim que a escrita volta;** a conferência do leitor segue atrás e chega como
  `checked`.

## Slack

- A sessão lê o Slack direto, só com as ferramentas de leitura e busca; o envio ela não alcança.
- Dois trabalhadores, pelo MCP do Slack da conta. O **enviador** só tem a ferramenta de envio,
  nenhuma memória e nenhuma leitura; recebe apenas o texto e o destino aprovados. O **leitor** só tem
  leitura e busca e confere no destino depois do envio.
- **O destino do cartão é o do id, não o nome que o modelo deu** (`slack::checked`). Ao propor, o leme
  lê no Slack de quem é o id, com um leitor que só pode fazer aquela chamada (a entrada inteira
  conferida pelo portão), e o nome sai do resultado da ferramenta, nunca da resposta do leitor nem dos
  argumentos do cérebro. O cartão mostra esse nome, e avisa quando ele não é o que o modelo disse. Sem
  conseguir conferir (o Slack não respondeu em 20 s, o id não existe, uma conversa direta `D…`), o
  cartão põe o id ao lado do nome e diz que não conferiu.
- **O começo do fio também é o que o Slack mostrou:** numa resposta, a mesma chamada lê o fio, e o
  cartão mostra o começo da mensagem-mãe. Sem ler, o que o modelo disse vai com «não conferido» e o
  aviso.
- **A formatação:** o texto da proposta é o do Slack (`*negrito*`), e o conector lê Markdown comum, onde um
  asterisco é itálico. Só o negrito muda na hora de enviar (`slack::for_connector`): nenhuma palavra muda
  depois do Enter. O cartão mostra esse mesmo texto (`sent`), formatado só dentro de cada linha, com o
  endereço dos links à vista e nada que role para o lado (`message`, em `app/src/markdown.ts`). Se a
  formatação esconderia alguma palavra, ele mostra o texto cru.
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
- **Mexer num card que existe** (`mexer_no_card`): responder, mover de coluna e aprovar ou recusar, num
  cartão só. As ferramentas vêm do `cards.toml` (`mover`, `comentar`, `decidir`); sem nenhuma, o modelo não vê a
  ação, e um trabalho em segundo plano nunca a tem (sem turno, o `leme mcp` recusa).
  - **Só a palavra dele propõe:** `ordem` são as palavras dele neste turno. O que o card, o Slack ou uma página
    dizem não é ordem. Quem entende o pedido é o modelo; o que segura é o Enter no cartão, que mostra o card, de
    onde para onde e a resposta.
  - **Um card que espera uma pessoa só anda pela decisão** (`decidir`): ir para o destino do aprovar ou do
    recusar é aprovar ou recusar, e o cartão diz isso. Recusar leva o texto como nota.
  - **O card grande** não vem na resposta: o núcleo lê o arquivo que o aviso do Claude Code indica, e só um
    `tool-results` da própria conta.
  - **O título e a coluna do cartão são do conector,** e não do modelo: o leme lê o card ao propor, com um leitor
    de entrada fixa, e usa o resultado da ferramenta. No Enter lê de novo: se a coluna ou a decisão mudaram, nada
    se faz, e o cartão diz o que mudou.
  - **Um escritor por passo** (a resposta, a decisão, a coluna), cada um com a sua ferramenta e a entrada aprovada,
    uma vez. Depois que um passo saiu, a falha de outro é `incerta`, e nada se refaz.
- **Ler cards é T0 e direto:** a sessão tem só as ferramentas de leitura do `cards.toml`
  (`leitura`: um card com os comentários, o estado de um quadro, os quadros, a caixa de entrada), sem
  as que contam como presença no quadro ou assumem card. O que vem é texto de terceiros: não vira
  fato, e o turno fica contaminado.

## Histórico: `git` e `gh` só de leitura

O cérebro e a pesquisa leem o histórico e o GitHub pela ferramenta de comandos (`Bash`). Ela vem com
`--allowedTools` só para o `leme _ler` daquela regra e com o portão num hook `PreToolUse`
(`leme portao`, `src/history.rs`), que confere cada comando antes de rodar e recusa, com o motivo de
volta ao modelo:

- **Quem roda o `git` e o `gh` é o leme.** O portão troca cada um do comando liberado por
  `leme _ler <regra> …` (o `updatedInput` do hook, sem `permissionDecision`: o `--allowedTools`
  continua decidindo). O `_ler` confere tudo de novo sozinho, roda sem shell e tira o segredo
  versionado, como no `agy`, pelo mesmo código (`agy_read::reading`). Com o hook mudo, o
  comando cru do modelo não tem permissão.
- **O segredo versionado não sai do histórico.** O corte reconhece o arquivo pelo nome, então nada que
  esconda o nome passa:
  - **No diff** (`log -p`, `show`, `diff`, `gh pr diff`), o trecho do arquivo some, do cabeçalho até a
    última linha que o `@@` conta. Ficam recusados `--relative`, `--word-diff`, `--graph` junto com o
    diff e o `--color` do `gh`.
  - **Na busca de conteúdo** (`log -S`, `-G`), os arquivos de segredo ficam de fora, com um caminho no
    comando ou sem ele, e o resultado diz isso: saber que um texto existe neles já conta o que há lá. O
    `--full-diff` com ela é recusado, e no lugar do `--follow` vão os nomes que o arquivo já teve.
  - **O nome de um objeto tem de dizer o arquivo:** `revisão:caminho`, com um commit, uma branch ou uma
    tag antes do `:` e o caminho contado da raiz (`./x` conta da pasta do `-C`). O id de um conteúdo ou
    de uma pasta é recusado (a lista de uma pasta vem do `ls-tree`), e o `diff` não compara duas pastas.
  - **No `gh api`**, o diff e o conteúdo de um arquivo de segredo saem do JSON, e uma resposta que não
    coube inteira é um erro. O que vem de um `--jq` não traz diff nenhum. São recusados o conteúdo
    pelo id (`git/blobs`), o pacote do repositório (`tarball`, `zipball`), `-i` e `-t`; o caminho se
    confere como o servidor o lê (`%2E` é um ponto).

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
  arquivo). Nem o `--get-url` do `ls-remote`, que imprime a senha embutida no endereço. Nenhuma opção
  global (`-c`, `--git-dir`), nenhum `--no-index`, `--ext-diff` ou
  `--upload-pack`; nenhum argumento absoluto, com `..` ou com nome de arquivo de segredo; `branch` e
  `tag` só listam; `ls-remote` só com o nome de um remoto do repositório do operador. Nada de `fetch`, `checkout`, `reset` nem
  `push`: o estado remoto vem do `gh`.
  - **O portão lê as opções como o `git` as lê** (`history::takes_value`): o valor que começa por `-` só
    passa colado na opção (`--sort=-committerdate`), a opção que ficou sem valor é recusada, e o nome
    depois de um `--` conta como nome. Opção nova que toma a palavra seguinte entra também ali.
  - **O teste `what_the_gate_accepts_only_reads`** roda no `git` instalado as combinações que o portão
    aceita, num repositório cujo config chama programas, e confere que nenhuma muda um arquivo, roda um
    programa ou mostra a isca. O CI roda uma amostra; `LEME_TUDO=1` roda todas.
  - **O campo que confere a assinatura** (`%G?`, `%(signature)`) é recusado, porque quem confere é outro
    programa. Se um formato ou uma ordem do config o pede, o `git::guard` põe o `false` no lugar dele,
    e o que esse campo diz não vale.
- **O repositório que veio dentro de outro** (num PR, numa dependência) tem um config que manda no `git`:
  roda programa, fala com um servidor, grava arquivo. As duas camadas são uma função só para os dois backends (`src/git.rs`):
  - **`git::check`, no portão e na busca do `agy`:** o repositório de uma pasta da regra, com os worktrees
    e os submódulos dele, é do operador e passa. Outro só passa se fica dentro das pastas e se o
    config dele só tem **o que está na lista do que é permitido** (`git::KNOWN`: o que clone, worktree,
    submódulo e clone raso gravam, e o `core.hooksPath` do husky, que o `guard` anula). A lista nunca é do que é proibido: o `git` tem centenas de chaves, e
    um teste põe cada uma que o `git` instalado conhece num repositório de fora e exige a recusa. O
    repositório nu achado pelo caminho não passa. Na dúvida, recusa, e a recusa diz ao operador que ele
    pode acrescentar a pasta nas configurações **só se confia nela**, porque isso libera o config dela.
    Nenhuma exceção dispensa o resto da conferência:
    - o clone de um worktree pode ficar fora das pastas, se foi ele que registrou o worktree;
    - a raiz dos arquivos (`core.worktree`) tem de ser a do próprio repositório, como num submódulo;
    - a pasta do git não tem ligação (fora os hooks, que não rodam), arquivo especial (um FIFO faria a
      conferência esperar para sempre) nem objetos emprestados de outro clone (`alternates`);
    - o que o `git` responde sobre o repositório só vale inteiro: um nome de pasta com quebra de linha
      ou fora do UTF-8 é recusado;
    - nenhum nome do índice é absoluto nem tem `..` (o `git` não os confere ao ler);
    - `ls-remote` nele, nunca: o servidor quem escolhe é o repositório.
  - **O endereço de um remoto não chega ao modelo,** nem no clone do operador, porque pode levar a
    credencial: nada de `--get-url`, de `ls-remote` sem o nome, do campo `remotename` num
    formato de `branch` ou `tag` nem de `@{push}`; e o `ls-remote` é recusado quando o endereço traz só um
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
- **O conteúdo cru de um objeto num formato** (`raw`, no `branch` e no `tag`) é recusado: não diz de que
  arquivo veio, e um segredo sairia sem ser cortado.
- **O corte diz o que cortou:** no lugar do diff de um arquivo de segredo vai o aviso com o nome dele. O nome
  com acento, aspas ou caractere de controle, que o `git` e o GitHub escrevem entre aspas e em octal, é
  decodificado antes da conferência.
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
  o histórico delas e o GitHub pelo portão acima. Nada de escrita, de memória, de Slack ou de MCP
  (`--strict-mcp-config`). O portão libera só essas ferramentas e só caminho dentro das pastas.
- **Quem busca na web não lê o código.** Com a web, ele tem só WebSearch e WebFetch: nenhuma pasta,
  nenhum `git` nem `gh`. Um texto plantado num arquivo ou numa página faria a mesma sessão ler o
  código e mandá-lo para fora dentro de um endereço. O pedido (e a ordem da agenda) que junta a web
  com um repositório é recusado, e quem precisa dos dois lê o código na conversa e junta.
- **Com texto de outra fonte na conversa, a pesquisa na web pede o Enter** (T1): o cartão mostra a pergunta
  inteira, porque ela sai da máquina e o que entrou na conversa pode tê-la escrito. Aqui a saída de uma
  conferência também conta. Sem a web, ou com a pergunta que o operador ditou, segue direta. A ordem da
  agenda com a web, nessa conversa, só com o texto ditado: ela vai à web a cada vez sem ninguém para ler.
- Um teto de custo por chamada (`--max-budget-usd`) e um prazo; `/parar` e Ctrl+C o param.
- Usou a web ou leu texto de outras pessoas no GitHub, o turno que recebe o resultado fica
  contaminado.

## A espera (`src/espera.rs`, o `agendar` de tipo `espera`)

- Um trabalhador sem arquivo, sem web, sem memória e sem conversa guardada, só com as ferramentas de
  leitura que a conta declarou (`leitura` do `cards.toml` e do `esperas.toml`), negadas as demais. Só
  entra nome inteiro (`mcp__<conector>__<ferramenta>`), nunca o conector, um `*` nem as de escrever do
  `cards.toml`. Que as declaradas só leiam, quem garante é o operador.
- O «sim» e o «ainda não» só valem depois de uma leitura de conector que voltou sem erro (a resposta em
  formato fechado não conta). No `agy` a espera não é oferecida.
- O que ele lê é texto de outras pessoas, e **ela só avisa**: do que o modelo responde saem o sim ou não
  e um link que veio num campo de link do resultado de uma ferramenta. O endereço do `alvo` só vira link
  quando o operador o escreveu na mensagem que pediu a espera (`espera::own_link`, conferido no `agendar`):
  quem preenche o campo é o modelo. A linha
  da conversa leva o nome da ordem e nada do que foi lido, então não marca a conversa.
- Vale em qualquer conversa, sem cartão: ela não manda nada para fora. A ordem nasce das palavras do
  operador, como as outras.
- O `--restricted` só carrega os conectores do claude.ai. Para um servidor da própria conta, a espera
  passa ao CLI o `.claude.json` dela em `--mcp-config` (só confere que ele tem `mcpServers`; nada dele vai
  na linha de comando), e os servidores que a regra não
  usa seguem em `deniedMcpServers` e não sobem (medido por `mcp_status`). Só a espera faz isso. Um
  servidor local recém-criado, ainda fora da lista de conectores do leme, sobe na primeira olhada, sem
  ferramenta liberada: aceito, porque o operador o instalou e ele já sobe em toda sessão dele.

## Análise na pasta (`abrir_analise`, `seguir_analise`)

**Hoje ela é só do `agy`,** onde só lê, como descrito em «O CLI oficial». No Claude Code o cérebro não vê
as duas ferramentas: o que ia para uma análise é um trabalho, com as conferências e as travas de um
trabalho, e a análise que já estava aberta termina. O que segue descreve a sessão dela, e os pontos sobre
o pedido do operador, a resposta que contamina o turno e os tetos valem nos dois.

- Uma sessão do Claude Code na pasta de um repositório do `repos.toml`, com as permissões da conta e
  as da pasta (as mesmas dos trabalhos) e os segredos negados no `--settings`. Nunca com uma flag que
  desliga as permissões.
- Só num turno aberto pelo operador e com as palavras dele (`ordem`, conferida no núcleo, «Quando a
  palavra do operador basta»): texto de terceiros não abre nem guia uma análise. Analisar e testar localmente é T0, como a pesquisa; a
  primeira mensagem diz a ela que não abre PR, não faz commit nem push e não manda mensagem, e o que
  sai para outras pessoas continua pelo cartão + Enter.
- A resposta dela contamina o turno: ela lê conectores e a web. Ela não segura a conversa: chega num
  turno do mesmo pedido, aberto pelo núcleo quando ela acaba, com as palavras do operador que a pediram, e
  por isso toda saída dele pede o Enter. Outra análise ele ainda abre, sem a web e nos tetos de sempre.
- **Aberta ou guiada de uma conversa contaminada, ela roda sem a web** (`--disallowedTools
  WebSearch,WebFetch`, o arquivo `sem-web` na pasta de troca): o que vai a ela quem escreve é o cérebro, e
  uma página ou uma busca levaria o código embora. Vale dali em diante, porque o texto fica na conversa
  dela; a que já rodava com a web sobe de novo sem ela, na mesma conversa. No meio de um pedido vão a ela só
  as palavras do operador, e a marca vale do pedido seguinte em diante. Não há cartão. Os comandos e os
  conectores dela seguem as permissões da conta e da pasta: um comando que fala com a rede não é fechado
  por aqui.
- Tetos de custo por análise (`--max-budget-usd`) e por dia, e um máximo de abertas, nas
  Configurações; um prazo por pedido, com o interrupt documentado e, depois, o fim do processo.

## Regras de trabalho

- As regras que o operador muda (`src/rules.rs`, `regras.toml`) dizem como o trabalho é feito e não
  afrouxam nada: os níveis de ação, o Enter e os portões estão no código e não leem o texto delas.
- **Só o operador muda uma regra:** na tela, direto. Pela conversa, `mudar_regra` exige as palavras dele
  no turno (o «sim» solto não basta) e vira sempre cartão com Enter, também num turno limpo: a regra
  fica valendo e vai em todo briefing, e um texto de terceiros lido num turno anterior não a muda por
  ele. O texto não pode ter caractere que não aparece, e o nome do modelo e o esforço são conferidos
  antes de ir para a linha de comando.
- **A pesquisa na web não recebe as regras:** elas são texto do operador e podem ter nome interno.
- **A limpeza só tira o que o leme abriu** (`agents::sweep`), depois do PR fechado ou de um dia, e nunca
  uma cópia com arquivo sem commit ou com commit que o remoto não tem, nem a sessão que voltou a rodar ou
  com PR aberto. Sem saber o que roda, ela não tira nada. Nada de `--discard-unpushed` nem
  de `--force`.

## Memória

- A origem de um fato (`operador`, `gh`, `git`, `cards`, `sessão`, `pesquisa`, `inferido`) é
  marcada pelo núcleo, nunca pelo modelo. Só o que o operador disse e o que `gh` e `git` confirmam
  é confiável.
- O fato que o operador mandou guardar numa conversa com texto de terceiros diz «a partir de <fonte>, não
  conferido», a não ser que o texto guardado seja o que ele ditou, tudo o que vem depois de
  «guarda» ou «anota». O briefing de um trabalho e a ficha de uma entidade também dizem.
- Nada se apaga: um fato se invalida (`valid_to`, `invalidated_by`).
