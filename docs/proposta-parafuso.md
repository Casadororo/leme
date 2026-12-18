# Proposta 1: apertar o parafuso

O desenho de hoje fica: as frentes, o roteador, um cérebro por frente, os trabalhadores, a memória, a
persona e o cartão de ação. O que muda é cada buraco do diagnóstico, fechado onde ele está. A pergunta
que esta proposta responde é: **dá para o leme de hoje ficar confiável sem refazer?** A resposta, com a
prova no fim da página, é sim para sete dos oito buracos; para o oitavo (o leitor de cards) a resposta é
«sim, mas dependendo de uma linha de configuração que a proposta não pode pôr no repositório».

## Por onde passa uma mensagem

```
operador ─► roteador (frente) ─► monta o turno ─► cérebro (Sonnet, esforço baixo) ─► resposta
                                    │                 │  ▲
                                    │                 │  └─ 2ª olhada: a resposta desistiu e há fonte
                                    │                 │     por tentar? o mesmo fio volta 1 vez, no Opus
                                    │                 ├─ recall / entity / rodada ─► memória
                                    │                 ├─ ler_cards ─► leitor (Haiku): busca por texto + Read do resultado salvo
                                    │                 ├─ Read/Grep/Glob/Bash ─► código, sessões, git e gh (portão)
                                    │                 └─ propor_* ─► cartão ─► Enter do operador ─► escritor
```

O que o núcleo põe no turno, e o que mudou:

- **Contexto de continuidade (L1):** os seis últimos turnos da frente. O corte agora guarda o começo
  e o fim do turno e, do meio que sai, os identificadores (número de card, link, tabela, arquivo) numa
  linha. O último turno cabe 3.600 caracteres, os outros 1.600 (antes, 1.100 para todos, cortados no
  meio de uma frase).
- **Regras de repositório:** só entram quando a mensagem é de código ou de dado (consulta, tabela,
  erro, PR, arquivo…) e cita o repositório ou é o da frente. Achar um card ou lembrar de uma conversa
  não carrega mais as regras (eram ~17 mil caracteres por cérebro novo).
- **Consulta ou SQL:** o turno nasce no modelo forte (Opus, esforço alto) e leva a regra de conferir
  tabela e coluna na fonte antes de escrever. Não depende de o cérebro lembrar de chamar o
  `pensar_fundo` (ligou 0 vezes em 26 respostas).
- **Sessões:** o cérebro lê a raiz de sessões (`LEME_SESSOES`, por padrão `projects/` da conta).

## O que mudou, buraco por buraco

| # | Buraco | O que fecha | Onde |
|:-|:-|:-|:-|
| 1 | O leitor de cards não achava | O leitor ganha as buscas por texto do conector (as com `q`), a leitura do resultado salvo em arquivo (`Read` e `Grep` só na pasta `tool-results`) e devolve os dados com a cobertura **medida pelo núcleo** (as ferramentas que chamou, e a recusa de uma que errou). Sem texto e com recusa, é erro, não «achei nada» | `cards.rs`, `worker.rs` (`so_com`) |
| 2 | Memória: recorte de 200 caracteres | O recorte vai onde mais termos da pergunta se juntam, e número, link e `snake_case` pesam mais que palavra. Nova ferramenta `rodada` abre a rodada inteira pelo id que o `recall` mostra | `recall.rs`, `mcp.rs` |
| 3 | Sessões e travas | `LEME_SESSOES` entra no `--add-dir` do cérebro. O portão aceita `a \| b`, `a && b` e `a ; b` quando cada parte passa sozinha e o que vem depois de `\|` é um filtro de leitura (`head`, `tail`, `wc`, `sort`, `uniq`, `cut`, `grep`) sem arquivo; `\|\|`, `&` sozinho, `$`, crase, `>` e `<` continuam recusados | `history.rs`, `brain.rs`, `config.rs` |
| 4 | Desistir | A resposta que começa com «não achei» fica retida; se ainda há fonte por tentar (cards, sessões, Slack, código, rodada aberta), o núcleo manda o mesmo fio de volta, uma vez, no modelo forte, com a lista do que faltou. Só passa «não achei» depois de tentar tudo, ou se já tentou | `guard.rs`, `chat.rs` |
| 5 | O fio | Corte com começo, fim e identificadores do meio; o último turno com mais espaço | `context.rs` |
| 6 | A fala e o peso | Os títulos do estilo da conta saem do texto por código, porque o plugin da organização os injeta no cérebro por um hook que nenhuma flag documentada desliga com o portão ligado (ver «O que não deu»). As regras só entram com assunto de código | `guard.rs`, `context.rs` |
| 7 | Fatos de código e dados | Consulta ou SQL no pedido: modelo forte desde o começo e a regra de ler as regras do repositório e conferir na fonte, com as regras já no turno | `guard.rs`, `chat.rs` |
| 8 | Erro de ferramenta | O leitor de cards devolve erro (`isError`) quando a ferramenta recusou e não trouxe nada, e a cobertura medida cita a recusa quando trouxe algo | `cards.rs` |

## O que morreu e o que é novo

