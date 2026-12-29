// Sobe o app de verdade, headless, com o núcleo do `leme serve --demo` numa pasta nova (ou na que se
// passar, para fechar e reabrir sobre os mesmos dados), e liga o Playwright à janela pelo CDP
// (.claude/rules/app.md).
import { chromium, expect, type Locator, type Page } from '@playwright/test'
import { spawn, spawnSync, type ChildProcess } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import electron from 'electron'

// `LEME_APP_DIR`: os mesmos testes sobre o app de outra cópia do repositório (as cenas de `cenas.spec.ts`).
const here = process.env.LEME_APP_DIR ?? path.join(import.meta.dirname, '..')

/** O operador lê o cartão: passa o intervalo em que uma tecla, logo depois de ele chegar, mudar ou ganhar
 * as teclas, não decide (`ENTER_GUARD`). */
export const reads = (page: Page) => page.waitForTimeout(1300)

/** Escreve na caixa da conversa e envia. */
export async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem', { exact: true })
  await box.fill(text)
  await box.press('Enter')
}
/** Escreve na caixa da ficha e envia: fala com a tarefa aberta. */
export async function tell(page: Page, text: string) {
  const box = page.getByLabel(/^perguntar sobre /)
  await box.fill(text)
  await box.press('Enter')
}

/** A linha das tarefas de um tipo na barra, rodando ou terminadas; a que espera uma resposta é `asks`. */
export const row = (page: Page, kind: string) => page.getByTestId('lateral').locator(`[data-testid^="tarefa-${kind}:"]`)
export const asks = (page: Page, kind = 'trabalho') => page.getByTestId('grupo-precisa').locator(`[data-testid^="espera-${kind}:"]`)
/** O estado de uma linha da barra, como o leitor de tela o diz: a cor e o sinal não são a única pista. */
export const is = (row: Locator, state: string, timeout = 20_000) => expect(row.locator('.cobre')).toHaveAccessibleName(new RegExp(`, ${state}(,|$)`), { timeout })
/** Abre a ficha de uma linha da barra. */
export const openRow = (row: Locator) => row.locator('.cobre').click()

/** Põe no trabalho que roda o que o núcleo grava quando a mensagem pede um passo para depois. */
export async function afterStep(demo: string, row: Locator) {
  const dir = path.join(demo, 'data', 'tarefas')
  const file = path.join(dir, fs.readdirSync(dir).find((f) => /^trabalho_[^.]+\.json$/.test(f))!)
  // O núcleo grava o mesmo arquivo: grave de novo até a barra mostrar.
  await expect(async () => {
    const task = JSON.parse(fs.readFileSync(file, 'utf8'))
    task.depois = 'depois me propõe uma mensagem para o Slack'
    fs.writeFileSync(file, JSON.stringify(task))
    await expect(row).toContainText('A seguir: «depois me propõe uma mensagem', { timeout: 2_000 })
  }).toPass()
}

const win32 = process.platform === 'win32'

function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const s = net.createServer()
    s.on('error', reject)
    s.listen(0, '127.0.0.1', () => {
      const { port } = s.address() as net.AddressInfo
      s.close(() => resolve(port))
    })
  })
}

/** Apaga a pasta de um teste. No Windows ela continua presa por um instante depois que os processos que
 * a usavam morrem (medido: até alguns segundos), e o rmSync do Node 22 desiste no primeiro EBUSY: o
 * `maxRetries` dele não repete nesse erro. Não lança: roda no `finally`, e o erro daqui esconderia o do
 * teste; a falha entra no relato ao lado dele. */
export async function removeDir(dir: string, limit = 15_000): Promise<void> {
  const start = Date.now()
  for (;;) {
    try {
      fs.rmSync(dir, { recursive: true, force: true })
      // Um processo que demora a morrer não passa em silêncio.
      if (Date.now() - start > 2000) console.warn(`${dir}: só soltou depois de ${Date.now() - start} ms`)
      return
    } catch (e) {
      const { code, message } = e as NodeJS.ErrnoException
      if (!['EBUSY', 'EPERM', 'ENOTEMPTY'].includes(code ?? '') || Date.now() - start > limit) {
        expect.soft(false, `não apaguei ${dir} em ${Date.now() - start} ms: ${message}`).toBe(true)
        return
      }
      await new Promise((r) => setTimeout(r, 50))
    }
  }
}

