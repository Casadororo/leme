// O processo principal do app: a janela e o núcleo (`leme serve`) como processo filho. Nada de
// lógica de produto aqui (.claude/rules/app.md): o que o chat faz, a interface pede ao núcleo.
//
// O núcleo fala só pelos tubos dele, uma mensagem JSON por linha: o stdin leva o que a tela manda
// (`In`) e o stdout traz o que ele responde (`Out`). Sem porta e sem token, só este processo fala com
// ele; a tela fala com este processo pelo IPC do Electron (preload.cjs).
const { app, BrowserWindow, dialog, Menu, Notification, globalShortcut, ipcMain, nativeTheme, net, protocol, session, shell } = require('electron')
const { execFile, spawn } = require('node:child_process')
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')
const readline = require('node:readline')
const { pathToFileURL } = require('node:url')
const updates = require('./update.cjs')

const win32 = process.platform === 'win32'
// O app instalado ignora as variáveis de desenvolvimento, que um terminal passaria sem ninguém pedir: o
// demo dele só abre com `--leme-demo=<pasta>` (os testes do pacote).
const devUrl = app.isPackaged ? undefined : process.env.VITE_DEV_URL
const demo = app.commandLine.getSwitchValue('leme-demo') || (app.isPackaged ? undefined : process.env.LEME_DEMO)
const headless = process.argv.includes('--leme-headless') || (win32 && Boolean(demo))
// O perfil do Chromium (cache, cookies) iria para ~/.config/leme, que é a configuração do leme, pelo
// nome do pacote. Fica em ~/.config/leme-app, e no demo dentro da pasta dele.
app.setPath('userData', demo ? path.join(demo, 'electron') : path.join(app.getPath('appData'), 'leme-app'))
if (win32) app.setAppUserModelId('dev.leme.app')
// A interface vem de um esquema próprio, `leme://app/`, e não de `file://`: ali o `'self'` da CSP
// (vite.config.ts) valeria para qualquer arquivo do disco. `secure` é o que o microfone exige.
protocol.registerSchemesAsPrivileged([{ scheme: 'leme', privileges: { standard: true, secure: true } }])
// Um leme só por perfil: abrir de novo (`leme-app --mostrar`, o atalho do sistema no Wayland) acorda o
// que está aberto (`second-instance`) e sai antes de subir outro núcleo. Fora do pacote e do demo não,
// porque o `npm run dev` divide o perfil com o leme instalado e traria a janela de quem trabalha.
if ((app.isPackaged || demo) && !app.requestSingleInstanceLock()) process.exit(0)
// O núcleo não herda o token que a atualização põe no ambiente.
const coreEnv = { ...process.env }
if (!demo) {
  delete coreEnv.LEME_DEMO
  delete coreEnv.LEME_CASA
}
const coreName = win32 ? 'leme.exe' : 'leme'
const coreBin = app.isPackaged
  ? path.join(process.resourcesPath, coreName)
  : (process.env.LEME_BIN ?? path.join(__dirname, '../target/debug', coreName))
let core = null
let up = false // o núcleo de `core` subiu e não caiu
let quitting = false
let win = null
let framed = false // o sistema não deu os botões: a janela fica com a barra dele
// Sem tela (os testes), pedir os botões derruba o Electron (segfault com o `--ozone-platform=headless`).
const blind = headless || app.commandLine.getSwitchValue('ozone-platform') === 'headless'
// Minimizar, maximizar e fechar são os do sistema, sobre a barra do leme (`--bar` em themes.css): fundo
// transparente e o símbolo na cor do texto (`--fg`). `e2e/janela.spec.ts` confere que as duas batem.
const buttons = () => ({ color: '#00000000', symbolColor: nativeTheme.shouldUseDarkColors ? '#e7e7ea' : '#1a1b1e', height: 40 })

