# App desktop: como desenvolver sem ficar lento

O leme tem cara de app desktop: **Electron** com a interface em **React + TypeScript + Vite**, e o
núcleo em **Rust** como um processo filho. É a mesma forma do Claude Desktop, do app do ChatGPT e
Codex, do DeepSeek Harness e do Goose. O Tauri ficou de fora: no Linux ele exige WebKitGTK na máquina
de quem usa, não roda o app de verdade sem tela e nenhuma ferramenta do Chrome se conecta a ele.

## A forma

```
app/                      Electron + interface (um pacote npm)
  main.cjs                processo principal: janela, sobe o núcleo, atualização
  preload.cjs             expõe à interface só mandar e receber as mensagens do protocolo
  src/                    a interface (React + TS), servida pelo Vite
  src/protocol/           tipos gerados a partir do Rust (ts-rs): não edite à mão
  e2e/                    testes do app de verdade (Playwright pelo CDP)
src/                      o núcleo (Rust), o mesmo binário `leme` da linha de comando
```

- **O núcleo faz tudo; o app só mostra.** O processo principal sobe `leme serve` e fala com ele
  pelos tubos, uma mensagem JSON por linha: o stdin leva cada `In`, o stdout traz cada `Out`. Ele é
  o único ponto de contato com o núcleo e repassa as mensagens à interface pelo IPC do Electron; o
  preload expõe só mandar e receber. Ao ligar ou recarregar, a interface pede a conversa de novo ao
  processo principal, que guarda o que o núcleo mandou desde o último `/clear` e o painel. Nada de
  lógica de produto no `main.cjs` nem na interface: o que a TUI (`leme chat`) e o MCP fazem, o app
  pede ao núcleo.
- **Nunca uma porta.** O núcleo não abre socket de rede (o teste `the_core_opens_no_port` confere) e
  não recebe segredo pela linha de comando, que qualquer processo lê em `/proc/<pid>/cmdline`. O
  stdout do núcleo é só do protocolo: aviso e erro vão para o stderr, e os testes de `tests/serve.rs`
  falham com qualquer linha que não seja uma mensagem. Se um dia vários clientes precisarem do mesmo
  núcleo, o caminho é um socket Unix numa pasta 0700 (`$XDG_RUNTIME_DIR`).
- **Os tipos do protocolo nascem no Rust** (`#[derive(TS)]`, ts-rs) e são gerados em
  `app/src/protocol/` pelo `cargo test`. Mudou um tipo de um lado, quebra o build do outro. O CI
  confere que os arquivos gerados estão em dia (`git diff --exit-code app/src/protocol`).
- **`leme serve --demo <pasta>`** sobe o núcleo com dados sintéticos (frentes, fatos, propostas e
  eventos inventados). É com ele que rodam os testes e os prints, sempre iguais.

## Tudo headless: nunca abra janela na tela de quem trabalha

Toda sessão roda o app sem tela. Uma janela aberta no display atrapalha quem está usando a máquina.

- Todo comando que sobe Electron ou Chrome no Linux começa com `env -u DISPLAY -u WAYLAND_DISPLAY`.
- Electron em desenvolvimento e teste:
  - **Linux:** `--ozone-platform=headless --disable-gpu --no-sandbox --remote-debugging-port=<porta>`.
    Sem `--disable-gpu` ele morre com `GPU process isn't usable`; sem `--no-sandbox` o Ubuntu 24.04
    aborta o Electron fora de pacote (`chrome-sandbox`).
  - **Windows:** `--leme-headless --disable-gpu --mute-audio --remote-debugging-port=<porta>`. O
    `main.cjs` abre o `BrowserWindow` com `show: false`, `skipTaskbar: true`, `focusable: false`,
    `paintWhenInitiallyHidden: true` e `webPreferences.offscreen: true` (`setFrameRate(60)`), e nunca
    chama `win.show()`, `win.restore()` nem `win.focus()`, para renderizar a 60 fps, responder ao CDP
    e gerar PNGs sem criar nenhuma janela visível na tela. Todos os processos filhos sobem com
    `windowsHide: true` (Node) e `CREATE_NO_WINDOW` (Rust, `platform::no_window`).
- Chrome: `--headless=new`.
- Janela de verdade só quando o operador pedir (`npm --prefix app run dev:window`).
- Nenhum atalho do sistema registrado em teste: no demo, o `main.cjs` só anota o pedido em
  `<demo>/atalho.txt`, e o `--mostrar` se testa com a segunda instância de verdade (`again` em
  `e2e/app.ts`).

## O ciclo de desenvolvimento

