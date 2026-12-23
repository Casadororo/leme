# Dependências: só bibliotecas, poucas e travadas

Uma ferramenta externa comprometida é um comprometimento da máquina inteira. Uma biblioteca
compilada no binário é revisável no diff.

- **No núcleo, só crates.** Poucas, mantidas, com histórico; antes de acrescentar uma, veja se a
  biblioteca padrão ou uma crate que já está no projeto resolve.
- **No app, só pacotes npm locais em `app/`**, com versão exata (sem `^`) e o `package-lock.json`
  versionado. A lista é curta: `electron`, `electron-builder`, `electron-updater`, `vite`,
  `@vitejs/plugin-react`, `react`, `react-dom`, `typescript`, `@playwright/test`. Fora dela, só com o
  motivo no PR e depois de ver se a plataforma (CSS, DOM, Node) já resolve.
- **`npm ci --ignore-scripts`**, sempre: nenhum script de instalação de pacote roda. O Electron baixa
  o binário dele na primeira execução, sem precisar de script.
- **Travado é travado:** todo PR que mexe no `Cargo.lock` ou no `package-lock.json` diz no corpo o que
  entrou e por quê.
- **Aviso de segurança num pacote que outro traz:** primeiro a versão nova de quem o traz; sem ela, a
  versão corrigida nos `overrides` do `app/package.json`, exata, até quem o traz se atualizar. O workflow
  `audit` roda o `npm audit` uma vez por dia e no PR que muda os pacotes do app: nenhum aviso no que vai
  no app, nenhum alto nas ferramentas de build.
- **Nenhuma ferramenta externa instalada e nenhum serviço:** nada de Postgres, Redis, Docker, banco
  vetorial, servidor MCP de terceiros como dependência do leme, pacote global de npm ou pip. O banco
  é SQLite embutido (`rusqlite` com `bundled`). O `chrome-devtools-mcp` do `.mcp.json` é ferramenta de
  desenvolvimento, com versão fixada, e não vai no pacote.
- **O leme só chama três programas:** `git`, `gh` e `claude`, todos já instalados por quem o usa. O
  app sobe só o próprio núcleo (`leme`), que vai dentro do pacote. A exceção são os comandos de
  conferência que o próprio operador lista no `config.toml` (`[[verificar]]`): o leme não traz
  nenhum.
  A outra exceção é o motor de voz offline, que o operador baixa quando clica em «Baixar e
  instalar» no cartão (o que o microfone, o «Ouvir» e as configurações abrem sem o motor) ou roda
  `leme voz baixar`: o núcleo chama `curl` e `tar` só para isso, cada arquivo tem o SHA-256 e o
  tamanho fixados no código, e o hash é conferido antes de extrair e de carregar; diferente, o arquivo
  é apagado e nada é instalado. Fechar o app para o download.
- **No CI, só actions da própria GitHub** (`actions/checkout`), fixadas pelo commit, com a versão no
  comentário, e o checkout com `persist-credentials: false`. O Rust vem do `rustup` e o Node do
  que o runner já tem.