// O que a tela recebe ao ligar ou recarregar: o que o núcleo mandou desde o último `/clear`, sem os
// pedaços de texto (o texto inteiro vem logo atrás, e cerca de 160 pedaços por resposta empurrariam a
// conversa para fora), e a última mensagem de cada tarefa do painel, que é estado ao vivo.
// ponytail: as últimas 5 mil mensagens em memória; uma conversa de dias pede paginar do log.
const BACKLOG = 5000
let backlog = []
const tasks = new Map()
// As configurações que o núcleo mandou por último (o núcleo é quem as guarda, em `app.toml`), e a
// agenda (as ordens agendadas), que também é estado.
let settings = null
let agenda = null
// Os PRs que esperam o operador: estado, como a agenda.
let waiting = null
let prs = null
let offline = null
let welcome = null
// Os pedidos que esperam uma resposta do operador: estado, como a agenda.
let asking = null
// A conversa com o trabalho aberto, inteira a cada mudança: estado, como a agenda.
const talks = new Map()
let rules = null
// O estado do motor de voz: estado, como a agenda.
let voiceStatus = null
// As mensagens da caixa que o núcleo ainda não confirmou (`got`), na ordem. Com ele caído, elas esperam
// o que sobe, que recebe todas de novo e ignora a que já tinha gravado (o `id`). As que sobram quando o
// app fecha ficam no perfil até a próxima abertura.
const unsent = new Map()
const unsentFile = path.join(app.getPath('userData'), 'por-mandar.json')
try {
  for (const i of JSON.parse(fs.readFileSync(unsentFile, 'utf8'))) unsent.set(i.id, i)
} catch {
  // nada ficou por mandar
}
// O núcleo que sobe reenvia a conversa de antes e fecha com a linha de abertura (a nota `rule`): até
// ela, nada é novo. A tela só toca som pelo que chega depois de `live` (`sound.ts`).
let replaying = false
// O que a tela de configurações mostra do app: a versão, a atualização e os idiomas da verificação
// ortográfica, com o estado do dicionário de cada um.
const about = {
  t: 'app',
  version: app.getVersion(),
  update: { step: 'fora' },
  languages: [],
  dictionaries: {},
  shortcut: null,
}

function toScreen(m) {
  if (win && !win.isDestroyed()) win.webContents.send('leme:out', m)
}

function fromCore(line) {
  let o
  try {
    o = JSON.parse(line)
  } catch {
    return console.error(`leme: o núcleo escreveu fora do protocolo: ${line.slice(0, 200)}`)
  }
  if (o.t === 'got') {
    unsent.delete(o.id)
    return toScreen(o)
  }
  if (o.t === 'task') tasks.set(o.task.id, o)
  else if (o.t === 'taskgone') tasks.delete(o.id)
  else if (o.t === 'agenda') agenda = o
  else if (o.t === 'waiting') waiting = o
  else if (o.t === 'prs') prs = o
  else if (o.t === 'offline') offline = o
  else if (o.t === 'welcome') welcome = o
  else if (o.t === 'asking') asking = o
  else if (o.t === 'talk') {
    // Duas podem estar abertas, a da principal e a da ficha. A que mudou por último vai por último.
    talks.delete(o.id)
    talks.set(o.id, o)
  }
  else if (o.t === 'rules') rules = o
  else if (o.t === 'voicestatus') voiceStatus = o
  else if (o.t === 'settings') {
    settings = o
    apply(o.settings)
  } else if (o.t !== 'side' && o.t !== 'partial' && o.t !== 'image' && o.t !== 'memory' && o.t !== 'transcript') {
    // A ficha e a lista da tela de memória são estado da tela aberta, que as pede de novo ao recarregar.
    if (o.t === 'clear') backlog = []
    if (backlog.push(o) > BACKLOG) backlog.shift()
  }
  toScreen(o)
  if (replaying && o.t === 'note' && o.level === 'rule') {
    replaying = false
    toScreen({ t: 'live' })
  }
}

