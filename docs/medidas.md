# Medidas

As medidas da fase 0 (seções 1 a 5), a de modelo e esforço por tarefa da fase 4 (seção 6), a dos
trabalhadores com conector (seção 7) e a do formato das respostas do cérebro (seção 8).

## Medidas da fase 0

O que o desenho supunha sobre os cérebros, medido antes de construir o pool. A medição foi feita em
14/12/2026, no Claude Code 2.1.346, com a conta única (a padrão) na máquina do operador.

## Decisão

- **O modelo padrão continua Sonnet com esforço baixo.** Nas 20 perguntas reais, o Sonnet acertou 16 e o
  Opus 12, e o Opus custou o dobro. O critério do desenho era trocar só se o Opus ganhasse com folga. O
  Opus continua escolhível por frente.
- **O L0 vem do cache, mas cada cérebro novo escreve ~1,6 mil tokens.** O segundo processo na mesma
  pasta lê as ferramentas e o prompt de sistema (~4,3–4,8 mil tokens). Tudo o que fica depois da
  primeira mensagem é escrito de novo, incluindo um hook de plugin gerenciado pela organização que
  nenhuma flag documentada desliga.
- **A partida a frio custa ~6 mil tokens,** não ~19 mil: 5,9 mil sem MCP e 6,5 mil com o MCP do leme,
  iguais no Sonnet e no Opus. `--restricted` com três ferramentas encolhe a base do Claude Code.
- **O processo aguenta 70 min parado; quem expira é o cache, que vale 1 hora.** Aos 55 min, o turno
  seguinte leu a conversa inteira do cache (6.330 tokens) e escreveu 19; aos 70 min, escreveu tudo de
  novo (6.349) e leu 0. Aposentar o cérebro aos 55 min não economiza cache: só libera a vaga.

## Método

Um script descartável, que não está no repositório porque embute as perguntas, sobe `claude -p` com
exatamente as flags de `docs/desenho.md`:

```sh
claude -p --input-format stream-json --output-format stream-json --verbose \
  --restricted --tools Read,Grep,Glob --strict-mcp-config --mcp-config <cfg> \
  --allowedTools mcp__leme --permission-prompts none --model <sonnet|opus> --effort low \
  --session-id <uuid>
# env: CLAUDE_CONFIG_DIR sem valor (a conta padrão), ENABLE_CLAUDEAI_MCP_SERVERS=false,
#      CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS=1, DISABLE_AUTOUPDATER=1
```

- Todas as flags estão no `claude --help`. A única que o desenho não cita é `--verbose`; entrou para o
  stream trazer o `usage` de cada pedido à API.
- O uso de cada pedido vem do `message.usage` das mensagens `assistant` do stream. O custo vem do
  `total_cost_usd` do `result`: é o equivalente de API, e na assinatura vira consumo do limite.
- Nos itens 1 a 3, o `<cfg>` era um MCP vazio (`{"mcpServers":{}}`), porque o `leme mcp` ainda não
  existia; a rodada corrigida do item 3 usou um servidor de nome único por processo. No item 4 ele já era o `leme mcp` da fase 1, sobre a memória real (12,8 mil rodadas).
- As pastas eram separadas: `run/` para os itens 1, 2 e 4, e `run-55/`, `run-70/` (e `run-55b/`,
  `run-70b/` na rodada corrigida) para o item 3, para nenhum outro processo reaquecer o prefixo do
  teste de espera.
- No máximo 3 processos ao mesmo tempo. Foram 57 chamadas: 4 nos itens 1 e 2, 13 no item 3 (dois
  processos com dois turnos, o controle com três e a rodada corrigida, dois com três) e 40 no item 4.
  O orçamento estimado antes era de até 60 chamadas, ~1,5 M tokens, quase tudo leitura de cache.

## 1. O segundo processo lê o L0 do cache?

Dois processos na mesma pasta, um depois do outro, cada um com uma mensagem curta e diferente:

| processo | modelo | 1º pedido: escrita no cache | leitura do cache | total | custo |
|:-|:-|-:|-:|-:|-:|
| A (primeiro) | Sonnet | 1.303 | 4.561 | 5.866 | US$ 0,0057 |
| B (depois, mesma pasta) | Sonnet | 1.569 | 4.298 | 5.869 | US$ 0,0068 |
| A (primeiro) | Opus | 2.624 | 3.312 | 5.938 | US$ 0,0217 |
| B (depois, mesma pasta) | Opus | 1.565 | 4.374 | 5.941 | US$ 0,0135 |

**Sim, para o L0.** As ferramentas e o prompt de sistema vêm do cache. Uma parte do prompt de sistema
(~3,3 mil tokens) tem cache de escopo global, compartilhado entre pastas e processos. Por isso até o
«primeiro» lê do cache, e uma pasta que nunca rodou nada (`run-55/`, `run-70/`) leu 3.312 e escreveu
2.554.

**O que não vem do cache** é tudo o que fica depois da primeira mensagem do usuário, e essa mensagem
muda a cada processo (no leme, é o L1 da frente). O Claude Code põe ali dois textos:

- um lembrete de sistema com o e-mail da conta;
- o contexto de um hook `SessionStart` de um **plugin gerenciado pela organização** (~1,3 mil tokens).
  Ele roda mesmo com `--restricted` e `--strict-mcp-config`, e pelo `--help` nem `--bare` nem
  `--safe-mode` desligam hooks de plugin gerenciado.

Cada cérebro novo paga, então, ~1,6 mil tokens de escrita no cache. No item 4, o primeiro pedido de cada
pergunta (todas com o L0 quente) escreveu em mediana 1.711 tokens e leu 4.742 no Sonnet; no Opus, 1.707
e 4.818. Para a fase 2, isso também quer dizer que um texto da organização entra no contexto do cérebro
sem o leme pedir.

## 2. Quanto custa a partida a frio

| | Sonnet | Opus |
|:-|-:|-:|
| 1º pedido, MCP vazio | 5.866 tokens | 5.938 tokens |
| 1º pedido, com o `leme mcp` (2 ferramentas) | 6.455 tokens | 6.527 tokens |
| custo do 1º turno frio, MCP vazio | US$ 0,0057 | US$ 0,0217 |

