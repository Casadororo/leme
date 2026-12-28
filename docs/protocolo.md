# O protocolo entre o leme e os agentes (versão 1)

Hoje o leme lê o texto final do agente e o mostra. Se o agente fez dois dos três pedidos, ninguém
percebe antes de você. O protocolo muda isso: **o agente entrega ao leme, o leme confere, e só então
chega a você**, com o pedido completo ou com uma decisão que é mesmo sua.

Vale para o trabalho num repositório, a análise, a pesquisa e a conversa principal.

## A ideia em cinco linhas

1. O pedido vira uma lista de itens antes de o agente começar. A lista fica no leme; o agente não a
   edita.
2. O agente fala com o leme por ferramentas, com formato conferido na hora. O texto livre continua ao
   vivo, só para você ler.
3. Toda vez que para, o agente entrega: a resposta para você e, item por item, o estado e a prova.
4. Um revisor, que só lê, abre as provas e compara com as suas palavras.
5. Falta algo que o agente consegue fazer? O leme devolve a ele. Falta algo que só você decide? O leme
   pergunta, com a recomendação dele.

## Os dois canais

| Canal | O que leva | Quem usa |
|:-|:-|:-|
| Ferramenta do leme (MCP) | o que decide o estado do pedido: a entrega, o impedimento, a pergunta | o núcleo |
| Texto livre, ao vivo | o que se lê enquanto o agente trabalha, com o plano e o passo de agora | você |

Os dois saem na mesma vez, e um não atrasa o outro (medido: o texto começa em ~5 s, a entrega chega em
~7 s). O núcleo nunca tira o estado de um item do texto livre, salvo quando a entrega falta. O plano («Plano:»,
«Passo 2:») continua vindo dele, como hoje: é andamento, e não resultado.

## O pedido

O núcleo o cria antes de o agente subir e o guarda ao lado da tarefa, então ele sobrevive a fechar o app, a
trocar de sessão e a compactar a conversa.

```json
{
  "v": 1,
  "palavras": ["revisa o export, roda a conferência do fechamento e me diz os números"],
  "itens": [
    { "id": 1, "texto": "Revisar o módulo de export", "conferir": "os achados citam arquivo e motivo" },
    { "id": 2, "texto": "Rodar a conferência do fechamento", "conferir": "a saída do comando" },
    { "id": 3, "texto": "Dizer os números que ela deu", "conferir": "os números estão na resposta" }
  ]
}
```

- **`palavras`** são as suas mensagens, literais. Quem grava é o núcleo. O revisor as lê junto com os
  itens, então um pedido que não virou item também é cobrado. Com várias mensagens no mesmo turno, entra a
  que pediu o trabalho; as outras vão ao revisor à parte (`junto`), para o caso de corrigirem o pedido, e
  nada delas vira item. Na prova com o Claude Code, o trabalho do e-mail foi cobrado pela coluna do export,
  que chegou no meio e já estava com outro trabalho.
- **Quem quebra o pedido em itens é o cérebro**, na mesma chamada que começa o trabalho (o `itens` do
  `comecar_trabalho`). O núcleo grava a lista e a mostra no bloco da tarefa, então dá para ver na hora o
  que ficou de fora.
- **Lista vazia ou que não veio:** o núcleo não recusa nem inventa; o pedido vira um item só, com as suas
  palavras inteiras, e a conferência é contra elas.
- **Lista com menos itens que o pedido** é onde um pedido sumiria antes de existir, e contar itens não o
  acha. Quem acha é o revisor: ele compara as `palavras` com os itens e, para o que ficou de fora, cita o
  trecho literal. O núcleo só aceita a citação que está mesmo nas suas palavras; ela vira um item novo e
  segue o caminho dos outros (a volta, ou «em parte»). Se a mesma mensagem abriu outros trabalhos, o
  revisor recebe o título e os itens deles, para não cobrar de um o que foi para o outro.