// O tema e a verificação ortográfica, das configurações. O tema do sistema troca o
// `prefers-color-scheme` da página, de onde o CSS tira as cores. Os dicionários (Hunspell) o Chromium
// baixa do servidor do Google na primeira vez e guarda no perfil; enquanto um não baixa, o idioma fica
// sem marcação, e a tela de configurações diz isso.
function apply(s) {
  if (!app.isReady()) return
  remember(s)
  nativeTheme.themeSource = { claro: 'light', escuro: 'dark' }[s.theme] ?? 'system'
  updater?.setAuto(s.auto_update)
  const ses = session.defaultSession
  ses.setSpellCheckerEnabled(s.spellcheck)
  const known = new Set(ses.availableSpellCheckerLanguages)
  // Desligada, a lista vai vazia: qualquer outra religa o corretor.
  ses.setSpellCheckerLanguages(s.spellcheck ? s.languages.filter((l) => known.has(l)) : [])
}

// O Chromium só tenta baixar um dicionário uma vez, e quem perdeu ficaria sem ele até reabrir o leme.
// Então o leme tenta de novo: em 2 s, 4 s, 8 s… até 10 min, e na hora em que a rede volta. A mesma lista
// de idiomas não conta como mudança; esvaziada e devolvida, ele baixa o que falta e relê o resto do disco.
// Um download que começa e nunca termina não avisa nada: passados 10 min em «baixando», começa outro.
let tries = 0
let again
let stuck
function loadDictionaries() {
  clearTimeout(again)
  clearTimeout(stuck)
  again = stuck = undefined
  const ses = session.defaultSession
  const languages = ses.getSpellCheckerLanguages()
  ses.setSpellCheckerLanguages([])
  ses.setSpellCheckerLanguages(languages)
}
function dictionary(l, state) {
  // O que baixa e não se grava (disco cheio, pasta sem permissão) avisa «falhou» e logo «inicializado».
  if (state === 'pronto' && about.dictionaries[l] === 'falhou') return
  if (state === 'baixando') stuck ??= setTimeout(loadDictionaries, 600_000)
  tell({ dictionaries: { ...about.dictionaries, [l]: state } })
  if (state === 'falhou') again ??= setTimeout(loadDictionaries, Math.min(2000 * 2 ** tries++, 600_000))
  // Um idioma que o corretor do Windows já cobre não baixa nada, e pode ficar sem estado.
  else if (session.defaultSession.getSpellCheckerLanguages().every((x) => (about.dictionaries[x] ?? 'pronto') === 'pronto')) {
    clearTimeout(stuck)
    stuck = undefined
    tries = 0
  }
}

// O tema trocou: os símbolos dos botões trocam junto. No demo, o pedido vai para <demo>/botoes.txt.
nativeTheme.on('updated', () => {
  if (framed || !win || win.isDestroyed()) return
  if (demo) fs.appendFileSync(path.join(demo, 'botoes.txt'), `${buttons().symbolColor}\n`)
  if (!blind) win.setTitleBarOverlay(buttons())
})

// Sem os botões do sistema não haveria como fechar: a janela nasce de novo com a barra de sempre.
// `<demo>/sem-botoes` faz o teste passar por aqui.
function needButtons() {
  if (framed || (blind && !(demo && fs.existsSync(path.join(demo, 'sem-botoes'))))) return
  const asked = win
  setTimeout(async () => {
    if (asked !== win || win.isDestroyed()) return
    const there = await win.webContents.executeJavaScript('(navigator.windowControlsOverlay.visible && navigator.windowControlsOverlay.getTitlebarAreaRect().width < innerWidth) || !!document.fullscreenElement').catch(() => false)
    if (there || asked !== win || win.isDestroyed() || win.isFullScreen()) return
    framed = true
    createWindow()
    asked.destroy()
  }, 1000)
}

// A aparência da última vez (o tema claro/escuro e a cor de fundo que a tela mostrou), e a chave «Atualizar
// sozinho», para a primeira procura já valer como a pessoa deixou. A janela nasce nela: o núcleo só manda as configurações depois, e a janela abriria na cor errada até lá.
// A cor de fundo vem da própria tela (`themes.css`), nunca de uma tabela aqui.
const looked = () => path.join(app.getPath('userData'), 'aparencia.json')
let look = {}
function remember(s) {
  if (look.theme !== s.theme || look.auto !== s.auto_update) {
    look.theme = s.theme
    look.auto = s.auto_update
    write()
  }
  clearTimeout(remember.t)
  remember.t = setTimeout(async () => {
    if (!win || win.isDestroyed()) return
    try {
      look.bg = await win.webContents.executeJavaScript('getComputedStyle(document.body).backgroundColor')
      write()
    } catch {
      // sem a cor: a próxima abertura usa a do sistema
    }
  }, 600)
}
const write = () => {
  try {
    fs.writeFileSync(looked(), JSON.stringify(look))
  } catch {
    // sem cache: a janela abre no padrão e troca quando as configurações chegarem
  }
}