/** Os apps abertos e ainda não fechados, e as pastas de demo de cada um. Um teste que estoura o tempo
 * não chega ao `close()`: o app dele morre quando o próximo abre, e todos morrem com o worker. */
const open = new Map<ChildProcess, string>()
const demos = new Set<string>()

/** Os processos do app de uma pasta de demo (o Electron, o núcleo, a pesquisa em segundo plano e o
 * claude de mentira): no Linux todos herdam o LEME_DEMO dela; no Windows derrubamos a árvore do app
 * e o pid gravado em <demo>/core.pid. */
function leftovers(demo: string): number[] {
  if (win32) {
    const pid = corePid(demo)
    return pid && isCore(pid) ? [pid] : []
  }
  const mark = `LEME_DEMO=${demo}\0`
  return fs
    .readdirSync('/proc')
    .filter((p) => /^\d+$/.test(p) && Number(p) !== process.pid)
    .filter((p) => {
      try {
        return fs.readFileSync(`/proc/${p}/environ`, 'latin1').includes(mark)
      } catch {
        return false
      }
    })
    .map(Number)
}

/** No Windows o pid pode ter sido herdado por outro programa: só é o núcleo se o processo é o `leme.exe`. */
function isCore(pid: number): boolean {
  const r = spawnSync('tasklist', ['/FI', `PID eq ${pid}`, '/FO', 'CSV', '/NH'], { encoding: 'utf8', windowsHide: true })
  return /^"leme\.exe"/i.test(r.stdout ?? '')
}

function killPid(pid: number) {
  if (win32) {
    spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
    return
  }
  try {
    process.kill(pid, 'SIGKILL')
  } catch {
    // já saiu
  }
}

function killApp(app: ChildProcess) {
  if (win32 && app.pid) killPid(app.pid)
  else app.kill('SIGKILL')
}

function kill(demo: string) {
  for (const pid of leftovers(demo)) killPid(pid)
}

/** O PID do núcleo (`leme serve --demo`), gravado pelo `main.cjs` em `<demo>/core.pid`. */
export function corePid(demo: string): number | null {
  const f = path.join(demo, 'core.pid')
  if (!fs.existsSync(f)) return null
  const pid = Number(fs.readFileSync(f, 'utf8').trim())
  return Number.isInteger(pid) && pid > 0 ? pid : null
}

/** Derruba o núcleo do demo para testar a reconexão, sem depender de `pgrep`. */
export function killCore(demo: string) {
  const pid = corePid(demo)
  if (!pid) throw new Error(`core.pid não encontrado em ${demo}`)
  if (win32) {
    if (isCore(pid)) killPid(pid)
  } else process.kill(pid)
}

process.on('exit', () => {
  for (const app of open.keys()) killApp(app)
  for (const demo of demos) kill(demo)
})

/** Uma pasta de demo para várias aberturas; quem a pede a apaga no fim. */
export function demoDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'leme-e2e-'))
}

/** O ambiente do app de teste: sem tela, com a pasta de demo e o que o teste somar. */
function appEnv(demo: string, more: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env, VITE_DEV_URL: undefined, ...more, LEME_DEMO: demo }
  delete env.DISPLAY
  delete env.WAYLAND_DISPLAY
  // Só `janela.spec.ts`: um display virtual (no CI, o do `xvfb-run`), nunca o de quem trabalha.
  if (env.LEME_TELA) env.DISPLAY = env.LEME_TELA
  return env
}

/** Sobe o Electron de desenvolvimento, ou o empacotado de LEME_APP (app/release/linux-unpacked/leme-app,
 * app/release/win-unpacked/leme.exe, ou o AppImage), sempre sem tela e mudo. */
