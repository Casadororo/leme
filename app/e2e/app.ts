// Sobe o app de verdade, headless, com o núcleo do `leme serve --demo` numa pasta nova (ou na que se
// passar, para fechar e reabrir sobre os mesmos dados), e liga o Playwright à janela pelo CDP
// (.claude/rules/app.md).
import { chromium, type Page } from '@playwright/test'
import { spawn } from 'node:child_process'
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

/** Uma pasta de demo para várias aberturas; quem a pede a apaga no fim. */
export function demoDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'leme-e2e-'))
}

/** `env` soma variáveis ao núcleo (`LEME_DEMO_DIA=cheio`); `LEME_SCHEME=dark` abre toda janela no tema
 * escuro, para os prints de cada tela nos dois temas. */
export async function launch(opts: { scale?: number; demo?: string; env?: Record<string, string> } = {}): Promise<{ page: Page; close(): Promise<void> }> {
  const demo = opts.demo ?? demoDir()
  const cdp = await freePort()
  const env: NodeJS.ProcessEnv = { ...process.env, ...opts.env, LEME_DEMO: demo }
  delete env.DISPLAY
  delete env.WAYLAND_DISPLAY
  delete env.VITE_DEV_URL
  const flags = ['--no-sandbox', '--ozone-platform=headless', '--disable-gpu', `--remote-debugging-port=${cdp}`]
  if (opts.scale) flags.push(`--force-device-scale-factor=${opts.scale}`)
  // LEME_APP=<executável> testa o app empacotado (app/release/linux-unpacked/leme-app, ou o AppImage).
  const packaged = process.env.LEME_APP
  const app = packaged
    ? spawn(packaged, flags, { env, stdio: ['ignore', 'inherit', 'inherit'] })
    : spawn(electron as unknown as string, [here, ...flags], { env, stdio: ['ignore', 'inherit', 'inherit'] })
  const t0 = Date.now()
  for (;;) {
    try {
      const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`)
      for (;;) {
        const page = browser.contexts().flatMap((c) => c.pages()).find((p) => !p.url().startsWith('devtools'))
        if (page) {
          // Antes de ligar ao núcleo, a interface descarta o que se digita: o teste espera o «ligado».
          await page.getByTestId('link').getByText('ligado', { exact: true }).waitFor({ timeout: 30_000 })
          const scheme = process.env.LEME_SCHEME
          if (scheme === 'dark' || scheme === 'light') await page.emulateMedia({ colorScheme: scheme })
          return {
            page,
            async close() {
              await browser.close()
              app.kill()
              await new Promise((r) => app.once('exit', r))
              if (!opts.demo) fs.rmSync(demo, { recursive: true, force: true })
            },
          }
        }
        if (Date.now() - t0 > 30_000) throw new Error('o app não abriu a janela')
        await new Promise((r) => setTimeout(r, 100))
      }
    } catch (e) {
      if (Date.now() - t0 > 30_000 || app.exitCode !== null) {
        app.kill()
        throw e
      }
      await new Promise((r) => setTimeout(r, 100))
    }
  }
}