function tell(changes) {
  Object.assign(about, changes)
  toScreen(about)
}

const toCore = (i) => core.stdin.write(`${JSON.stringify(i)}\n`)

function startCore() {
  const args = ['serve']
  if (demo) args.push('--demo', demo)
  // Se este processo morrer, o núcleo vê o fim do stdin e termina os cérebros.
  const child = spawn(coreBin, args, { env: coreEnv, stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true })
  core = child
  child.on('error', (e) => console.error(`leme: não subi o núcleo ${coreBin}: ${e.message}`))
  child.stdin.on('error', (e) => console.error(`leme: o núcleo não recebeu a mensagem: ${e.message}`))
  if (child.pid) {
    if (demo) {
      try {
        fs.writeFileSync(path.join(demo, 'core.pid'), `${child.pid}\n`)
      } catch {
        // pasta de demo já removida no encerramento
      }
    }
    // Um núcleo novo manda a conversa desde o começo: a tela esquece a anterior. Nenhuma linha dele
    // chega antes disto, porque o stdout só é lido no próximo giro do loop.
    up = true
    replaying = true
    backlog = []
    tasks.clear()
    agenda = null
    waiting = null
    prs = null
    offline = null
    welcome = null
    asking = null
    talks.clear()
    voiceStatus = null
    settings = null // o «ligado» espera as deste núcleo
    toScreen({ t: 'fresh' })
    for (const i of unsent.values()) toCore(i)
  }
  readline.createInterface({ input: child.stdout }).on('line', (line) => {
    if (core === child) fromCore(line)
  })
  child.on('exit', () => {
    if (demo) {
      // O Windows reaproveita pids: o arquivo não sobrevive ao núcleo (mas não apaga o de um núcleo novo).
      const f = path.join(demo, 'core.pid')
      try {
        if (fs.readFileSync(f, 'utf8').trim() === String(child.pid)) fs.rmSync(f, { force: true })
      } catch {
        // já apagado
      }
    }
    if (core !== child) return
    up = false
    if (quitting) return
    toScreen({ t: 'down' })
    setTimeout(startCore, 500) // caiu sozinho: sobe de novo
  })
}

// Em desenvolvimento, o `cargo build` troca o binário: o núcleo reinicia e a tela recebe a conversa
// de novo, do núcleo novo.
function restartCore() {
  const old = core
  core = null
  up = false
  toScreen({ t: 'down' })
  if (!old?.pid || old.exitCode !== null || old.signalCode) return startCore()
  old.once('exit', startCore)
  old.stdin.end()
}

// Um link da resposta abre no navegador do sistema, nunca na janela, e só http, https e mailto. No
// demo, só se anota em <demo>/links-abertos.txt: os testes conferem sem abrir nada na tela.
function openOutside(url) {
  let u
  try {
    u = new URL(url)
  } catch {
    return
  }
  if (!['http:', 'https:', 'mailto:'].includes(u.protocol)) return
  if (demo) fs.appendFileSync(path.join(demo, 'links-abertos.txt'), `${u.href}\n`)
  else shell.openExternal(u.href)
}