function start(env: NodeJS.ProcessEnv, more: string[]): ChildProcess {
  // Mudo: os sons do leme (Web Audio) tocariam na caixa de som de quem está na máquina. Os testes
  // conferem que o som foi tocado espiando o Web Audio, nunca ouvindo.
  const flags = win32
    ? ['--mute-audio', '--leme-headless', '--disable-gpu', ...more]
    : ['--mute-audio', '--no-sandbox', `--ozone-platform=${env.LEME_TELA ? 'x11' : 'headless'}`, '--disable-gpu', ...more]
  if (!flags.includes('--mute-audio')) throw new Error('o app de teste sobe sempre mudo (--mute-audio)')
  const packaged = process.env.LEME_APP
  return packaged
    ? spawn(packaged, flags, { env, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true })
    : spawn(electron as unknown as string, [here, ...flags], { env, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true })
}

/** Abre o app outra vez sobre a pasta de demo de um que está aberto, como o atalho do sistema no
 * Wayland (`leme-app --mostrar`): ele acorda o aberto e sai sem subir núcleo nem janela. Devolve o
 * código de saída, ou `null` se em 15 s ele não saiu (e aí morre aqui). */
export function again(demo: string, env: Record<string, string> = {}): Promise<number | null> {
  const app = start(appEnv(demo, env), ['--mostrar', `--leme-demo=${demo}`])
  return new Promise((resolve) => {
    const t = setTimeout(() => {
      killApp(app)
      resolve(null)
    }, 15_000)
    app.once('exit', (code) => {
      clearTimeout(t)
      resolve(code)
    })
  })
}

/** Manda à janela o que o teste quiser, como o processo principal manda o que vem do núcleo. */
export const sender = (main: (expression: string) => Promise<unknown>) => (...outs: unknown[]) =>
  main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
/** Roda uma expressão no processo principal, pelo `--inspect`: o que só ele faz, como minimizar. */
async function inMain(port: number, expression: string): Promise<unknown> {
  const [{ webSocketDebuggerUrl }] = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()) as { webSocketDebuggerUrl: string }[]
  const ws = new WebSocket(webSocketDebuggerUrl)
  await new Promise((resolve, reject) => {
    ws.onopen = resolve
    ws.onerror = reject
  })
  const reply = new Promise<MessageEvent>((resolve) => (ws.onmessage = resolve))
  ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, includeCommandLineAPI: true } }))
  const { result } = JSON.parse(String((await reply).data))
  ws.close()
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description)
  return result.result.value
}

/** `env` soma variáveis ao núcleo (`LEME_DEMO_DIA=cheio`); `LEME_SCHEME=dark` abre toda janela no tema
 * escuro, para os prints de cada tela nos dois temas. `click()` clica na última notificação pedida: no
 * demo nenhuma sai na área de trabalho, o processo principal anota o pedido em notificacoes.txt e clica
 * na última quando `<demo>/clicar-notificacao` muda (`main.cjs`). O app empacotado ignora o LEME_DEMO, então
 * a pasta do demo vai também em `--leme-demo`; com `demoFlag: false`, só a variável, e abre o leme de verdade. As peças
 * só se movem com `motion`: nos outros testes, uma animação só atrasaria o clique. */