| Comando | O que faz | Tempo medido |
|:-|:-|:-|
| `npm --prefix app run dev` | compila o núcleo, sobe o Vite e o Electron headless com o CDP na 9222 | ~0,5 s depois do build |
| salvar um `.tsx` | o Vite troca o módulo na hora (HMR) | 24–36 ms |
| mudar o núcleo e `cargo build` | o `main.cjs` vê o binário novo, reinicia só o núcleo, a interface recebe a conversa de novo | ~0,7 s |
| `npm --prefix app run test:e2e` | Playwright no app de verdade, headless, com `leme serve --demo` | – |
| `npm --prefix app run pictures` | os prints de cada tela, em PNG, na pasta de `LEME_PICTURES` | – |
| `npm --prefix app run dist` | núcleo em release e pacotes do SO atual em `app/release/` (`.deb` + AppImage no Linux; NSIS + portátil no Windows) | ~1 min |

- **Interface só com o Vite**, sem recompilar Rust: o `npm run dev` troca a tela na hora (HMR). A
  interface fala com o núcleo só pela ponte do preload, então ela roda dentro do Electron; aberta
  num navegador comum, fica em «abrindo».
- **Mudança no `main.cjs`** reinicia o Electron (~0,5 s). Mantenha o `main.cjs` pequeno.

## O que o `main.cjs` precisa ter (descoberto no protótipo)

```js
const win = new BrowserWindow({
  width: 1280, height: 800,
  webPreferences: {
    preload: path.join(__dirname, 'preload.cjs'),
    contextIsolation: true, nodeIntegration: false, sandbox: true,
    backgroundThrottling: false, // headless, os timers ficam lentos (HMR de 30 ms vira 400 ms)
  },
})
win.setContentSize(1280, 800) // headless, a janela nasce 1×1 e o Playwright vê tudo «hidden»
if (devUrl) {
  // o Electron pode subir antes do Vite: tente de novo até ele responder
  win.webContents.on('did-fail-load', () => setTimeout(() => win.loadURL(devUrl), 200))
  win.loadURL(devUrl)
} else {
  win.loadURL('leme://app/index.html') // protocol.handle: só o que está em dist/, nunca file://
}
```

- Em desenvolvimento, o núcleo vem de `target/debug/leme` e o `main.cjs` o reinicia quando o
  binário muda (`fs.watchFile`). No pacote, vem de `process.resourcesPath` (`extraResources`).
- O CDP só abre quando a flag `--remote-debugging-port` é passada, nunca por padrão.
- Interface com CSP, num esquema próprio (`.claude/rules/seguranca.md`), sem `nodeIntegration`, e o preload expõe só o necessário (`contextBridge`).

## A janela sem a barra do sistema

`titleBarStyle: 'hidden'` com `titleBarOverlay`: os botões são do sistema, sobre a barra do leme (`--bar`), e o que cobre
a janela começa abaixo dela. Com `--ozone-platform=headless`, pedir o `titleBarOverlay` derruba o Electron (segfault):
sem tela ele não vai. Os botões só se provam num display virtual (`LEME_TELA`, o `xvfb-run` do CI), e as fotos deles
saem no artefato `janela` do job `app-part (1)`.

## Testar o app de verdade

- **Testes automáticos:** `@playwright/test` liga o app (em desenvolvimento, ou o empacotado com
  `LEME_APP=app/release/linux-unpacked/leme-app` no Linux ou `LEME_APP=app/release/win-unpacked/leme.exe`
  no Windows) com as flags headless, a pasta do demo em `--leme-demo` e uma porta livre, conecta por
  `chromium.connectOverCDP` e usa a página da janela. Medido: conecta em ~30 ms; preencher, clicar e
  receber a resposta do núcleo em ~80 ms.
- **Cenas de uso** (`e2e/cenas.spec.ts`): um núcleo de mentira toca no app o roteiro da página do visual. No CI, cada
  cena vai até o fim sem erro. Com `LEME_PAGINA=<página>` e `LEME_FOTOS=<pasta>`, `-g fotos` compara as imagens peça por
  peça, `-g filme` compara os movimentos quadro a quadro, e `LEME_CENAS`, `LEME_TEMAS` e `LEME_MEDIDAS` escolhem um pedaço.
- **Teste manual de agente** (como o run manual tests): com `npm --prefix app run dev` no ar, o MCP
  `leme-app` do `.mcp.json` (o `chrome-devtools-mcp` com `--browser-url=http://127.0.0.1:9222`)
  enxerga a janela: `list_pages`, `take_snapshot`, `fill`, `click`, `wait_for`, `take_screenshot`.
  Na versão fixada, toda ferramenta de página pede o `pageId`, e o print fora da pasta temporária pede
  `--allow-unrestricted-paths`.
- **Nos testes da ortografia**, os dicionários vêm desta máquina (`e2e/dicionarios.ts`), e não do
  servidor do Google: os arquivos ficam em `~/.cache/leme-dicionarios`, no CI pelo `actions/cache`, e não
  no repositório.
- **No CI:** o job `app` roda os testes headless no `ubuntu-latest`. O job `windows` roda no
  `windows-latest` só na `main`, e o pacote do Windows só na tag: um PR não espera por eles. Se o `--ozone-platform=headless` falhar no Linux, o fallback é `xvfb-run`, só no CI.