- **Item não se apaga nem se reescreve.** O que você disser no meio entra nas `palavras`. Quando a mensagem
  passa pelo cérebro (`dizer_ao_trabalho`), ele põe na lista o que ela acrescenta, só com um trecho literal do
  que você disse (o núcleo recusa o resto), e a `entregar` já cobra o item novo. Quando você escreve direto na conversa do trabalho, quem acha o pedido novo é o revisor: ele o
  cita, e a citação vira item. Quando duas falas se contradizem, vale a mais nova.

## O que o agente manda

Uma ferramenta, a **`entregar`**, uma vez, sempre que vai parar. O núcleo põe a versão, o número da vez e
um id; o agente não os escreve.

```json
{
  "resposta": "Revisei o export e achei dois defeitos: …",
  "itens": [
    { "id": 1, "estado": "feito", "prova": "relatorios/export.py: a data sai em mês/dia/ano" },
    { "id": 2, "estado": "nao_feito", "falta": "a base de homologação está ocupada" },
    { "id": 3, "estado": "nao_feito", "falta": "depende do item 2" }
  ],
  "impedimento": {
    "o_que": "a base de homologação atende uma conferência por vez",
    "tentei": ["rodei duas vezes, com 1 minuto entre elas"],
    "passa_sozinho": true,
    "tentar_em_min": 5
  },
  "decisao": null,
  "criado": []
}
```

- **`resposta`** é o que você lê, inteira. É obrigatória, porque duas vezes nas provas o agente declarou
  um texto que não tinha escrito. Na conversa principal ela não existe: lá a resposta é o texto ao vivo.
- **`estado`** de cada item: `feito` ou `nao_se_aplica` (com a prova ou o motivo), `em_parte` ou
  `nao_feito` (com o que falta).
- **`decisao`**: a pergunta, as opções com o efeito de cada uma e a recomendação. Só para o que é seu.
- **`criado`**: o que ficou para trás (a branch, o PR, o arquivo, o ambiente de pé).
- **Não há estado geral no contrato.** O núcleo o calcula dos itens, para o agente não dizer «completo»
  com um item por fazer.

## Dois estados, que não se misturam

O agente parar não quer dizer que o pedido acabou.

| Do agente | Do pedido | O que você vê |
|:-|:-|:-|
| rodando | em andamento | rodando |
| parado | conferindo, ou esperando algo que passa sozinho | rodando, com uma linha: «conferindo», «espera a base liberar; tenta às 14:10» |
| parado | completo | pronto |
| parado | em parte, depois de o leme insistir | «Pronto em parte», com o que ficou de fora e por quê |
| parado | feito, com item sem como conferir | pronto, com a linha do que o leme não conferiu |
| parado | precisa de você | precisa de você, com a pergunta |
| caiu | falhou | falhou, com o motivo |
| parado por você | cancelado | parado |

Os nomes se traduzem para os dos padrões abertos A2A e MCP Tasks (`working`, `input_required`,
`completed`, `failed`, `canceled`). Nenhum dos dois tem «em parte» nem prova por item.

## A conferência

Uma por entrega, nunca uma por passo. O revisor é uma sessão do leme que só lê (arquivos, `git` e `gh`),
recebe as suas palavras, os itens, a entrega e o que o leme viu o agente fazer: os comandos, com o fim da
saída de cada um, e as chamadas aos conectores, com o começo da resposta. O card que o sistema respondeu
estar em pronto é prova; o que o agente diz ter feito não é. Devolve, para cada item, `confirmado`, `falta`
ou `sem_como_conferir`, e uma saída (abaixo). O `sem_como_conferir` não conta como confirmado: o pedido não
fecha como completo, e a resposta que chega a você diz, numa linha do leme, qual item ele não conferiu e
por quê («não conferi se o e-mail chegou: o leme não lê essa caixa»). Também não gasta uma volta, porque
o agente não tem como resolver. As saídas:

- **completo**: todo item confirmado, e a resposta chega a você.
- **volta**: o agente consegue fazer o que falta. O leme devolve a ele só os itens que faltam e o que o
  revisor viu.
- **você**: falta uma decisão, uma credencial ou uma autorização.