export async function launch(
  opts: { scale?: number; demo?: string; motion?: boolean; env?: Record<string, string>; flags?: string[]; demoFlag?: false; until?: 'abrindo'; inspect?: boolean } = {},
): Promise<{ page: Page; click(): void; main(expression: string): Promise<unknown>; close(): Promise<void> }> {
  for (const [app, demo] of open) {
    killApp(app)
    kill(demo)
  }
  open.clear()
  const demo = opts.demo ?? demoDir()
  demos.add(demo)
  const cdp = await freePort()
  const flags = [`--remote-debugging-port=${cdp}`, ...(opts.flags ?? [])]
  if (opts.demoFlag !== false) flags.push(`--leme-demo=${demo}`)
  if (opts.scale) flags.push(`--force-device-scale-factor=${opts.scale}`)
  const inspect = opts.inspect ? await freePort() : 0
  if (inspect) flags.push(`--inspect=${inspect}`)
  const app = start(appEnv(demo, opts.env), flags)
  open.set(app, demo)
  let clicks = 0
  const t0 = Date.now()
  for (;;) {
    try {
      const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`)
      for (;;) {
        const page = browser.contexts().flatMap((c) => c.pages()).find((p) => !p.url().startsWith('devtools'))
        if (page) {
          // «ligado» é o núcleo respondendo, com as configurações: daí em diante a tela está inteira.
          await page.getByTestId('link').getByText(opts.until ?? 'ligado', { exact: true }).waitFor({ timeout: 30_000 })
          // Sem LEME_SCHEME, o tema é o da janela (o das configurações): o Playwright, ao se ligar, fixa o
          // claro na página.
          const scheme = process.env.LEME_SCHEME
          await page.emulateMedia({ colorScheme: scheme === 'dark' || scheme === 'light' ? scheme : null, reducedMotion: opts.motion ? 'no-preference' : 'reduce' })
          return {
            page,
            click: () => fs.writeFileSync(path.join(demo, 'clicar-notificacao'), `${++clicks}\n`),
            main: (expression: string) => inMain(inspect, expression),
            async close() {
              // Depois de o núcleo reiniciar, o Playwright leva 30 s para se desligar; o app, 0,1 s para sair.
              await Promise.race([browser.close(), new Promise((r) => setTimeout(r, 1000))])
              if (app.exitCode === null && app.signalCode === null) {
                const exited = new Promise((r) => app.once('exit', r))
                if (win32) killApp(app)
                else app.kill()
                await exited
              }
              open.delete(app)
              if (win32) kill(demo)
              if (!opts.demo) {
                kill(demo)
                await removeDir(demo)
              }
            },
          }
        }
        if (Date.now() - t0 > 30_000) throw new Error('o app não abriu a janela')
        await new Promise((r) => setTimeout(r, 100))
      }
    } catch (e) {
      if (Date.now() - t0 > 30_000 || app.exitCode !== null) {
        killApp(app)
        open.delete(app)
        kill(demo)
        throw e
      }
      await new Promise((r) => setTimeout(r, 100))
    }
  }
}

/** Um «print» sintético de 2400×1500 (uma tabela com uma linha repetida, ou um gráfico de barras),
 * desenhado na página e posto na caixa de mensagem como o operador o poria: colado (Ctrl+V) ou solto
 * nela. O lado maior passa de 1568, então ele tem de chegar ao núcleo reduzido. */
export async function picture(page: Page, how: 'paste' | 'drop', kind: 'tabela' | 'barras' = 'tabela') {
  await page.evaluate(
    async ([how, kind]) => {
      const c = new OffscreenCanvas(2400, 1500)
      const g = c.getContext('2d')!
      g.fillStyle = '#fbfaf7'
      g.fillRect(0, 0, 2400, 1500)
      g.font = '600 64px sans-serif'
      g.fillStyle = '#2b2a27'
      if (kind === 'tabela') {
        g.fillText('tabela_pedidos', 140, 170)
        const rows = [
          ['id', 'pedido', 'chave', 'gravado em'],
          ['4812', 'PED-1209', 'a91f', '09:14:02'],
          ['4813', 'PED-1209', 'a91f', '09:14:02'],
          ['4814', 'PED-1210', 'c33d', '09:15:40'],
        ]
        rows.forEach((r, i) => {
          const y = 300 + i * 220
          if (i === 1 || i === 2) {
            g.fillStyle = '#fcf1e1'
            g.fillRect(120, y - 140, 2160, 200)
          }
          g.fillStyle = i === 0 ? '#6a4fd6' : '#2b2a27'
          g.font = `${i === 0 ? 700 : 400} 72px sans-serif`
          r.forEach((cell, j) => g.fillText(cell, 160 + j * 540, y))
        })
      } else {
        g.fillText('duplicadas por hora', 140, 170)
        ;[2, 3, 1, 9, 14, 4].forEach((v, i) => {
          g.fillStyle = v > 8 ? '#a85b00' : '#6a4fd6'
          g.fillRect(220 + i * 340, 1300 - v * 70, 200, v * 70)
        })
      }
      const file = new File([await c.convertToBlob({ type: 'image/png' })], `${kind}.png`, { type: 'image/png' })
      const dt = new DataTransfer()
      dt.items.add(file)
      if (how === 'paste') {
        const box = document.querySelector('textarea[aria-label=mensagem]')!
        box.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
      } else {
        document.querySelector('.caixa-dentro')!.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }))
      }
    },
    [how, kind] as const,
  )
}

/** Nome de arquivo seguro no NTFS e no POSIX (igual a `platform::safe_file_name` no Rust). */
const safeFileName = (id: string) => id.replace(/[:<>"/\\|?*]/g, '_')

/** Uma ordem gravada direto na pasta da agenda do demo, como o núcleo a grava. */
export function order(demo: string, o: { id: string; kind: string; title: string; next: number; target?: string }) {
  const dir = path.join(demo, 'data', 'agenda')
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 })
  const full = { ...o, text: o.title, start: o.next, created_at: o.next - 60_000, state: 'ativa' }
  fs.writeFileSync(path.join(dir, `${safeFileName(o.id)}.json`), JSON.stringify(full), { mode: 0o600 })
}

/** Antes de abrir o app: a pasta da loja ainda não está liberada na conta do demo. */
export function closed(demo: string) {
  fs.mkdirSync(path.join(demo, 'claude'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'claude/.claude.json'), '{"projects":{}}')
}

/** Antes de abrir o app: o primeiro trabalho do demo para num aviso de abertura do CLI. */
export function stuck(demo: string) {
  const id = 'd0c0b001'
  fs.mkdirSync(path.join(demo, 'claude/jobs', id), { recursive: true })
  fs.writeFileSync(path.join(demo, 'claude/jobs', id, 'state.json'), '{"state":"working","tempo":"blocked","needs":"open this session to continue setup"}')
  fs.mkdirSync(path.join(demo, 'bg'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'bg', `${id}.pergunta`), '0')
}

/** O GitHub de mentira do demo (`src/fake_github.rs`): o que o `gh api` passa a responder num endereço do leme. */
export function github(demo: string, url: string, body: unknown) {
  const name = `repos/acme/leme/${url}`.replace(/[^A-Za-z0-9.]/g, '_')
  fs.writeFileSync(path.join(demo, 'data', 'run', 'github', `${name}.json`), JSON.stringify(body))
}

export const BYPASS = 'Fazer o merge com bypass de acme/loja#12 (sem a aprovação obrigatória)'

/** O registro do portão do trabalho do demo, quando ele começa. */
export async function gateLog(demo: string) {
  const dir = path.join(demo, 'data/tarefas')
  const log = () => fs.existsSync(dir) && fs.readdirSync(dir).find((f) => f.endsWith('.portao.log'))
  await expect.poll(log, { timeout: 20_000 }).toBeTruthy()
  return path.join(dir, log() as string)
}

/** A recusa de um `gh pr merge --admin`, como o portão a grava quando o trabalho tenta. */
export function holdBypass(demo: string, log: string) {
  const falta = { acao: 'bypass', alvo: 'acme/loja#12', mais: 'sem a aprovação obrigatória' }
  fs.appendFileSync(log, JSON.stringify({ vez: 1, tool: 'Bash', falta, erro: '' }) + '\n')
}

/** A recusa de um comando que o leme não sabe conferir. */
export function holdCommand(demo: string, log: string) {
  const falta = { acao: 'comando', alvo: 'gh variable set AMBIENTE --body homologacao -R acme/loja', mais: 'acme/loja' }
  fs.appendFileSync(log, JSON.stringify({ vez: 1, tool: 'Bash', falta, erro: '' }) + '\n')
}