// A notificação do sistema que a tela pede (`notify.ts`): uma à vista por grupo, que a seguinte do
// grupo substitui («3 terminaram»), sem som do sistema (o som é o do leme, nas configurações). O
// clique traz a janela para a frente e leva a tela ao alvo. Cada uma fica guardada até a próxima do
// grupo: solta, o coletor de lixo a levaria, e o clique com ela. No demo nenhuma sai na área de
// trabalho: o pedido vai para <demo>/notificacoes.txt, e <demo>/clicar-notificacao clica na última,
// para os testes.
const notices = new Map()
let lastNotice = null
// Os servidores de notificação do Linux leem o texto como marcação (<b>, &amp;): no Linux o texto vai escapado.
const plain = (s) => (win32 ? s : s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'))
// O operador voltou à janela ou agiu: o que o chamava já foi visto e sai da área de notificações do sistema.
function seen() {
  for (const note of notices.values()) note.close()
  notices.clear()
}
function notify(n) {
  if (n === null) return seen()
  if (!['precisa', 'terminou'].includes(n?.group) || typeof n.title !== 'string' || typeof n.body !== 'string') return
  if (!demo && !Notification.isSupported()) return
  notices.get(n.group)?.close()
  const note = demo
    ? Object.assign(new EventEmitter(), { close: () => fs.appendFileSync(path.join(demo, 'notificacoes-fechadas.txt'), `${n.group}\n`) })
    : new Notification({ title: n.title.slice(0, 200), body: plain(n.body.slice(0, 400)), silent: true })
  note.on('click', () => {
    show()
    toScreen({ t: 'goto', to: n.to })
  })
  notices.set(n.group, note)
  lastNotice = note
  if (demo) fs.appendFileSync(path.join(demo, 'notificacoes.txt'), `${JSON.stringify(n)}\n`)
  else note.show()
}
if (demo) {
  const trigger = path.join(demo, 'clicar-notificacao')
  let seen = ''
  const check = () => {
    try {
      const now = fs.readFileSync(trigger, 'utf8')
      if (now && now !== seen) {
        seen = now
        lastNotice?.emit('click')
      }
    } catch {
      // ainda não pediu o clique
    }
  }
  try {
    fs.watch(demo, (_ev, name) => (!name || name === 'clicar-notificacao') && check()).unref()
  } catch {
    // fallback no intervalo abaixo
  }
  setInterval(check, 50).unref()
}

// O botão direito: na palavra errada, as sugestões do dicionário e «adicionar ao dicionário»; na
// caixa de mensagem, desfazer, recortar, copiar, colar e selecionar tudo; num texto selecionado,
// copiar. No demo, o menu não abre: o que ele teria vai para <demo>/menu.txt, para os testes.
function contextMenu(_e, p) {
  const wc = win.webContents
  const items = []
  const sep = { type: 'separator' }
  if (p.misspelledWord) {
    for (const w of p.dictionarySuggestions.slice(0, 6)) items.push({ label: w, click: () => wc.replaceMisspelling(w) })
    if (!p.dictionarySuggestions.length) items.push({ label: 'sem sugestões', enabled: false })
    items.push({ label: 'Adicionar ao dicionário', click: () => wc.session.addWordToSpellCheckerDictionary(p.misspelledWord) }, sep)
  }
  const f = p.editFlags
  if (p.isEditable) {
    items.push(
      { role: 'undo', label: 'Desfazer', enabled: f.canUndo },
      { role: 'redo', label: 'Refazer', enabled: f.canRedo },
      sep,
      { role: 'cut', label: 'Recortar', enabled: f.canCut },
      { role: 'copy', label: 'Copiar', enabled: f.canCopy },
      { role: 'paste', label: 'Colar', enabled: f.canPaste },
      sep,
      { role: 'selectAll', label: 'Selecionar tudo' },
    )
  } else if (p.selectionText.trim()) items.push({ role: 'copy', label: 'Copiar' })
  if (!items.length) return
  if (demo) {
    const line = { word: p.misspelledWord, items: items.map((i) => i.label ?? '—') }
    return fs.appendFileSync(path.join(demo, 'menu.txt'), `${JSON.stringify(line)}\n`)
  }
  if (headless) return
  Menu.buildFromTemplate(items).popup({ window: win })
}

// O `leme://app/` só serve o que está em `dist/`.
function serveScreen(req) {
  const { host, pathname } = new URL(req.url)
  const dist = path.join(__dirname, 'dist')
  const file = path.resolve(dist, `.${decodeURIComponent(pathname)}`)
  if (host !== 'app' || !file.startsWith(dist + path.sep)) return new Response(null, { status: 404 })
  return net.fetch(pathToFileURL(file).href)
}

function createWindow() {
  try {
    look = JSON.parse(fs.readFileSync(looked(), 'utf8'))
  } catch {
    look = {}
  }
  if (!settings) nativeTheme.themeSource = { claro: 'light', escuro: 'dark' }[look.theme] ?? 'system'
  win = new BrowserWindow({
    width: 1280,
    height: 800,
    title: 'leme',
    icon: path.join(__dirname, 'icon.png'),
    ...(look.bg && { backgroundColor: look.bg }),
    show: false, // só aparece depois da primeira pintura, já nas cores de quem usa
    ...(!framed && { titleBarStyle: 'hidden', ...(!blind && { titleBarOverlay: buttons() }) }),
    ...(headless && { skipTaskbar: true, focusable: false, paintWhenInitiallyHidden: true }),
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      ...(headless && win32 && { offscreen: true }),
      backgroundThrottling: false, // headless, os timers ficam lentos (HMR de 30 ms vira 400 ms)
    },
  })
  if (headless && win32) win.webContents.setFrameRate(60)
  if (!headless) {
    // A janela só aparece depois da primeira pintura, já nas cores de quem usa. Uma página que não carrega
    // ou nunca pinta não pode deixar o operador sem janela: aparece assim mesmo em 3 s ou se a carga falha.
    const appear = () => win && !win.isDestroyed() && !win.isVisible() && win.show()
    win.once('ready-to-show', appear)
    win.webContents.on('did-fail-load', appear)
    setTimeout(appear, 3000)
  }
  win.webContents.once('did-finish-load', () => settings && remember(settings.settings))
  win.webContents.once('did-finish-load', needButtons)
  win.setContentSize(1280, 800) // headless, a janela nasce 1×1 e o Playwright vê tudo «hidden»
  // No demo, a moldura da janela e a presença do menu se anotam em <demo>/janela.txt, para os testes.
  if (demo) {
    const frame = win.getBounds().height - win.getContentBounds().height
    fs.writeFileSync(path.join(demo, 'janela.txt'), `${JSON.stringify({ frame, menu: Menu.getApplicationMenu() !== null, framed })}\n`)
  }
  win.webContents.on('context-menu', contextMenu)
  // Com `backgroundThrottling` desligado a página nunca se vê escondida (`document.hidden` fica falso):
  // quem sabe que a janela sumiu é este processo, e o CSS para o giro por `data-hidden`. A página
  // recarregada nasce sem ele, então o último estado se guarda e se repete a cada carga.
  let gone = false
  const tell = () => win.webContents.executeJavaScript(`document.documentElement.toggleAttribute('data-hidden', ${gone})`).catch(() => {})
  const away = (on) => () => {
    gone = on
    tell()
  }
  for (const e of ['minimize', 'hide']) win.on(e, away(true))
  // Em tela cheia, o Windows reabre a janela minimizada com `enter-full-screen`, sem `restore`.
  for (const e of ['restore', 'show', 'enter-full-screen']) win.on(e, away(false))
  win.webContents.on('did-finish-load', tell)
  // O demo (os testes, os prints) não toca som na máquina de quem trabalha.
  if (demo) win.webContents.setAudioMuted(true)
  // A janela nunca sai da interface: nem janela nova, nem navegação. Só o clique num link (que pede uma
  // janela nova) abre um endereço no navegador; uma página que tenta navegar sozinha não abre nada.
  win.webContents.setWindowOpenHandler(({ url }) => {
    openOutside(url)
    return { action: 'deny' }
  })
  // Recarregar (Ctrl+R) também é uma navegação, e só ela passa: é para o endereço em que a página já está.
  win.webContents.on('will-navigate', (e) => e.url !== win.webContents.getURL() && e.preventDefault())
  if (devUrl) {
    // o Electron pode subir antes do Vite: tente de novo até ele responder
    win.webContents.on('did-fail-load', () => setTimeout(() => win.loadURL(devUrl), 200))
    win.loadURL(devUrl)
  } else {
    win.loadURL('leme://app/index.html')
  }
}