**Morreu:** nada. Nenhuma peça foi removida, o protocolo do `leme serve` é o mesmo, o app não muda.
Mudou de comportamento: o recorte do `recall` (o mesmo tamanho, outro lugar), o corte do L1 e o
momento em que as regras de repositório entram.

**Novo:** `src/guard.rs` (consulta pede o modelo forte, a segunda olhada, a retirada dos títulos de
estilo), a ferramenta `rodada`, a cobertura medida do leitor, a leitura do resultado salvo, os
filtros depois de `|`, `LEME_SESSOES` e `LEME_INGEST`.

## Os modelos e os tetos

| Quem | Modelo | Esforço | Teto |
|:-|:-|:-|:-|
| Cérebro, caminho barato | Sonnet | baixo (`esforco`) | o de sempre: nenhum a mais |
| Cérebro, consulta/SQL ou segunda olhada | Opus (`modelo_forte`) | alto (`esforco_forte`) | só o turno em que dispara; volta ao Sonnet no fim |
| Leitor de cards | Haiku | baixo | US$ 0,50 por chamada (o de hoje) |
| Escritor de cards, enviador do Slack | Haiku | baixo | os de hoje |
| Pesquisa e análise | os de hoje | | os de hoje |

**Quando sobe de modelo:** (a) a mensagem pede consulta, query, SQL ou `select`; (b) a resposta
desiste e ainda há fonte por tentar. Nos outros turnos, o custo é o de hoje: a única adição de custo
no caminho barato é a cobertura medida (texto de uma linha) e o recorte do L1 maior, que vai só ao
cérebro novo.

## Como acrescentar

**(a) Uma fonte ou conector novo.** O conector é um texto no `~/.config/leme/*.toml` e uma ferramenta
do leme. Uma fonte de leitura é um trabalhador estreito, como `cards::read` e `slack::read`: lista de
ferramentas na regra do portão, `worker::run`, e uma ferramenta em `mcp.rs` que devolve o texto marcado
como de terceiros e contamina o turno. Para o leme tentar a fonte antes de desistir, entra uma linha na
lista de `guard::sources`, com o nome das ferramentas que contam como tê-la tentado.

**(b) Uma ação nova que pede Enter.** Igual às de hoje: uma proposta em `actions.rs` (tipo, texto e
destino exatos), a ferramenta `propor_*` em `mcp.rs` que só cria a proposta, e o escritor com portão que
só aceita a entrada aprovada, uma vez. O Enter é do núcleo e não muda.

**(c) Outro harness ou modelo no lugar do Claude Code.** Aqui a proposta é honesta: **ela não ajuda**.
Os cérebros, os trabalhadores, as análises e a pesquisa chamam o `claude` com flags próprias do Claude
Code (`--restricted`, `--allowedTools`, hook `PreToolUse`, `--resume`, os pedidos de controle do
stream-json), e o `Brain::turn` e o `worker::run` leem o formato de eventos dele. O único ponto de
troca hoje é `LEME_CLAUDE` (o binário), então um harness novo precisa ser um executável que fale esse
mesmo protocolo, ou a troca passa a ser um refactor (as propostas 2 e 3 desta rodada). Mudar de modelo
dentro do Claude Code é uma linha do `config.toml`.

## O que não deu para fechar sem refazer

- **O estilo de resposta da conta não sai pela origem.** O plugin da organização o injeta no cérebro
  por um hook de início de sessão, que roda mesmo com `--restricted`; `--safe-mode` o desliga mas
  desliga também o hook do portão do leme (medido: o hook não disparou, a leitura passou), então é
  inaceitável; e `enabledPlugins: false` no `--settings` não o desliga. A saída aqui é por código:
  os títulos conhecidos saem do texto, e a persona e o lembrete de formato vencem no resto. Se o
  estilo mudar de forma, o filtro não vê. Fechar na origem pede um harness que não carregue os plugins
  da conta, e isso é uma das propostas de refactor.
- **O leitor de cards precisa da busca na configuração.** A lista de ferramentas de leitura é do
  `cards.toml` privado, e o nome do conector não pode entrar no repositório. Sem as ferramentas de busca por texto do
  conector (as que têm o parâmetro `q`) na lista `leitura`, o leitor continua sem busca e a proposta
  não fecha o buraco 1.
  Não é código: é uma linha de configuração de quem usa.
- **A segunda olhada é regex de frase.** A detecção de «não achei» é por frases conhecidas; uma
  desistência dita de outro jeito passa. É a parte mais frágil, e a que o benchmark deve forçar.

## Premissas

1. Sessões de hoje são legíveis ao cérebro como o resto do histórico dele; segredos pelo nome de
   arquivo continuam negados, e o ingest continua redigindo o que entra na memória, mas a leitura
   direta de uma sessão traz o texto cru.
2. `LEME_SESSOES` diferente da pasta da conta fecha a pasta de verdade por regra de negação no
   `--settings` do cérebro (Read, Grep e Glob).
3. Os cinco ganchos do benchmark: `LEME_DATA` (já existia, e a pasta de trabalho de toda chamada de
   modelo é `<LEME_DATA>/run`), `LEME_SESSOES` e `LEME_INGEST=0` (novos), o Enter nunca dado pelo
   benchmark, e a medida de custo de fora, pelas conversas do Claude Code gravadas para essa pasta.