- Toda tela nova ganha um caso no `pictures` e um teste e2e do caminho principal.

## Desempenho

- Primeira tela em menos de 1 s no pacote (medido: 114–297 ms).
- Memória parada abaixo de 300 MB de PSS somados (medido: 193 MB num app mínimo).
- Lista longa (conversa, eventos) é virtualizada; nada de biblioteca de UI pesada.
- O trabalho pesado fica no núcleo. A interface não faz busca, ranking nem leitura de arquivo.

## Empacotar e atualizar

- **electron-builder** gera o `.deb` e o AppImage no Linux, e o instalador NSIS + executável
  portátil no Windows (`app/dist.mjs`).
- **AppImage com o runtime estático:** `toolsets: { appimage: "1.0.3" }` (padrão do electron-builder
  27). Sem ele, o AppImage não abre no Ubuntu 24.04 (`libfuse.so.2`). Testado: com o runtime
  estático ele abre e é dirigido pelo CDP sem nada instalado.
- **O que a máquina de quem usa precisa:** nada além do que qualquer Linux desktop já tem (GTK3, NSS,
  X11 ou Wayland) ou Windows 10/11 x64. O `.deb` declara essas dependências e o apt resolve sozinho; o
  Chromium e o núcleo (`leme` / `leme.exe`) vão dentro do pacote. Nada de `-dev`, nada de WebKitGTK.
- **Release:** uma tag `v*` dispara o workflow. No Linux, um trabalho monta o pacote no `ubuntu-22.04`
  (glibc mais antiga, roda em mais distros) e seis partes simultâneas rodam a suíte e2e inteira contra o
  AppImage que vai ser publicado, desempacotado e com o sha256 conferido; `package-linux` junta o
  resultado. Verde, a release sai com `.deb`, AppImage e `latest-linux.yml`, sem esperar o Windows. O
  Windows (`windows-latest`, NSIS + portátil, testado empacotado) acrescenta os arquivos dele à mesma
  release quando e se terminar, o `latest.yml` por último; sem ele, o app no Windows se diz em dia. Um PR
  que mexe no pacote empacota e testa só o Linux, sem publicar.
- **Atualização:** `electron-updater` lendo o GitHub Release, ao abrir e a cada 4 horas, só no pacote
  e nunca no demo. O passo (procurando, disponível, baixando, pronta, erro) se decide em
  `app/update.cjs`, e a janelinha (`Update.tsx`) só o mostra e pede «procure», «baixe» ou «reinicie». A
  chave «Atualizar sozinho» é do núcleo (`auto_update`); desligada, `autoDownload` e
  `autoInstallOnAppQuit` ficam desligados. No demo, com `<demo>/atualizador.json`, um dublê faz o papel
  do atualizador e nunca sai para a rede. No AppImage o leme novo sobe antes de o velho sair: o
  reinício solta a trava de «um leme só» antes, e tira o token do ambiente, que o novo herdaria.
  Quando `gh auth token` devolve um token, ele entra no ambiente, e o núcleo não o herda; com
  `publish.private: false`, o `electron-updater` não o usa e lê o release sem login. O AppImage e o NSIS do Windows atualizam sozinhos; o `.deb` pede a senha (pkexec).
- **O dono e o repositório** que o atualizador consulta vêm do `gh repo view` na hora do build, e não
  de um arquivo: o código não leva o nome do dono (`.claude/rules/fronteira.md`).
- **O perfil do Chromium** fica em `~/.config/leme-app` no Linux e `%APPDATA%\leme-app` no Windows
  (no demo, dentro da pasta do demo): pelo nome do pacote, o Electron o poria na pasta de configuração
  do leme.
- **Ubuntu 24.04:** o AppImage abre com o sandbox do Chromium ligado, sem `--no-sandbox` (medido:
  janela ligada ao núcleo em ~0,6 s); o `.deb` instala o perfil do AppArmor que o Chromium pede.
- macOS fica para quando alguém usar (exige notarização da Apple); no Windows o pacote ainda sai sem
  assinatura Authenticode (`signAndEditExecutable: false`).

## O que não fazer

- Tauri, Electrobun, Wails e Dioxus desktop: todos dependem de WebKitGTK no Linux de quem usa.
- Lógica de produto no processo principal ou na interface.
- Aprovação por chamada vinda do Claude Code. A aprovação que o app mostra é a proposta do núcleo
  (cartão com os botões), nunca o pedido de permissão do CLI repassado à interface: num teste real,
  `--permission-prompts host` não entregou o `can_use_tool` a um host stream-json sem um handshake do
  SDK que não está no `--help`, e o CLI só negou a ferramenta. Os trabalhadores usam `--allowedTools`
  e o portão `PreToolUse`; se um dia a interface precisar aprovar chamada a chamada, esse caminho
  precisa ser verificado antes.
- Janela visível em teste ou numa sessão de agente.
- Biblioteca de componentes, de estado global ou de roteamento sem necessidade medida: um app de uma
  janela vive com React, CSS e um store pequeno.