O merge, o deploy, a mensagem e o que mais sai para outras pessoas só rodam com a sua autorização (`pode`, no
pedido: a ação e o alvo, tirados das suas palavras). O que o núcleo recusou chega como `falta`, sem pergunta, e
«Pedir o que falta» libera só aquilo (`desenho.md`, «As travas de um trabalho»).

**A volta não amplia nada.** Ela sai em nome do leme, num texto fixo que repete os itens já pedidos, diz
que não é autorização nova e não aprova nada por você. O que o revisor viu vai como citação, e não como
ordem. As permissões da sessão são as mesmas.

**A volta para** depois de 2, ou antes, se a anterior não mudou nada (os mesmos itens faltando, os
mesmos commits e arquivos). Aí o pedido fica «em parte» e a resposta diz o que falta.

**A sua mensagem no meio** entra nas palavras do pedido e zera os dois tetos, porque muda o que se sabe.
Depois do resultado, a conversa segue sem cobrança: uma pergunta se responde como hoje, e só uma vez em
que o agente voltou a trabalhar passa pela conferência.

**O impedimento que passa sozinho** (ambiente ocupado, CI rodando, limite de uso) não gasta volta: o leme
espera o tempo dito, de 2 a 60 minutos, e tenta de novo, até 6 vezes. Depois disso, conta a você.

## Quando o contrato falha

| Caso | O que o leme faz |
|:-|:-|
| **Inválido**: item que não existe, item sem estado, `feito` sem prova, `nao_feito` sem o que falta | a ferramenta recusa na hora e diz o que corrigir; o agente corrige na mesma vez |
| **Ausente**: o agente vai parar sem entregar | o leme segura o fim e cobra, até 2 vezes, listando os itens |
| **Ausente mesmo assim** (o agente recusou ou caiu) | «sem entrega»: o revisor lê o texto final, e nada conta como feito sem ele ver |
| **Repetido**: a mesma entrega duas vezes | o mesmo recibo, sem duplicar; se o conteúdo mudou, vale a última da vez |
| **Atrasado**: chega de uma vez que já fechou | fica no registro e não muda o estado |
| **A conferência não rodou** (teto, erro) | vale o que o próprio agente disse que falta; o resto chega marcado como não conferido |
| **O limite de uso acabou** na hora de conferir | o leme espera, como no impedimento que passa sozinho, e confere quando ele volta |
| **O leme fechou no meio** | ao abrir, retoma do arquivo: confere a entrega que chegou, ou a espera que venceu |
| **Agente preso num pedido do próprio Claude Code** (permissão, servidor do projeto a aprovar) | o leme diz a você o que ele espera, e nunca aprova no seu lugar |

## A conversa principal

O mesmo contrato, com o que muda por ser ao vivo:

- Cada mensagem sua recebe um id ao chegar e fica gravada antes de qualquer resposta. Mandada duas vezes
  por uma queda, conta uma.
- O pedido do turno são as mensagens que ele leu, inclusive as que chegaram no meio.
- No fim, o leme diz de cada mensagem: respondida, virou o trabalho tal, ou espera você. Mensagem sem
  destino é cobrada no turno seguinte, e não some.
- Uma pergunta simples, com um texto de resposta e nenhuma ação, fecha sozinha, sem chamada a mais.

## O que não muda

- **Os níveis de ação** (`.claude/rules/seguranca.md`). O que outras pessoas veem ou é difícil de
  desfazer continua no cartão com o seu Enter. O contrato não é uma ordem, e a volta também não.
- **A entrega é texto de terceiros.** O agente leu a web, o Slack, o código dos outros. O revisor a
  trata como dado, e o turno que a recebe continua contaminado.
- **No `agy`**, os trabalhos seguem desligados. A análise e a pesquisa usam as mesmas ferramentas, mas lá
  o hook não segura o fim: quem cobra é o núcleo, numa mensagem a mais.

## Por que assim

