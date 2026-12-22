# leme

O leme é um chat só que lembra do seu trabalho e põe agentes do Claude Code para trabalhar. Um
núcleo em Rust dirige o binário oficial do Claude Code sem modificá-lo, guarda a memória num SQLite
local e age por trabalhadores estreitos. Antes de mexer, leia:

- `docs/desenho.md`: a arquitetura, a memória, o roteador, os níveis de ação e o modelo de dados.
- `docs/plano.md`: as fases, o que cada uma entrega e os portões entre elas.
- `diretrizes/`: como o leme trabalha (a fonte da persona e das rotinas).
- `.claude/rules/`: as regras que valem para todo PR (incluídas também em `.agents/rules/` para o
  Antigravity).

## Trabalhe num worktree, nunca na pasta principal

Várias sessões mexem neste repositório ao mesmo tempo. A pasta principal (o clone) é de quem
trabalha nela à mão: nenhuma sessão troca de branch nela nem deixa mudança nela.

- **Toda tarefa começa num worktree próprio**, a partir da `origin/main` atualizada:

  ```sh
  git -C <clone> fetch origin main
  git -C <clone> worktree add -b <tipo>/<assunto> <clone>/.claude/worktrees/<assunto> origin/main
  ```

  O clone ignora `.claude/worktrees/` pelo `.git/info/exclude` (confira com
  `git check-ignore -q .claude/worktrees/x`; se faltar, acrescente lá, nunca no `.gitignore`).
  Vale também para a sessão em background, para a revisão e para o checkout descartável: nunca numa
  pasta temporária (`/tmp`, `$CLAUDE_JOB_DIR/tmp`), que some com o job e fica fora do repositório.
- **Uma branch nasce da `origin/main`**, ou da branch do PR de que ela depende de fato, nunca do
  `HEAD` de uma pasta. Antes do PR, `git log <base>..HEAD` mostra só os seus commits.
- **O que não é seu fica como está.** Antes de `checkout`, `stash`, `reset` ou `clean`, confira
  `git status` e `git worktree list`; mudança de outra sessão não se guarda, não se descarta e não
  entra no seu commit.
- **Terminada a tarefa** (o PR mesclado ou fechado), tire o worktree: `git worktree remove <pasta>`.

## Antes do PR

```sh
cargo fmt --manifest-path <wt>/Cargo.toml --check
cargo clippy --manifest-path <wt>/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path <wt>/Cargo.toml --locked
```

Quando o PR mexe em `app/` (`.claude/rules/app.md`), também:

```sh
npm --prefix <wt>/app ci --ignore-scripts
npm --prefix <wt>/app run typecheck
env -u DISPLAY -u WAYLAND_DISPLAY npm --prefix <wt>/app run test:e2e
```

- O CI roda esses passos (os do app, a partir do PR que cria o `app/`). Verde no commit atual é o
  único verde que vale.
- O PR se abre com `gh pr create`. O corpo diz o que muda para quem usa, por quê e como testar; uma
  tela que mudou vai em PNG (`.claude/rules/prints.md`). Se o código mudar depois, título e corpo
  são atualizados.
- **Faz merge o dono do repositório ou o agente que fez o PR,** depois da revisão cega e com o CI verde
  no commit atual (`.claude/rules/agentes-filhos.md`, «Quando termina»).
- Commits em conventional commits, em inglês. Texto para pessoas (PR, docs, mensagens do leme) em
  português.
- Teste só quando prova comportamento, e o caso tem de aparecer executado no log. Mudança no ranking
  da memória roda a avaliação (`recall@5` nas perguntas de `docs/plano.md`, fase 1) e o PR traz o
  antes e o depois.

## Comandos que não param a sessão pedindo aprovação

As sessões rodam em modo automático (auto mode / sandbox). Um comando que apaga com glob, ou que
começa com `cd` e encadeia outros passos, cai no portão de aprovação e trava a sessão.

- **Caminho absoluto, nunca `cd` no começo de um comando composto**: `git -C <wt> …`,
  `cargo test --manifest-path <wt>/Cargo.toml`.
- **Arquivo se edita com a ferramenta de edição** (Edit / Write), ou um script que reescreve o
  arquivo, nunca `sed -i`.
- **Nunca abra janela na tela de quem trabalha.** O app e o Chrome rodam headless
  (`env -u DISPLAY -u WAYLAND_DISPLAY`, `--ozone-platform=headless`, `--headless=new`); janela de
  verdade só quando o operador pedir.
- **Nunca limpe uma pasta de saída antes de gerar de novo** (`rm -f <pasta>/*`): gere numa pasta
  nova para comparar.
- **Um passo destrutivo de verdade** (`git worktree remove`, `git reset`, apagar um arquivo que não
  é saída sua) vai sozinho num comando.

## Regras

Fonte única, sem duplicar texto nem usar symlink (funciona igual no Linux e no Windows):

- **Raiz:** `AGENTS.md` é a fonte única (lida nativamente por Antigravity e outros agentes
  compatíveis com o padrão `AGENTS.md`); `CLAUDE.md` só importa `@AGENTS.md` para o Claude Code.
- **Regras modulares:** o texto canônico fica em `.claude/rules/*.md` (Markdown puro, sem
  frontmatter, lido direto pelo Claude Code e pelo `context::rules` do próprio leme). Cada arquivo
  em `.agents/rules/*.md` declara o `trigger` do Antigravity e inclui o arquivo correspondente via
  `@[...](../../.claude/rules/...)`. Ao acrescentar uma regra nova, crie o texto em `.claude/rules/`
  e o ponteiro correspondente em `.agents/rules/`.

| Arquivo | Do que trata |
|:-|:-|
| `.claude/rules/fronteira.md` | o que nunca entra no repositório: nada da org, nenhum dado |
| `.claude/rules/dependencias.md` | só bibliotecas, poucas e travadas; nenhuma ferramenta externa |
| `.claude/rules/decisoes.md` | pesquisa na web, alternativas com prós/contras, fontes confiáveis e prova antes de decidir |
| `.claude/rules/seguranca.md` | o CLI oficial sem modificar, os níveis de ação no código, o Slack |
| `.claude/rules/prints.md` | tela se mostra em PNG real |
| `.claude/rules/app.md` | o app desktop: Electron + React/TS, núcleo Rust como processo filho, tudo headless, testes e release |
| `.claude/rules/agente-pai.md` | a sessão que observa: abre um filho por trabalho, acompanha, entrega |
| `.claude/rules/agentes-filhos.md` | os filhos: um briefing, um worktree, um PR levado até o merge, sem perguntar |