- O L0 tem o mesmo tamanho nos dois modelos e ficou bem abaixo dos ~19 mil do desenho: `--restricted`
  com `Read,Grep,Glob` tira quase toda a base do Claude Code. A persona (≤ 1,5 mil) ainda não entrou.
- Trocar a lista de ferramentas (pôr ou tirar um servidor MCP) invalida o prefixo inteiro, inclusive a
  parte global: com o `leme mcp`, a primeira pergunta escreveu tudo (6.453 tokens, nenhuma leitura).
  É o «cache quebrou» que o medidor da fase 2 deve acusar.

## 3. Um stream-json aberto aguenta 70 min parado?

**O processo aguenta.** Um `claude -p` com o stdin aberto e parado respondeu ao turno seguinte depois de
55 e de 70 min, em 1,3 s e 1,5 s, sem reconectar.

**O cache: a primeira rodada não media isso.** Com dois turnos (o 1º, a espera, o 2º), o 2º turno leu
4.561 tokens e escreveu 1.322 depois de 55 min, e exatamente o mesmo depois de 70 min. O controle,
três turnos com 10 s de intervalo, explicou por quê:

| turno (10 s de intervalo) | escrita no cache | leitura do cache |
|:-|-:|-:|
| 1º | 1.307 | 4.561 |
| 2º | 1.324 | 4.561 |
| 3º | 19 | 5.885 |

- **O 2º turno de todo processo reescreve a primeira troca** (~1,3 mil tokens), espere 10 s ou 70 min.
  Do 3º turno em diante, o cache é incremental: só se escreve o que é novo. Para a fase 2, isso quer
  dizer que um cérebro novo paga duas vezes a escrita da primeira troca (o L1) antes de o cache
  engrenar.
- O L0 que o 2º turno leu depois de 70 min não prova nada sobre a validade do cache. O prefixo sem MCP
  é o mesmo em todas as pastas, e o turno de 55 min o tinha reaquecido 15 min antes.

**A rodada corrigida:** três turnos (0 s, 10 s e, depois da espera, o 3º, que é o primeiro a ler a
conversa inteira do cache), com um servidor MCP de nome único em cada processo, para o prefixo ser
exclusivo do teste e nenhum outro processo o reaquecer.

| processo | 1º turno: escrita · leitura | 2º turno (10 s depois) | espera | 3º turno: escrita · leitura |
|:-|-:|-:|-:|-:|
| 55 min | 6.313 · 0 | 1.323 · 5.007 | 55 min | **19 · 6.330** |
| 70 min | 6.313 · 0 | 1.323 · 5.007 | 70 min | **6.349 · 0** |

- **O cache vale 1 hora.** As escritas vêm marcadas `ephemeral_1h`. Aos 55 min, o 3º turno leu o
  prefixo inteiro e escreveu só a mensagem nova; aos 70 min, o prefixo tinha expirado e foi escrito de
  novo: o 3º turno custou US$ 0,0255, contra US$ 0,0008 aos 55 min (a conversa curta do teste;
  numa frente de verdade, a diferença cresce com o tamanho da conversa).
- **Os dois processos ficaram vivos** e responderam sem reconectar.
- **Para o pool:** passada a hora, o próximo turno reescreve a conversa inteira, com o processo vivo ou
  retomado por `--resume`. Aposentar aos 55 min não economiza cache: libera a vaga e a memória. Que o
  `--resume` dentro da hora lê o mesmo cache não foi medido; é a hipótese que o pool da fase 2 usa.

## 4. Sonnet contra Opus

**As perguntas:** 20 perguntas reais tiradas do histórico do operador, com a resposta conhecida. São
5 de PR («qual PR corrigiu…»), 5 de decisão («o que decidimos sobre…»), 2 de tabela, 2 de conversa
de chat, 1 de branch, 1 de card, 1 de arquivo e 3 de causa ou de onde algo foi parar. Elas vão de
junho a dezembro, e 8 só existem nos prompts antigos, cujas sessões já foram apagadas. Ficam em
`~/.local/share/leme/eval/`, fora do repositório.

**Como rodou:** cada pergunta num processo próprio, na mesma pasta e com as flags acima. A memória era o
`leme mcp`. O prompt, igual para os dois, foi:

> Pergunta do operador: «…». Responda em português, em até 3 frases, com o identificador exato (PR,
> tabela, branch, caminho, card ou comando) quando houver, e diga de onde tirou. Procure na memória do
> leme antes de responder.

**Como corrigi:** primeiro de forma automática, contando acerto quando a resposta traz o texto esperado
(`pull/720`, um nome de tabela). Depois revisei à mão as que falharam: conta como acerto a resposta que
traz o fato conhecido com outra grafia (`#720` em vez de `pull/720`, a regra descrita em vez do nome
da constante). Resposta parcial conta como erro.

| | Sonnet | Opus |
|:-|-:|-:|
| acertos, automático | 9/20 | 8/20 |
| **acertos, revisados** | **16/20** | **12/20** |
| custo por pergunta (média) | US$ 0,029 | US$ 0,057 |
| custo das 20 | US$ 0,58 | US$ 1,14 |
| turnos (mediana) | 3 | 3 |
| chamadas à memória (média) | 2,05 | 2,35 |
| tempo até a resposta (mediana · p90) | 9,5 s · 15,2 s | 11,5 s · 14,9 s |
| primeiro token (mediana) | 1,9 s | 2,0 s |
| tokens: leitura de cache · escrita · saída | 388 mil · 108 mil · 11 mil | 463 mil · 101 mil · 12 mil |

- **Cruzado:** 12 os dois acertaram, 4 só o Sonnet, nenhuma só o Opus, e 4 nenhum dos dois.
- **Onde o Opus perdeu:** em duas, respondeu a partir de um trecho vizinho e errou a decisão; em duas, achou metade da resposta (a PR certa, mas não os nomes antigos; o bot, mas não o
  «em nome de quem»).
- **Onde os dois erraram:** em três, a memória não trouxe o trecho com a resposta, e os dois disseram
  que não acharam ou levantaram uma hipótese marcada como tal. Na outra, os dois deram a correção que
  a sessão escolheu depois, e não a que a pergunta tinha como conhecida.