// Traz a janela para a frente, e a tela põe o cursor na caixa de mensagem (`show` em App.tsx).
function show() {
  if (!win || win.isDestroyed()) return
  if (!headless) {
    if (win.isMinimized()) win.restore()
    win.show()
    win.focus()
  }
  toScreen({ t: 'show' })
}

// O atalho do sistema que traz o leme. No X11 e no Windows, o globalShortcut do Electron ouve a tecla
// com a janela fora de foco. No Wayland, não: o sistema não deixa um programa ouvir o teclado, e o
// portal GlobalShortcuts não existe no GNOME 46; quem liga a tecla é o próprio sistema, a um atalho
// que roda `leme-app --mostrar`, e a configuração diz como. No demo nada se registra na área de
// trabalho: o pedido se anota em <demo>/atalho.txt, para os testes. Fora do pacote também não, como
// a atualização.
const KEYS = 'Control+Alt+Space'
function shortcut() {
  const fallback = win32 ? 'leme.exe' : 'leme-app'
  const exe = demo || !app.isPackaged ? fallback : (process.env.APPIMAGE ?? process.execPath)
  let state
  if (!win32 && process.env.XDG_SESSION_TYPE === 'wayland') state = 'wayland'
  else if (demo) {
    fs.appendFileSync(path.join(demo, 'atalho.txt'), `${KEYS}\n`)
    state = 'ligado'
  } else if (!app.isPackaged) state = 'dev'
  else state = globalShortcut.register(KEYS, show) ? 'ligado' : 'ocupado'
  const quoted = /\s/.test(exe) ? (win32 ? `"${exe}"` : `'${exe}'`) : exe
  about.shortcut = { keys: 'Ctrl+Alt+Espaço', state, command: `${quoted} --mostrar` }
}

