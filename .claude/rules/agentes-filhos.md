# Os agentes filhos: um trabalho, um PR, até a main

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
- **Não abre outro agente** para fazer o próprio trabalho. Um subagente só lê, procura e revisa.

## Quando termina

Quem faz o PR faz o merge, sem esperar pelo pai. Nesta ordem:

1. **Revisão cega.** Um subagente que não viu o trabalho (Opus `high`) recebe só o número do PR e o
   commit, lê o diff das partes sensíveis (portões, permissões, o que roda comando, o que grava no
   banco), abre os PNG do PR e devolve o que bloqueia e o que corrigir. O CI corre ao mesmo tempo.
2. **Conserta** o que bloqueia e o que é certo e barato; o revisor confere só o que mudou. Se a segunda
   passada ainda bloqueia, chama o pai.
3. **Traz a `main`** com merge, sem rebase, se ela andou e há conflito. O revisor confere como o
   conflito foi resolvido.
4. **Faz o merge** com `lint`, `test`, `app` e, quando houver, `package-linux` verdes no commit atual:
   `gh pr merge <n> --merge --match-head-commit <sha inteiro>`. Com o sha curto, ele falha. O Windows
   só roda na `main` e não segura.
5. **Limpa** o worktree, a branch local e o que a prova gerou, e manda ao pai uma mensagem: o que
   entrou, o que o operador vai notar, as premissas e o que ficou aberto. Quem remove a sessão é o pai.