- **Achado para a memória:** os dois modelos reclamaram várias vezes de trecho cortado. O `recall`
  devolve uma janela de ~200 caracteres, e a resposta às vezes estava logo depois. Uma ferramenta que
  lê a rodada inteira pela citação é o próximo passo natural do MCP.

Com 20 perguntas, 4 de diferença é sinal, não prova. Somado ao custo dobrado e a nenhuma vitória isolada
do Opus, basta para a decisão.

## 5. Palavra a palavra (`--include-partial-messages`)

Medido em 15/12/2026, no Claude Code 2.1.346–2.1.347, com o Sonnet. Com a flag, o stream-json traz,
além das mensagens inteiras, os pedaços de cada bloco enquanto o modelo escreve
(`stream_event` → `content_block_delta` → `text_delta`): cerca de 160 numa resposta de ~250
palavras. O núcleo manda cada pedaço à tela (`Out::Partial`) e o bloco inteiro o substitui; o log, o
banco e `tela.jsonl` guardam só o texto inteiro.

O mesmo pedido, com e sem a flag, direto no `claude -p` com as flags do cérebro:

| | primeira palavra | resposta completa | custo e cache |
|:-|:-|:-|:-|
| sem a flag | 6,0–7,4 s (tudo de uma vez) | 6,0–7,4 s | – |
| com `--include-partial-messages` | 1,0–1,3 s | 6,4–7,0 s | iguais: `cache_read` 8.833 nos dois modos, sem quebra de cache |

- **Processo frio:** 4,8–5,4 s até a primeira palavra com a flag, contra 11–12 s sem ela.
- **A flag não muda custo nem cache:** os pedaços são o mesmo texto chegando antes; o pedido ao
  modelo é o mesmo.

Pelo leme de verdade (`leme serve` numa pasta de dados descartável, um cliente WebSocket contando do
envio da linha; inclui a rota e o contexto que o núcleo monta):

| turno | primeira palavra | resposta completa | pedaços |
|:-|-:|-:|-:|
| primeiro, cérebro frio (~150 palavras) | 1,5–2,1 s | 5,0–5,2 s | 89–97 |
| seguinte, cérebro quente (~150 palavras) | 1,1–1,2 s | 4,1 s | 83–86 |
| com duas buscas na memória antes (duas frases) | 4,3 s | 4,3 s | 32 |
| interrompido no 20º pedaço | – | 2,2 s, marcado como interrompido | 21 |

- **Depois de uma ferramenta,** a resposta curta chegou quase toda de uma vez (32 pedaços em 20 ms),
  depois de 2,4 s sem nada desde a segunda busca. O que a tela mostra nesse intervalo são os passos
  («recall 2»).
- **Interrompido no meio,** o que já tinha chegado vira o texto do turno, na tela e em `tela.jsonl`,
  sem erro.
- **O ritmo:** ~30 pedaços por segundo. O app só refaz o texto que cresce (a lista da conversa fica
  memorizada) e a TUI desenha no máximo um quadro a cada 50 ms.

## 6. Modelo e esforço por tipo de tarefa (fase 4)

Medido em 15/12/2026, no Claude Code 2.1.347, com a conta única, numa cópia do leme no commit
b5e0cab. A medição pedida no `docs/plano.md`: tarefas reais de quatro tipos, nos três modelos e em
dois esforços, com o custo e a qualidade de cada combinação.

**Padrão de hoje (decisão do operador, 22/12/2026).** Haiku só quando o operador o escreve, no
pedido ou no `config.toml`, e nenhum padrão em esforço baixo. Vale a tabela abaixo, e não a da
medição de 15/12, que fica como registro:

| O quê | Modelo e esforço |
|:-|:-|
| entender e implementar, e a pesquisa | Sonnet, alto |
| revisar | Opus, alto |
| planejar, o complexo, o turno difícil e as análises | Opus, xhigh |
| o muito simples: título, resumo, Slack e cards | Sonnet, médio |

O Claude Code também escolhe o Haiku sozinho, em subagentes embutidos e tarefas de fundo. Por isso o
leme sobe o `claude` com `ANTHROPIC_DEFAULT_HAIKU_MODEL=claude-sonnet-5-6`, variável documentada que
troca o destino do apelido `haiku` e das tarefas de fundo sem mexer em quem herda o modelo da
conversa; o Haiku pedido pelo nome sobe sem ela. Provado em 22/12 no 2.1.355: o subagente embutido
`web-fetch`, que por padrão usa o `haiku`, rodou no `claude-sonnet-5-6`, e o `claude --bg` guarda a
variável na sessão do trabalho. O `claude-code-guide`, só da tela interativa, não foi provado.

**Os trabalhadores com o padrão novo** (22/12, Claude Code 2.1.355, três execuções de cada, sem
enviar nem criar nada: o envio e a criação iam a um canal e a um quadro que não existem, e o portão
os recusou). A primeira execução de cada um gravou o cache; as outras o leram. Nenhuma chamada teve
Haiku no `modelUsage`. O «antes» é o que já estava medido no Haiku (seções 6, 7 e 9); o Haiku não
foi rodado de novo.

| trabalhador | antes (Haiku) | depois: custo das 3 (US$) | tempo | teto (US$) |
|:-|:-|:-|:-|-:|
| título da pesquisa | não medido | 0,014 · 0,001 · 0,001 | 3 s | 0,05 |
| resumo do trabalho | não medido | 0,029 · 0,002 · 0,002 | 4 s | 0,10 |
| leitor do Slack, pedido leve | 0,009 a 0,020 | 0,098 · 0,037 · 0,026 | 16 a 33 s | 0,25 |
| enviador do Slack (recusado no portão) | não medido | 0,039 · 0,006 · 0,006 | 7 s | 0,25 |
| escritor de cards (recusado no portão) | não medido | 0,053 · 0,006 · 0,006 | 6 a 10 s | 0,25 |
| leitor que relê o card | não medido | 0,071 · 0,031 · 0,032 | 6 a 8 s | 0,25 |
| pesquisa de uma ordem agendada | ~0,004 | 0,196 · 0,212 · 0,180 | 46 a 51 s | 0,30 |
| pesquisa (`aprofundar`) | 0,013 a 0,016 | 0,405 · 0,373 · 0,474 | 76 a 83 s | 1,00 |
| pesquisa complexa (Opus, xhigh) | não existia | 2,360 · 2,967 · 2,308 | 207 a 214 s | 6,00 |

