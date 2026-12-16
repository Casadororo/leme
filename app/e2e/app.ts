// Sobe o app de verdade, headless, com o núcleo do `leme serve --demo` numa pasta nova (ou na que se
// passar, para fechar e reabrir sobre os mesmos dados), e liga o Playwright à janela pelo CDP
// (.claude/rules/app.md).
import { chromium, type Page } from '@playwright/test'
import { spawn, type ChildProcess } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import electron from 'electron'

const here = path.join(import.meta.dirname, '..')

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

/** Os apps abertos e ainda não fechados, e as pastas de demo de cada um. Um teste que estoura o tempo
 * não chega ao `close()`: o app dele morre quando o próximo abre, e todos morrem com o worker. */
const open = new Map<ChildProcess, string>()
const demos = new Set<string>()

/** Os processos do app de uma pasta de demo (o Electron, o núcleo, a pesquisa em segundo plano e o
 * claude de mentira): todos herdam o LEME_DEMO dela. */
function leftovers(demo: string): number[] {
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

function kill(demo: string) {
  for (const pid of leftovers(demo)) {
    try {
      process.kill(pid, 'SIGKILL')
    } catch {
      // já saiu
    }
  }
}

process.on('exit', () => {
  for (const app of open.keys()) app.kill('SIGKILL')
  for (const demo of demos) kill(demo)
})

/** Uma pasta de demo para várias aberturas; quem a pede a apaga no fim. */
export function demoDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'leme-e2e-'))
}

/** `env` soma variáveis ao núcleo (`LEME_DEMO_DIA=cheio`); `LEME_SCHEME=dark` abre toda janela no tema
 * escuro, para os prints de cada tela nos dois temas. */
export async function launch(opts: { scale?: number; demo?: string; env?: Record<string, string> } = {}): Promise<{ page: Page; close(): Promise<void> }> {
  for (const [app, demo] of open) {
    app.kill('SIGKILL')
    kill(demo)
  }
  open.clear()
  const demo = opts.demo ?? demoDir()
  demos.add(demo)
  const cdp = await freePort()
  const env: NodeJS.ProcessEnv = { ...process.env, ...opts.env, LEME_DEMO: demo }
  delete env.DISPLAY
  delete env.WAYLAND_DISPLAY
  delete env.VITE_DEV_URL
  // Mudo: os sons do leme (Web Audio) tocariam na caixa de som de quem está na máquina. Os testes
  // conferem que o som foi tocado espiando o Web Audio, nunca ouvindo.
  const flags = ['--mute-audio', '--no-sandbox', '--ozone-platform=headless', '--disable-gpu', `--remote-debugging-port=${cdp}`]
  if (opts.scale) flags.push(`--force-device-scale-factor=${opts.scale}`)
  if (!flags.includes('--mute-audio')) throw new Error('o app de teste sobe sempre mudo (--mute-audio)')
  // LEME_APP=<executável> testa o app empacotado (app/release/linux-unpacked/leme-app, ou o AppImage).
  const packaged = process.env.LEME_APP
  const app = packaged
    ? spawn(packaged, flags, { env, stdio: ['ignore', 'inherit', 'inherit'] })
    : spawn(electron as unknown as string, [here, ...flags], { env, stdio: ['ignore', 'inherit', 'inherit'] })
  open.set(app, demo)
  const t0 = Date.now()
  for (;;) {
    try {
      const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`)
      for (;;) {
        const page = browser.contexts().flatMap((c) => c.pages()).find((p) => !p.url().startsWith('devtools'))
        if (page) {
          // Antes de ligar ao núcleo, a interface descarta o que se digita: o teste espera o «ligado».
          await page.getByTestId('link').getByText('ligado', { exact: true }).waitFor({ timeout: 30_000 })
          // Sem LEME_SCHEME, o tema é o da janela (o das configurações): o Playwright, ao se ligar, fixa o
          // claro na página.
          const scheme = process.env.LEME_SCHEME
          await page.emulateMedia({ colorScheme: scheme === 'dark' || scheme === 'light' ? scheme : null })
          return {
            page,
            async close() {
              await browser.close()
              if (app.exitCode === null && app.signalCode === null) {
                const exited = new Promise((r) => app.once('exit', r))
                app.kill()
                await exited
              }
              open.delete(app)
              if (!opts.demo) {
                kill(demo)
                fs.rmSync(demo, { recursive: true, force: true })
              }
            },
          }
        }
        if (Date.now() - t0 > 30_000) throw new Error('o app não abriu a janela')
        await new Promise((r) => setTimeout(r, 100))
      }
    } catch (e) {
      if (Date.now() - t0 > 30_000 || app.exitCode !== null) {
        app.kill('SIGKILL')
        open.delete(app)
        kill(demo)
        throw e
      }
      await new Promise((r) => setTimeout(r, 100))
    }
  }
}