// A atualização lê o GitHub Release (.claude/rules/app.md, `update.cjs`), sem precisar do `gh`: quando ele dá um
// token, o token vai no ambiente, mas com `publish.private: false` o atualizador não o usa. Com «Atualizar sozinho», a
// versão nova baixa e entra quando o app fecha (o AppImage se troca sozinho; o .deb pede a senha; no Windows, o
// instalador NSIS). Só no pacote; no demo, só o dublê.
let updater = null
const askToken = () =>
  new Promise((done) =>
    execFile('gh', ['auth', 'token'], { windowsHide: true }, (err, out) => {
      if (!err && out.trim()) process.env.GH_TOKEN = out.trim()
      else delete process.env.GH_TOKEN
      done()
    }),
  )
// O leme que o atualizador sobe herda este ambiente: o token do `gh` não vai junto.
function dropToken() {
  if (coreEnv.GH_TOKEN) process.env.GH_TOKEN = coreEnv.GH_TOKEN
  else delete process.env.GH_TOKEN
}
function startUpdates() {
  const double = demo && fs.existsSync(path.join(demo, 'atualizador.json'))
  if (!double && (demo || !app.isPackaged)) return
  updater = updates({
    engine: double ? updates.fake(demo) : require('electron-updater').autoUpdater,
    auto: settings ? settings.settings.auto_update : look.auto !== false,
    tell: (update) => tell({ update }),
    prepare: double ? async () => {} : askToken,
    ready: (version) => double || new Notification({ title: `leme ${version} baixado`, body: 'Entra quando você fechar o leme.' }).show(),
    beforeInstall: () => {
      dropToken()
      keepUnsent()
      // No AppImage o leme novo sobe antes de este sair: com a trava presa, ele acordaria este e sairia.
      app.releaseSingleInstanceLock()
    },
    installFailed: () => app.requestSingleInstanceLock(),
  })
  updater.check()
  setInterval(updater.check, 4 * 3600_000)
}