Só a pesquisa complexa ganhou teto próprio, o dobro da mais cara das três: no teto de US$ 1,00 ela
parava no meio. Um `teto_fundo_usd` escrito no `config.toml` vale para as duas. O prazo de 10 min
comporta as três. A pesquisa não tem teto por dia. Cortada no teto, ela fica «sem conclusão», diz o
limite e guarda o que achou. Se o modelo marca «complexo» na hora certa não foi medido: as três
execuções foram marcadas à mão. Três avisos:

- O leitor do Slack em trabalhador só lê pedidos abertos no `agy` (que usa o Gemini); no Claude ele só
  relê depois de um envio. Um pedido pesado, com oito fios inteiros, custou de US$ 0,30 a 0,49 no
  Sonnet: se esse caminho voltar a valer no Claude, o teto de 0,25 não basta.
- A ordem agendada custa umas 50 vezes o que custava. Com US$ 3,00 por dia, cabem cerca de 15 vezes,
  e uma pergunta mais difícil que a medida pode passar dos US$ 0,30 por vez. Os dois tetos se trocam
  em Configurações › Agenda.
- As análises usam o modelo forte, então subiram de esforço alto para xhigh; o custo delas não foi
  medido de novo.

**A decisão de 15/12**, superada. Os três modelos acertaram tudo nas 42 execuções; o Haiku custou, em
média, 5% do Opus e 10% do Sonnet. O padrão do `config.rs` (`TASKS`) passou a ser:

| Tipo | Modelo | Esforço | Quem usa |
|:-|:-|:-|:-|
| entender | Haiku | alto | o trabalhador de pesquisa (`aprofundar`) e o agente de tipo «entender» |
| planejar | Haiku | alto | o agente de tipo «planejar» |
| implementar | Sonnet | alto | o agente de tipo «implementar» (o padrão do `subir_agente`) |
| revisar | Haiku | alto | o agente de tipo «revisar» |

- **Implementar fica no Sonnet, não no Haiku**, por uma lacuna da medição e não por um resultado: as
  duas tarefas de implementar eram mudanças de uma função, e o agente típico trabalha horas num PR. Até
  medir uma tarefa longa, o Sonnet é a margem; custou 40% a 60% do Opus.
- **Esforço alto em todos:** no Haiku, ele custou meio centavo a mais por tarefa e deu respostas mais
  cuidadosas (o Haiku alto apontou, sem ser perguntado, um risco real na leitura do id do agente).
- O operador troca um tipo no `config.toml` (`[tarefas.implementar]` com `modelo` e `esforco`) e força
  outro modelo ou esforço no pedido. Os trabalhadores do Slack e de card já eram Haiku com esforço
  baixo e continuam.

**Método.** Cada execução foi um `claude -p` numa cópia do repositório, com `--model`, `--effort`,
`--output-format json`, `--max-budget-usd`, `--strict-mcp-config`, `--setting-sources project,local`,
`--no-session-persistence` e só as ferramentas da tarefa (`Read,Grep,Glob` nas de leitura; mais
`Edit`, `Write` e `cargo test|clippy|build|fmt` na de implementar). Duas rodadas, a segunda mais
difícil porque a primeira não separou os modelos:

| Tarefa | O que pedia | Como a nota foi dada |
|:-|:-|:-|
| entender | como o núcleo decide se uma proposta roda direto (níveis, turno contaminado, `ordem`, T3) | 6 pontos fixos e as linhas citadas conferidas no código |
| planejar | pôr as ligações do `links.toml` no L1 do cérebro | 6 pontos fixos (reuso, chamadas, espaço, testes, riscos, conferência) |
| revisar | um diff com 2 bugs plantados (o portão deixando a ação rodar duas vezes; o agente perdendo a conta) e uma troca de nome certa | bugs achados, sem falso alarme |
| implementar | `parse` de PR aceitar `dono/repo/pull/12` e links com sufixo | 10 casos de um teste oculto, os testes do projeto e o clippy |
| entender 2 | o caminho do agente: ambiente, briefing, id, pasta sem confiança, painel | 6 pontos fixos |
| revisar 2 | 3 bugs sutis (bytes contados como letras no mínimo da `ordem`; o painel que para de atualizar; a primeira resposta no lugar da última) | bugs achados, sem falso alarme |
| implementar 2 | `asked` ignorar acentos e pontuação, inclusive travessão e « » | 10 casos de um teste oculto, os testes do projeto e o clippy |

**Resultado.** Nota cheia em todas as 42: as respostas de entender e planejar cobriram os 6 pontos (o
Opus com esforço baixo deixou de dizer onde o turno é contaminado); as 12 revisões acharam todos os
bugs plantados e nenhuma acusou a troca certa; as 12 implementações passaram nos 10 casos ocultos, em
todos os testes e no clippy.

Custo (US$) e tempo de cada execução:

| Tarefa | Haiku baixo | Haiku alto | Sonnet baixo | Sonnet alto | Opus baixo | Opus alto |
|:-|-:|-:|-:|-:|-:|-:|
| entender | 0,010 · 16 s | 0,013 · 46 s | 0,156 · 20 s | 0,200 · 30 s | 0,275 · 18 s | 0,312 · 25 s |
| planejar | 0,012 · 32 s | 0,020 · 70 s | 0,166 · 25 s | 0,235 · 45 s | 0,216 · 24 s | 0,303 · 46 s |
| revisar | 0,007 · 16 s | 0,010 · 31 s | 0,089 · 12 s | 0,122 · 21 s | 0,182 · 15 s | 0,223 · 21 s |
| implementar | 0,009 · 31 s | 0,012 · 45 s | 0,099 · 19 s | 0,119 · 27 s | 0,217 · 23 s | 0,298 · 41 s |
| entender 2 | 0,010 · 23 s | 0,016 · 47 s | 0,140 · 21 s | 0,163 · 35 s | 0,310 · 25 s | 0,329 · 30 s |
| revisar 2 | 0,007 · 23 s | 0,012 · 54 s | 0,083 · 18 s | 0,111 · 22 s | 0,180 · 20 s | 0,237 · 25 s |
| implementar 2 | 0,013 · 52 s | 0,015 · 56 s | 0,110 · 24 s | 0,212 · 53 s | 0,256 · 40 s | 0,315 · 59 s |
| **média** | **0,010 · 28 s** | **0,014 · 50 s** | **0,120 · 20 s** | **0,166 · 33 s** | **0,234 · 24 s** | **0,288 · 35 s** |