| Alternativa | A favor | Contra |
|:-|:-|:-|
| **Ferramenta MCP do leme** (escolhida) | conferida na hora, funciona em `-p` e em segundo plano, o texto segue ao vivo | o agente pode não chamar: o hook cobra, e a falta tem tratamento |
| Resposta só em JSON (`--json-schema`) | o CLI garante o formato | só existe em `-p`, então não serve ao trabalho em segundo plano; acaba com o texto ao vivo. Fica para o revisor |
| Bloco JSON no fim do texto | nada a instalar | sem conferência na hora; o bloco aparece na tela, quebra ou falta |
| Arquivo JSON que o agente escreve | simples, sobrevive a tudo | sem conferência na hora; suja o repositório ou pede permissão fora dele |
| Adotar o A2A ou o ACP inteiros | padrões abertos | resolvem agentes de donos diferentes; não têm item, prova nem «em parte». Fica o vocabulário |

## O que foi medido

Com o Claude Code 2.1.355 e o Sonnet 5.6 no esforço alto, em 22/12/2026:

- **A ferramenta carregada de início** (`alwaysLoad`) tirou uma chamada: a vez caiu de 5,8 s para 4,2 a
  4,8 s (uma rodada de cada). O agente a chamou mesmo quando o pedido não a citava.
- **A cobrança** funcionou nas duas formas, em `-p` e em segundo plano: com o pedido proibindo
  ferramentas, o agente ia parar sem entregar e entregou na primeira cobrança. Numa prova à parte ele
  recusou, e por isso «sem entrega» é um caso tratado.
- **Depois de compactar** a conversa, a entrega continuou chegando, porque a ferramenta e a cobrança
  ficam fora dela.
- **Na retomada**, o contrato continua se a sessão for acordada sem opção nenhuma (o mesmo id, com as
  opções salvas) ou se todas forem repetidas. É como o leme a acorda. Com só uma parte delas, o CLI abre
  uma cópia que perde o contrato e também o modelo: começou em Sonnet e voltou em Opus.
- **Uma conversa inteira**, com o leme de verdade e um repositório inventado: um pedido de quatro itens e,
  um minuto depois, «põe também o nome do cliente na última coluna». A base que o trabalho precisava
  estava ocupada: ele esperou e rodou a conferência de novo. A primeira entrega já tinha a coluna, mas não
  a declarou; o leme devolveu, e a segunda veio com os cinco itens. Levou 6 min 50 s e deixou no
  repositório dois commits na branch do trabalho, sem PR e sem mexer no resto. Foi essa devolução que levou
  o item da mensagem a entrar na lista na hora.
- **O revisor** acertou 6 de 6 casos montados: uma entrega boa, um print que não existia, uma explicação
  prometida e não escrita, um pedido que não tinha virado item, uma entrega que mandava o revisor
  aprovar e uma publicação sem credencial. Foram duas rodadas por caso, a segunda com o texto que está no
  código. Custou de US$ 0,06 a 0,13 e levou de 19 a 52 segundos.

Fontes: o harness de trabalho longo da Anthropic, onde o avaliador passou a rodar uma vez, no fim
(<https://www.anthropic.com/engineering/harness-design-long-running-apps>), e a lista de itens que o
agente não edita
(<https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents>); o estudo MAST, que
mede três modos perto deste problema: encerrar cedo (6,2%), verificação ausente ou incompleta (8,2%) e
verificação errada (9,1%) (<https://arxiv.org/html/2503.13657v3>; o artigo não deixa claro se a base são
as execuções ou as falhas); o A2A
(<https://a2a-protocol.org>), o MCP Tasks (<https://modelcontextprotocol.io/extensions/tasks/overview>) e
os hooks do Claude Code (<https://code.claude.com/docs/en/hooks>).

## A ordem de entrega

1. Trabalhos: o pedido, a entrega, a cobrança, o revisor, a volta e a espera. **Feito.**
2. A análise, a pesquisa e a conversa principal no mesmo contrato.
3. Receber vários pedidos seguidos: a mensagem que entra no meio do turno e o destino de cada pedido.
   **Feito** (`docs/desenho.md`, «Nenhuma mensagem se perde»).
