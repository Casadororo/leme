// O processo principal do app: a janela e o núcleo (`leme serve`) como processo filho. Nada de
// lógica de produto aqui (.claude/rules/app.md): o que o chat faz, a interface pede ao núcleo.
//
// O núcleo fala só pelos tubos dele, uma mensagem JSON por linha: o stdin leva o que a tela manda
// (`In`) e o stdout traz o que ele responde (`Out`). Sem porta e sem token, só este processo fala com
// ele; a tela fala com este processo pelo IPC do Electron (preload.cjs).
const { app, BrowserWindow, ipcMain, shell } = require('electron')
const { execFile, spawn } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const readline = require('node:readline')

const devUrl = process.env.VITE_DEV_URL
const demo = process.env.LEME_DEMO
// O perfil do Chromium (cache, cookies) iria para ~/.config/leme, que é a configuração do leme, pelo
// nome do pacote. Fica em ~/.config/leme-app, e no demo dentro da pasta dele.
app.setPath('userData', demo ? path.join(demo, 'electron') : path.join(app.getPath('appData'), 'leme-app'))
// O núcleo não herda o token que a atualização põe no ambiente.
const coreEnv = { ...process.env }
const coreBin = app.isPackaged
  ? path.join(process.resourcesPath, 'leme')
  : (process.env.LEME_BIN ?? path.join(__dirname, '../target/debug/leme'))
let core = null
let up = false // o núcleo de `core` subiu e não caiu
let quitting = false
let win = null

// O que a tela recebe ao ligar ou recarregar: o que o núcleo mandou desde o último `/clear`, sem os
// pedaços de texto (o texto inteiro vem logo atrás, e cerca de 160 pedaços por resposta empurrariam a
// conversa para fora), e a última mensagem de cada tarefa do painel, que é estado ao vivo.
// ponytail: as últimas 5 mil mensagens em memória; uma conversa de dias pede paginar do log.
const BACKLOG = 5000
let backlog = []
const tasks = new Map()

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
  if (o.t === 'task') tasks.set(o.task.id, o)
  else if (o.t === 'taskgone') tasks.delete(o.id)
  else if (o.t !== 'partial') {
    if (o.t === 'clear') backlog = []
    if (backlog.push(o) > BACKLOG) backlog.shift()
  }
  toScreen(o)
}

function startCore() {
  const args = ['serve']
  if (demo) args.push('--demo', demo)
  // Se este processo morrer, o núcleo vê o fim do stdin e termina os cérebros.
  const child = spawn(coreBin, args, { env: coreEnv, stdio: ['pipe', 'pipe', 'inherit'] })
  core = child
  child.on('error', (e) => console.error(`leme: não subi o núcleo ${coreBin}: ${e.message}`))
  child.stdin.on('error', (e) => console.error(`leme: o núcleo não recebeu a mensagem: ${e.message}`))
  if (child.pid) {
    // Um núcleo novo manda a conversa desde o começo: a tela esquece a anterior. Nenhuma linha dele
    // chega antes disto, porque o stdout só é lido no próximo giro do loop.
    up = true
    backlog = []
    tasks.clear()
    toScreen({ t: 'fresh' })
  }
  readline.createInterface({ input: child.stdout }).on('line', (line) => {
    if (core === child) fromCore(line)
  })
  child.on('exit', () => {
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

function createWindow() {
  win = new BrowserWindow({
    width: 1280,
    height: 800,
    title: 'leme',
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      backgroundThrottling: false, // headless, os timers ficam lentos (HMR de 30 ms vira 400 ms)
    },
  })
  win.setContentSize(1280, 800) // headless, a janela nasce 1×1 e o Playwright vê tudo «hidden»
  // A janela nunca sai da interface: nem janela nova, nem navegação.
  win.webContents.setWindowOpenHandler(({ url }) => {
    openOutside(url)
    return { action: 'deny' }
  })
  win.webContents.on('will-navigate', (e) => {
    e.preventDefault()
    openOutside(e.url)
  })
  if (devUrl) {
    // o Electron pode subir antes do Vite: tente de novo até ele responder
    win.webContents.on('did-fail-load', () => setTimeout(() => win.loadURL(devUrl), 200))
    win.loadURL(devUrl)
  } else {
    win.loadFile(path.join(__dirname, 'dist/index.html'))
  }
}

// A atualização lê o GitHub Release (.claude/rules/app.md). O repositório é privado: o token é o do
// `gh auth token`, pedido a cada vez. Baixada, a versão nova entra quando o app fecha (o AppImage se
// troca sozinho; o .deb pede a senha). Só no pacote, e nunca no demo.
function update() {
  execFile('gh', ['auth', 'token'], (err, out) => {
    if (err) return console.error(`leme: sem atualização, o gh não deu o token: ${err.message}`)
    process.env.GH_TOKEN = out.trim()
    require('electron-updater')
      .autoUpdater.checkForUpdatesAndNotify({ title: 'leme {version} baixado', body: 'Entra quando você fechar o leme.' })
      .catch((e) => console.error(`leme: a atualização falhou: ${e.message}`))
  })
}

// Só a janela do leme fala com o núcleo. Ao ligar ou recarregar, a tela pede a conversa de novo.
const fromWindow = (e) => e.sender === win?.webContents
ipcMain.on('leme:hello', (e) => {
  if (!fromWindow(e) || !up) return
  toScreen({ t: 'fresh' })
  for (const o of [...backlog, ...tasks.values()]) toScreen(o)
})
ipcMain.on('leme:in', (e, i) => {
  if (fromWindow(e) && up) core.stdin.write(`${JSON.stringify(i)}\n`)
})
startCore()
if (!app.isPackaged) fs.watchFile(coreBin, { interval: 200 }, restartCore)
app.whenReady().then(() => {
  createWindow()
  if (app.isPackaged && !demo) {
    update()
    setInterval(update, 4 * 3600_000)
  }
})
app.on('window-all-closed', () => app.quit())
app.on('will-quit', () => {
  quitting = true
  core?.stdin.end()
})