- O Haiku é o mais barato e o mais lento: com esforço alto, leva o dobro do tempo do Sonnet, porque
  dá mais passos (13 a 15 turnos contra 5 a 8). Numa tarefa em segundo plano, o tempo pesa menos que o
  custo.
- A maior parte do custo é o contexto lido do cache (de 100 a 160 mil tokens por execução), não a
  resposta; por isso a diferença de preço entre os modelos aparece quase inteira.

**Gasto.** US$ 6,54 no total, contra o teto de US$ 15 e a estimativa de ~US$ 7 feita antes (pela
avaliação do `aprofundar` de 14/12 e pela proporção de preço entre os modelos; o pior caso dos tetos
por execução era US$ 14,50). US$ 0,72 disso foram as seis primeiras execuções de implementar, que
não mudaram nada: a cópia estava dentro de `~/.claude`, e o Claude Code trata arquivo dentro de uma
pasta `.claude` como sensível, pedindo permissão mesmo com o `Edit` liberado em `--allowedTools`. No
`-p`, sem ninguém para aprovar, os seis pararam ali e não contornaram. Refeitas numa cópia fora de
`.claude`.

**O que a medição não cobre.** Uma execução por combinação (sem repetição para medir a variação), uma
ou duas tarefas por tipo, todas no próprio leme e curtas (de 12 s a 70 s), e o estilo de resposta da
conta (o output style da organização) igual em todas. Uma tarefa longa de agente (um PR de várias
horas) é a próxima medida, antes de pôr implementar no Haiku.

## 7. O trabalhador com conector e o custo do turno

Medido em 15/12/2026, no Claude Code 2.1.347, com a conta padrão.

### O leitor do Slack só com o conector dele

O `worker::run` tirava o `ENABLE_CLAUDEAI_MCP_SERVERS` para o leitor ter o Slack, e com isso subiam
todos os servidores MCP da conta: 49 conectores do claude.ai e 3 locais. Agora ele nega no
`--settings` todos os que não são o das ferramentas dele. O leitor era, na medição, um `claude -p` Haiku com
esforço baixo (hoje Sonnet médio, seção 6), `--tools ""` e teto de US$ 0,25.

| | ferramentas | cache gravado na 1ª chamada | custo | tempo | o que voltou |
|:-|-:|-:|-:|-:|:-|
| antes, a frio (o operador, `claude -p` com as flags do leitor) | 1.057 | 977.905 | US$ 0,98 | – | – |
| antes, o leitor de verdade, um pedido real às 14:05 | 1.057 | 948.888 | passou do teto | 8,8 s | nada (vazio, sem erro) |
| depois, a frio (o primeiro pedido com só o Slack, resposta curta) | 30 | 47.227 | US$ 0,0094 | 6,2 s | a resposta |
| depois, o mesmo pedido das 14:05 pelo `leme slack` | 30 | 9.195 (e leu 38.207) | – | 24 s | 3,9 KB |
| depois, o mesmo pedido de novo, com o stream gravado | 30 | 26.172 em 6 chamadas (e leu 164.119) | US$ 0,0115 | 39,8 s | 7,8 KB |
| com o filtro por ferramenta, primeira rodada (cache frio, grava a lista) | 30 | 47.402 | US$ 0,0199 | 45 s | 4,6 KB |
| com o filtro por ferramenta, a seguinte (prefixo novo, frio) | 7 | 20.451 | US$ 0,0120 | 33 s | 5,0 KB |

- **O filtro por ferramenta:** dentro do Slack, as 23 ferramentas que o leitor não pede (o envio, os
  canvas, as listas) também vão negadas pelo nome inteiro, tirado do `tools` do `init` da rodada
  anterior. Num teste direto, negar uma ferramenta pelo nome a tira do contexto: com só duas do Slack
  liberadas, o `init` listou 2 ferramentas e a chamada gravou 13.528 tokens (US$ 0,0027). Num conector
  de cards com ~270 ferramentas, a sessão da fase 4 mediu US$ 0,26 a frio com o filtro só por
  servidor; com o filtro por ferramenta, só as da regra sobem a partir da segunda rodada.
- **Sem a lista no cache,** a primeira vez na máquina, o leitor esperou o `claude mcp list` (~13 s)
  antes de subir. Medido à mão, o `claude mcp list` leva de 13 a 22 s.
- **O `init` traz os servidores negados:** com a negação, ele listou 49 servidores e só as 30
  ferramentas do Slack. Por isso cada trabalhador pode somar os nomes dele à lista sem encolhê-la.
- **O nome da ferramenta** sai do nome do servidor: o que não é letra, número, `_` ou `-` vira `_` e,
  nos conectores do claude.ai, cada sequência de `_` vira uma só, sem `_` nas pontas. Conferido nos 52
  nomes da conta contra os nomes das ferramentas que o Claude Code mostra.

### O custo do turno é a diferença dentro do processo

O `total_cost_usd` do `result` de um cérebro soma todos os turnos do processo. Num `claude -p` Haiku
direto, cinco perguntas curtas na mesma sessão:

| processo | turno | `total_cost_usd` |
|:-|-:|-:|
| o primeiro | 1 | 0,00122 |
| | 2 | 0,00223 |
| | 3 | 0,00234 |
| o segundo, com `--resume` da mesma sessão | 1 | 0,00011 |
| | 2 | 0,00023 |

