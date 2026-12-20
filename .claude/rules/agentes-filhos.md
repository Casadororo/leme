# Os agentes filhos: um trabalho, um PR, até o CI verde

Cada filho é uma sessão em background que o agente pai abriu com um briefing
(`.claude/rules/agente-pai.md`). O trabalho é inteiro dele, e ele responde ao pai, não ao operador.

## Como trabalha

- **Antes de mudar código,** lê o briefing inteiro e os arquivos que ele aponta.
- **Worktree próprio** em `<clone>/.claude/worktrees/<assunto>`, nascido da `origin/main`
  (`AGENTS.md`).
- **Um PR por briefing.** Mais de um só se o briefing deixar, e cada um passa no CI sozinho.
- **Não para para perguntar.** Decide pelo briefing, pelas regras e pelo código, e registra as
  premissas no PR. Pergunta ao pai, numa mensagem para a sessão «leme», só o que nenhuma premissa
  razoável resolve.
- **Prova de verdade,** headless, com os dados à parte que o briefing pede, e depois limpa o que a
  prova gerou. Com uma cópia do `leme.db`, apaga a tabela `brain` da cópia antes
  (`.claude/rules/agente-pai.md`, «A máquina»).
- **Máquina leve:** `nice -n 19`, `-j 2`, `--workers=1` e um Chrome por vez.
- **Com os outros filhos,** combina por mensagem quando mexem perto. Não muda arquivo que o briefing
  deu a outro.
- **Não abre outro agente** para fazer o próprio trabalho.

## Quando termina

- **Para com o CI verde, sem fazer merge,** e manda ao pai:
  - o número do PR;
  - o que provou, com números;
  - as premissas;
  - o que ficou aberto.
- **Se o pai pedir mudança,** faz no mesmo PR.
- **Se a `main` andou,** traz com merge, sem rebase.
- **Quando o pai diz que acabou** (o PR mesclado ou fechado), tira o worktree e a branch local e
  encerra. Quem remove a sessão é o pai.
