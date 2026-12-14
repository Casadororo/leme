# Dependências: só bibliotecas, poucas e travadas

Uma ferramenta externa comprometida é um comprometimento da máquina inteira. Uma biblioteca
compilada no binário é revisável no diff.

- **Só crates.** Poucas, mantidas, com histórico; antes de acrescentar uma, veja se a biblioteca
  padrão ou uma crate que já está no projeto resolve.
- **Travadas no `Cargo.lock`**, versionado. Todo PR que mexe no `Cargo.lock` diz no corpo o que
  entrou e por quê.
- **Nenhuma ferramenta externa instalada e nenhum serviço:** nada de Postgres, Redis, Docker, banco
  vetorial, servidor MCP de terceiros, pacote global de npm ou pip. O banco é SQLite embutido
  (`rusqlite` com `bundled`).
- **O leme só chama três programas:** `git`, `gh` e `claude`, todos já instalados por quem o usa.
- **No CI, só actions da própria GitHub** (`actions/checkout`). O Rust vem do `rustup` que o runner
  já tem.