O total recomeça do zero num processo novo, mesmo retomando a sessão. O turno passa a custar a
diferença para o anterior do mesmo processo. Pelo leme de verdade (`leme serve` numa pasta de dados
descartável, Sonnet, três mensagens curtas na mesma frente):

| turno | `total_cost_usd` (o que a tela mostrava) | o custo do turno agora | cache gravado | cache lido |
|-:|-:|-:|-:|-:|
| 1 | 0,0151 | 0,0151 | 3.526 | 9.327 |
| 2 | 0,0291 | 0,0140 | 3.259 | 9.630 |
| 3 | 0,0306 | 0,0015 | 37 | 12.889 |

O log de antes não foi reescrito, porque ele é só de acréscimo. Um registro `turn` sem o campo
`total` traz em `cost` o total do processo; o `/custo` só lê os registros do dia, então o número de
hoje mistura os dois até o fim do dia em que a versão nova entrou.

## 8. O formato do cérebro contra o estilo de resposta forçado

Medido em 16/12/2026, no Claude Code 2.1.348, com a conta padrão.

A conta do operador liga, pelas configurações gerenciadas da organização, um plugin cujo estilo de
resposta vem com `force-for-plugin: true`. Ele chega ao cérebro como instrução de estilo na conversa
(o anexo `output_style_instructions`), e os hooks do mesmo plugin somam ~3,1 mil caracteres de
contexto que também descrevem aquele formato. As respostas saíam com os títulos dele e centenas de
palavras.

### As sondas

Um `claude -p` com as flags do cérebro (`--restricted`, as quatro ferramentas, o MCP do leme, o
`--settings` com a negação de segredos e o portão), Sonnet com esforço baixo, sessão nova a cada
sonda e a mesma pergunta de problema, sem ferramenta a chamar («meu teste de integração passa local
e falha no CI com timeout, o que costuma ser?»). O anexo e o tamanho do prompt vêm do transcript da
sessão.

| variante | estilo forçado entra | ferramentas do leme | prompt de sistema | tokens de entrada | custo | palavras | títulos |
|:-|:-:|-:|-:|-:|-:|-:|:-:|
| a de antes (`--append-system-prompt`, persona antiga) | sim | 11 | 18,1 mil caracteres | 20.065 | US$ 0,023 | 371 | sim |
| + `"outputStyle": "default"` no `--settings` | sim | 11 | 18,1 mil | 20.067 | US$ 0,024 | 421 | sim |
| `--system-prompt` no lugar do `--append-system-prompt` | sim | 11 | 13,0 mil | 18.440 | US$ 0,080 | 260 | sim |
| `--safe-mode` | não | 0 (o MCP do leme não sobe) | 18,1 mil | 14.479 | US$ 0,066 | 354 | sim |
| persona nova | sim | 11 | 19,6 mil | 20.716 | US$ 0,050 | 286 | não |
| persona nova + a linha de formato no fim da mensagem | sim | 11 | 19,6 mil | 20.815 | US$ 0,018 | 122 | não |

- **O `outputStyle` do `--settings` não tira o estilo:** o forçado pelo plugin vence.
- **O `--system-prompt` também não:** o estilo não vai no prompt de sistema, vai na conversa. Ele
  encolhe o prompt em ~5 mil caracteres, mas perde o prefixo em cache que todas as sessões da conta
  dividem, e a primeira chamada de cada sessão nova custou 3,5 vezes mais.
- **O `--safe-mode` tira o estilo e o MCP do leme junto,** e os hooks do plugin gerenciado continuam
  (a resposta saiu com os títulos do mesmo formato, que os hooks descrevem). Não serve.
- **A persona dizer que o formato dela vence tira os títulos.** A linha de formato que o núcleo põe
  no fim de cada mensagem (`chat::FORMATO`), perto da pergunta, encurta a resposta pela metade. Numa
  segunda pergunta, que passa pela memória sem achar nada, foram 140 palavras só com a persona e 90
  com a linha.

**Em 28/12 a linha de formato saiu.** Na conta que o leme usa não há mais plugin ligado pela organização, e
nada dele chega à sessão (conferido no registro, Claude Code 2.1.358): o jeito de responder ficou só em
`diretrizes/sessao.md`. Numa conta que volte a ter um estilo forçado, a medida acima volta a valer. Nos trabalhos ele volta por outro caminho, um
plugin ligado pelo próprio operador (seção 12).

### A avaliação com o cérebro de verdade

`leme serve --sem-vigia` numa pasta de dados à parte, com uma cópia do `leme.db` sem a tabela
`brain`, e as cinco perguntas reais do operador sobre um aviso de settings, em sequência, na mesma
frente: o binário da `main` antes, o deste PR depois, cada um com a sua cópia. A pesquisa que um
turno começasse era parada no fim dele. As perguntas e as respostas não estão aqui porque são da
organização.

| pergunta | palavras antes | depois | títulos antes / depois | narração antes / depois | cartão de ação antes / depois | fatos |
|:-|-:|-:|:-:|:-:|:-:|:-|
| 1, quais são as minhas (simples) | 231 | 59 | sim / não | não / não | 0 / 0 | iguais |
| 2, o que aconteceu (explicação) | 279 | 84 | sim / não | sim / não | 0 / 0 | iguais |
| 3, resumo do porquê (explicação) | 195 | 76 | sim / não | sim / não | 0 / 0 | iguais |
| 4, tem card? (simples) | 202 | 39 | sim / não | sim / não | 0 / 0 | iguais |
| 5, onde está o card (simples) | 184 | 77 | sim / não | não / não | 0 / 0 | iguais, e um a mais |
| **mediana** | **202** | **76** | | | | |
| **mediana das simples** | **202** | **59** | | | | |

- Narração é um bloco de texto antes de uma ferramenta na conversa, ou a resposta contando o caminho
  («li o card agora», «vou conferir»). Depois, cada turno deixa um bloco só na conversa.
- O custo das cinco foi US$ 0,19 antes e US$ 0,22 depois. A primeira pergunta, que abre a sessão e lê
  o Slack, custou US$ 0,13 contra US$ 0,07; as outras quatro custaram menos.


## 9. A agenda: quanto custa uma vez, e o lembrete na hora (fase 5)

