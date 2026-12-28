// A atualização do app (.claude/rules/app.md): o que o `electron-updater` faz e o passo que a janelinha mostra dele.
// A tela só pede «procure», «baixe» e «reinicie»; o passo se decide aqui e não volta atrás: a procura de fundo não
// tira a versão que já se achou, e nada se baixa duas vezes.
const { EventEmitter } = require('node:events')
const fs = require('node:fs')
const path = require('node:path')

// O erro do atualizador traz endereços e cabeçalhos: à tela vai só uma frase daqui.
const WHY = [
  [/ENOTFOUND|EAI_AGAIN|ECONN|ETIMEDOUT|ENETUNREACH|net::ERR_/, 'Sem conexão com o GitHub. Confira a internet.'],
  [/CHECKSUM|sha512/i, 'O arquivo baixado veio diferente do publicado e não foi instalado.'],
  [/\b40[134]\b|LATEST_VERSION_NOT_FOUND|NO_PUBLISHED_VERSIONS/, 'O GitHub não entregou a versão nova. Tente de novo daqui a pouco.'],
  [/ENOSPC/, 'O disco está cheio.'],
  [/EACCES|EPERM|EROFS/, 'O leme não tem permissão para trocar o arquivo dele.'],
]
const FAILED = {
  procurando: 'Não deu para procurar uma versão nova.',
  baixando: 'Não deu para baixar a versão nova.',
  instalando: 'Não deu para instalar a versão nova.',
}
const hhmm = () => new Date().toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' })

/** `engine`: o `autoUpdater` (ou o dublê). `auto`: a chave «Atualizar sozinho». `prepare`: antes de cada procura.
 * `ready`: a versão nova ficou pronta para entrar ao fechar. `beforeInstall` e `installFailed`: em volta do
 * reinício. */
module.exports = function updates({ engine, auto, tell, prepare, ready, beforeInstall, installFailed }) {
  let state = { step: 'parada' }
  let checked
  let announced
  let checking
  const send = () => tell({ ...state, checked })
  const set = (next) => {
    state = next
    send()
  }
  const found = (step, i) => set({ step, version: i.version, notes: typeof i.releaseNotes === 'string' ? i.releaseNotes : undefined })
  engine.autoDownload = auto
  engine.autoInstallOnAppQuit = auto

  engine.on('update-available', (i) => {
    if (state.step === 'baixando' || (state.step === 'pronta' && state.version === i.version)) return
    found(engine.autoDownload ? 'baixando' : 'disponivel', i)
  })
  engine.on('update-not-available', () => {
    if (state.step !== 'pronta' && state.step !== 'baixando') set({ step: 'em-dia' })
  })
  engine.on('download-progress', (p) => {
    const percent = Math.floor(p.percent)
    if (state.step === 'baixando' && percent > (state.percent ?? 0)) set({ ...state, percent })
  })
  engine.on('update-downloaded', (i) => {
    found('pronta', i)
    if (i.version !== announced && engine.autoInstallOnAppQuit) ready(i.version)
    announced = i.version
  })
  engine.on('error', (e) => {
    const { step, version, notes } = state
    if (step === 'instalando') installFailed()
    // A procura de fundo que falhou não tira o que já se achou.
    else if (step === 'pronta' || step === 'disponivel') return
    // A versão saiu sem o arquivo deste sistema (o Windows entra depois do Linux): para ele ainda não há versão nova.
    if (e?.code === 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND') return set({ step: 'em-dia' })
    const what = `${e?.code ?? ''} ${e?.message ?? e}`
    set({ step: 'erro', version, notes, error: WHY.find(([re]) => re.test(what))?.[1] ?? FAILED[step] ?? FAILED.procurando })
  })

  async function check() {
    if (['procurando', 'baixando', 'instalando'].includes(state.step)) return
    // Com uma versão já achada, a procura corre por trás: a janelinha não volta para «procurando».
    if (['parada', 'em-dia', 'erro'].includes(state.step)) set({ step: 'procurando' })
    try {
      checking = prepare().then(() => engine.checkForUpdates())
      const found = await checking
      found?.downloadPromise?.catch(() => {}) // o evento `error` conta
      if (found === null) return set({ step: 'fora' }) // o pacote não se atualiza (linux-unpacked)
    } catch {
      // o evento `error` conta
    }
    checked = hhmm()
    send()
  }
  // O clique no meio de uma procura de fundo espera por ela: o erro dela não vira erro do download nem da instalação.
  const settled = () => checking?.catch(() => {})
  async function download() {
    await settled()
    const { step, version, notes } = state
    if (!version || (step !== 'disponivel' && step !== 'erro')) return
    set({ step: 'baixando', version, notes })
    engine.downloadUpdate().catch(() => {})
  }
  async function install() {
    await settled()
    if (state.step !== 'pronta') return
    set({ ...state, step: 'instalando' })
    beforeInstall()
    engine.quitAndInstall(true, true) // sem o instalador na tela (Windows), e reabre
  }
  function setAuto(on) {
    if (on === engine.autoDownload) return
    engine.autoDownload = engine.autoInstallOnAppQuit = on
    if (on && state.step === 'disponivel') download()
    // A que se baixou com a chave desligada não ficou armada para entrar ao fechar: pedir de novo a arma, sem baixar
    // outra vez.
    else if (on && state.step === 'pronta') engine.downloadUpdate().catch(() => {})
    send()
  }
  return { check, download, install, setAuto }
}

/** O dublê dos testes, só no demo com `<demo>/atualizador.json`: nunca sai para a rede. O teste escreve no arquivo
 * `[n, evento, dados]`, o evento que o atualizador de verdade emitiria, e cada chamada fica em
 * `<demo>/atualizador.txt`, com as duas chaves como estavam. */
module.exports.fake = function fake(demo) {
  const engine = new EventEmitter()
  const log = (what) => fs.appendFileSync(path.join(demo, 'atualizador.txt'), `${what} ${engine.autoDownload} ${engine.autoInstallOnAppQuit}\n`)
  Object.assign(engine, {
    checkForUpdates: async () => log('procurar'),
    downloadUpdate: async () => log('baixar'),
    quitAndInstall: () => log('instalar'),
  })
  let seen = ''
  let keys = ''
  setInterval(() => {
    const now = `${engine.autoDownload} ${engine.autoInstallOnAppQuit}`
    if (now !== keys) {
      keys = now
      log('chaves')
    }
    let event, data
    try {
      const text = fs.readFileSync(path.join(demo, 'atualizador.json'), 'utf8')
      if (text === seen) return
      ;[, event, data] = JSON.parse(text)
      seen = text
    } catch {
      return // o teste ainda escreve o arquivo
    }
    if (!event) return
    engine.emit(event, data)
    // O de verdade baixa sozinho o que acha, com a chave ligada.
    if (event === 'update-available' && engine.autoDownload) engine.downloadUpdate()
  }, 50).unref()
  return engine
}