// «Escolher outra», no primeiro uso: a escolha de pasta é a do sistema, e o caminho vai ao núcleo, que confere.
// No demo, nenhuma janela abre: a pasta já vem pronta.
async function pick() {
  const { filePaths } = demo
    ? { filePaths: [path.join(demo, 'casa/acme/atendimento')] }
    : await dialog.showOpenDialog(win, { properties: ['openDirectory'] })
  if (filePaths[0] && up) toCore({ t: 'pick', folder: filePaths[0] })
}

// Só a janela do leme fala com o núcleo. Ao ligar ou recarregar, a tela pede a conversa de novo.
const fromWindow = (e) => e.sender === win?.webContents
ipcMain.on('leme:hello', (e) => {
  if (!fromWindow(e) || !up) return
  toScreen({ t: 'fresh' })
  for (const o of [settings, voiceStatus, about, ...backlog, ...tasks.values(), agenda, waiting, prs, offline, welcome, asking, ...talks.values(), rules]) if (o) toScreen(o)
  if (!replaying) toScreen({ t: 'live' })
})
ipcMain.on('leme:in', (e, i) => {
  if (!fromWindow(e)) return
  if (i.t === 'pick') return pick()
  if (i.t === 'line' && i.id) unsent.set(i.id, i)
  if (['line', 'decide', 'answer'].includes(i.t)) seen()
  if (up) toCore(i)
})
ipcMain.on('leme:notify', (e, n) => fromWindow(e) && notify(n))
// A tela só diz o que fazer: nenhum endereço, caminho ou versão vem dela.
ipcMain.on('leme:update', (e, act) => fromWindow(e) && ['check', 'download', 'install'].includes(act) && updater?.[act]())
ipcMain.on('leme:online', (e) => {
  if (!fromWindow(e) || (!again && !stuck)) return
  tries = 0
  loadDictionaries()
})
// Nenhum menu nativo na janela. As teclas que vinham dele (o zoom, a tela cheia, recarregar e fechar)
// a interface refaz (`main.tsx`): copiar, colar, desfazer e selecionar tudo o Chromium faz sozinho.
Menu.setApplicationMenu(null)
startCore()
if (!app.isPackaged) fs.watchFile(coreBin, { interval: 200 }, restartCore)
app.whenReady().then(() => {
  protocol.handle('leme', serveScreen)
  const ses = session.defaultSession
  // Libera só o microfone, e só para a janela do leme, no pedido e na consulta (sem o segundo, o Electron
  // responde «liberado» a toda consulta). A câmera chega com o mesmo nome (`media`), e quem a separa é o tipo.
  const onlyMic = (wc, permission, kind) => wc === win?.webContents && permission === 'media' && kind === 'audio'
  // A tela cheia (F11) só se pede.
  ses.setPermissionRequestHandler((wc, permission, callback, d) => {
    callback((wc === win?.webContents && permission === 'fullscreen') || onlyMic(wc, permission, d.mediaTypes?.join()))
  })
  ses.setPermissionCheckHandler((wc, permission, _origin, d) => onlyMic(wc, permission, d.mediaType))
  ses.on('spellcheck-dictionary-download-begin', (_e, l) => dictionary(l, 'baixando'))
  ses.on('spellcheck-dictionary-download-failure', (_e, l) => dictionary(l, 'falhou'))
  ses.on('spellcheck-dictionary-initialized', (_e, l) => dictionary(l, 'pronto'))
  // Só no demo: os testes servem os dicionários desta máquina (e2e/dicionarios.ts).
  if (demo && process.env.LEME_DEMO_DICIONARIOS) ses.setSpellCheckerDictionaryDownloadURL(process.env.LEME_DEMO_DICIONARIOS)
  about.languages = ses.availableSpellCheckerLanguages
  if (settings) apply(settings.settings)
  shortcut()
  createWindow()
  app.on('second-instance', show)
  startUpdates()
})
app.on('window-all-closed', () => app.quit())
function keepUnsent() {
  if (unsent.size) fs.writeFileSync(unsentFile, JSON.stringify([...unsent.values()]), { mode: 0o600 })
  else fs.rmSync(unsentFile, { force: true })
}
app.on('will-quit', () => {
  quitting = true
  core?.stdin.end()
  dropToken() // a instalação ao fechar também roda o leme novo
  keepUnsent()
})