Em 16/12, o núcleo de verdade (`leme serve --sem-vigia`), com uma cópia do `leme.db` sem a tabela
`brain`, numa pasta de dados à parte. Quatro pedidos na conversa, o núcleo fechado por 5 min e aberto
de novo, e depois duas ordens vencidas gravadas à mão antes de abrir.

| o que | tempo | custo |
|:-|-:|-:|
| o cérebro agenda o lembrete (primeiro turno da frente, a frio) | 22,0 s | US$ 0,109 |
| o cérebro agenda uma ordem (frente quente) | 3,8–4,0 s | US$ 0,012–0,014 |
| «o que está agendado?» | 2,2 s | US$ 0,008 |
| uma vez da pesquisa de uma ordem, sem novidade | ~11 s | ~US$ 0,004 |
| uma vez da pesquisa de uma ordem, com novidade (vira tarefa pronta) | ~10 s | US$ 0,0034 |
| o lembrete marcado para as 16:34 | chegou às 16:34:00,9 | sem modelo |

- A pesquisa de uma ordem roda no modelo e no esforço da tarefa «entender» (seção 6; os números da
  tabela são com o Haiku). No Sonnet, o padrão de hoje, uma vez custa ~US$ 0,20: com os tetos padrão
  (US$ 0,30 por vez e US$ 3,00 por dia), uma ordem de 5 em 5 minutos gasta o dia em cerca de 15
  vezes, pouco mais de uma hora, e as ordens param até o dia seguinte.
- Sem novidade, nada foi à conversa nem ao painel: só a linha da ordem mudou («16:33 · sem
  novidade»). Uma ordem achou o PR já mergeado na primeira vez; a outra vigiava um PR que foi
  mergeado durante a prova, e achou quando o núcleo abriu de novo (a vez vencida 37 s antes de abrir
  roda, dentro da folga de 60 s).
- Com o núcleo fechado, um lembrete vencido 10 min antes e uma ordem de 5 em 5 minutos vencida 12 min
  antes viraram uma linha só ao abrir («com o leme fechado: o lembrete «revisar o PR do frete» era
  hoje às 16:41 · «CI da main» não rodou 3 vezes»); nenhuma rodou, e a ordem seguiu na próxima vez.


## 10. O prompt da conversa retomada: o gravado ou o de agora

Em 22/12, o Claude Code 2.1.356 direto, sem ferramentas do leme, no Sonnet com esforço médio e um prompt
de ~11 mil tokens (o da conversa do leme) com uma palavra-chave no começo. A conversa nasce com «AZUL» e
sobe de novo com «VERDE» no `--system-prompt`; a pergunta é qual é a palavra-chave.

| a conversa nasceu | subiu de novo | respondeu |
|:-|:-|:-|
| sem a opção | `--resume`, sem a opção | AZUL |
| sem a opção | `--resume`, com `--system-prompt-snapshot off` | VERDE |
| sem a opção | `--resume --fork-session`, com `off` | VERDE |
| com `off` | `--resume`, com `off` | VERDE |

- **O cache continua valendo com `off`:** cada mensagem seguinte leu do cache tudo o que a anterior deixou
  (11.806, 11.821, 11.837 e 11.853 tokens) e gravou só o novo (15, 16, 16 e 421), também depois de fechar
  e retomar com o mesmo prompt. Sem a opção é igual (leu 11.389, 11.402 e 11.418; gravou 13, 16 e 420). O
  prompt que mudou se grava de novo uma vez, na primeira mensagem depois da troca.
- **No leme inteiro** (`leme serve --sem-vigia`, dados à parte, com o Slack da conta ligado): uma conversa nascida na versão anterior,
  com uma pasta a mais no `repos.toml` antes de subir de novo. Na versão nova ela citou a pasta nova; na
  anterior, não. A primeira mensagem depois da troca gravou o contexto de novo (30.170 tokens, US$ 0,12), e
  as seguintes leram tudo do cache (30.170 e 30.356 lidos, 186 e 169 gravados, US$ 0,004 cada).
- **Uma lista dita na conversa vence a do prompt novo.** Com «as regras que valem agora» trazendo Sonnet
  numa mensagem antiga, e Opus no prompt de agora, a resposta foi Sonnet em 3 de 3. Por isso a conversa
  retomada recebe a lista de regras de novo.
- **Perguntar ao CLI se ele conhece a opção** (`claude --help`) leva 0,06 s, uma vez por processo da
  conversa.

## 11. Sem rede: quanto o Claude Code insiste

Em 22/12, o Claude Code 2.1.356 direto, em `-p` com stream-json, atrás de um proxy local que recusa toda conexão
(`HTTPS_PROXY=http://127.0.0.1:9`), uma vez. A cada tentativa sem resposta ele emite `system/api_retry`, com o número da tentativa, `max_retries: 10` e `error_status: null`.

| Tentativa | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
|:-|-:|-:|-:|-:|-:|-:|-:|-:|-:|-:|
| Segundos desde o começo | 3 | 3 | 4 | 7 | 12 | 20 | 38 | 72 | 108 | 144 |

Ele desiste aos 179 s, e o leme repetia o turno uma vez: a mensagem levava uns 6 minutos para voltar à
fila. Agora o turno acaba na quarta tentativa, em uns 7 s, se nada se escreveu nem rodou.

- **A conferência da rede** (`Chat::probe`), em 23/12, com o 2.1.357, do mesmo jeito e uma vez de cada: com rede, respondeu
  «ok»; sem ela, insistiu até o corte. Com `--no-session-persistence`, nenhuma conversa ficou em `~/.claude/projects/`.
- **Uma recusa do servidor** traz o código em `error_status`, e nela o leme deixa o Claude Code insistir.
- **Um certificado recusado** falha na hora, sem nenhum `api_retry` (testado com um servidor local de certificado próprio).
- **Não medido:** um trabalho em segundo plano que perde a rede. Cortar a rede da máquina derrubaria as outras sessões.

### A rede que cai no meio, e a que engole a conexão

Em 23/12, o 2.1.357 atrás de um proxy local que se derruba e se religa, em dois modos: recusar a conexão, ou aceitá-la e
não responder nada. O Claude Code direto, de uma a seis vezes cada caso:

| O que acontece | Quanto |
|:-|-:|
| Maior silêncio enquanto escreve | 0,15 s |
| Maior silêncio enquanto pensa (`thinking_tokens`) | 1,4 s |
| Silêncio quando a rede cai no meio do texto, nos dois modos | 180 s |
| Silêncio com a conexão engolida antes da mensagem | mais de 188 s |
| Pergunta curta com rede: pronto, e o primeiro sinal do Claude | 0,8 s e 1,4 a 1,7 s |
| Pergunta curta sem rede: pronto, e a segunda recusa | 2,5 s e 3,1 a 3,8 s |

Sem rede, o `mcp_status` e o `claude mcp list` respondem sem erro, só com os servidores da máquina: os conectores da conta
somem da lista. Era por eles que o leme esperava um minuto, e abrir sem rede gravava a lista sem eles.

O leme inteiro (o núcleo de verdade, com uma cópia dos dados), antes e depois:

| Até a faixa «Sem rede» | Antes | Recusa | Engole |
|:-|-:|-:|-:|
| A rede cai no meio da resposta | 178 s | 6,3 a 7,4 s | 8,6 a 8,8 s |
| A rede já caiu quando a mensagem sai, com o leme recém-aberto | 65 a 67 s | 5,6 a 7,1 s | 8,1 a 8,3 s |
| Ninguém escrevendo, e a janela avisa | – | 3,6 s | – |

Na volta, a faixa some em 1,4 a 1,9 s com o aviso da janela, e em 21,5 e 21,7 s sem ele. Na primeira rajada depois de
abrir, as mensagens 2 a 5 aparecem em menos de 0,1 s; antes, em 2 a 3 s, porque o motor esperava o Claude Code subir.

**O enchimento.** Ao retomar uma conversa com um turno cortado, o Claude Code põe nela «No response requested.» no lugar da
resposta. Depois de alguns, o Sonnet às vezes responde isso a um pedido de verdade: 5 vezes em umas 100 respostas da
prova, uma delas depois de três cortes. O leme trata como não ter respondido (`brain::FILLER`).

## 12. A resposta de um trabalho contra o estilo de resposta forçado

Medido em 28 e 29/12/2026, Claude Code 2.1.358, Sonnet com esforço alto. Um trabalho roda com os plugins da
conta, e um deles trazia um estilo de resposta forçado (seção 8), com títulos e seções. O «como falar com o
operador» ia só no briefing, um arquivo que o trabalho lê no começo, e perdia para o estilo.

A prova: cinco pedidos inventados (implementar uma opção, propor uma medição, três ações num quadro, revisar
uma branch, confirmar um alcance), com o briefing, a ferramenta de entrega e os ganchos que o leme gera. O
trabalho rodou uma vez por pedido; o fim (registrar e responder) saiu três vezes com o recibo de antes e três
com o de agora, em ramos da mesma sessão (`--resume --fork-session`).

| Palavras na resposta, com o que o núcleo acrescenta | Antes | Depois |
|:-|-:|-:|
| implementar (mediana de 3) | 119 | 63 |
| propor | 190 | 64 |
| quadro | 54 | 49 |
| revisar | 223 | 70 |
| confirmar | 89 | 58 |
| **mediana das 15** | **119** | **60** |
| maior das 15 | 234 | 76 |

O que se precisava saber continuou nas 15: o resultado, o teste que falha e o que só foi lido no código, o
conflito, a loja no ar no teste de carga, a pausa que nada faz valer. Saíram em parte dois pontos: a pergunta
sobre um ambiente de teste (2 de 3, antes 3 de 3) e o custo de uma rodada paga que ninguém pediu (0 de 3, antes
1 de 3). Com uma decisão registrada de propósito, três vezes, a resposta ficou entre 67 e 85 palavras, fechou na
pergunta com as opções, e o núcleo não a repetiu. Antes, no pedido de revisão, o núcleo repetia a pergunta
embaixo da resposta nas três vezes, porque ela não terminava a linha em «?».

Depois da revisão, a instrução passou a pedir a recomendação junto da pergunta e a deixar sair inteiras a
análise e a explicação pedidas, além do relatório. Repetido com o texto final, em sessões novas: a revisão
ficou em 66, 67 e 70 palavras; a decisão registrada de propósito, em 89, 91 e 94, com a recomendação nas três;
e uma explicação pedida saiu inteira (433 palavras).

A instrução vai no recibo da entrega, que é o que o modelo lê logo antes de responder.

**No Opus** (29/12/2026), com os tipos «revisar» (esforço alto) e «planejar» (esforço máximo do tipo, `xhigh`),
duas rodadas de cada, com o recibo de antes e o de agora:

| Palavras na resposta | Antes | Depois |
|:-|-:|-:|
| revisar (mediana de 2) | 180 | 79 |
| planejar | 296 | 99 |
| **mediana das 4** | **237** | **84** |

**O que depende do operador vai em `decisao`** (29/12/2026, Sonnet). O núcleo mostra a decisão mesmo quando a
resposta não a cita, e a descrição do campo dizia só «uma escolha, uma credencial, uma autorização». Com ela,
em seis rodadas do pedido de proposta e seis do de implementar, nenhuma registrou decisão e nenhuma resposta
perguntou nada. Ela passou a dizer que vale o que fica em aberto no pedido, mesmo com o resto pronto, incluindo
um gasto a autorizar e um dado que só ele tem.

- **Proposta:** o trabalho perguntou em 10 de 10 rodadas, sobre o ambiente de teste em 5 e sobre a data em 5,
  conforme o que aquela sessão deixou em aberto.
- **Rodada paga:** saiu em 2 de 9. O pedido não manda rodar nada pago (o script chama um modelo de mentira), e o
  trabalho não a trata como pendência. Exigir o campo na ferramenta, com `null` permitido, deu 0 de 3 e ficou de
  fora.
- **O custo:** num pedido sem nada a decidir, o trabalho ofereceu juntar na principal em 1 de 3 (antes 0 de 3),
  apesar de a descrição dizer que oferta não é decisão. As sessões não são a mesma, e a amostra é pequena.

