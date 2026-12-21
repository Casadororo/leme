// `npm run dev`: compila o núcleo, sobe o Vite e o Electron headless com o CDP na 9222
// (.claude/rules/app.md). `--window` abre a janela de verdade, só quando o operador pedir.
// LEME_DEMO=<pasta> sobe o núcleo com os dados sintéticos do `leme serve --demo`.
import { spawn, spawnSync } from 'node:child_process'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import electronBin from 'electron'

const here = fileURLToPath(new URL('.', import.meta.url))
const win32 = process.platform === 'win32'
const window = process.argv.includes('--window')
const built = spawnSync('cargo', ['build', '--manifest-path', path.join(here, '..', 'Cargo.toml')], { stdio: 'inherit', windowsHide: true })
if (built.status !== 0) process.exit(built.status ?? 1)

const env = { ...process.env, VITE_DEV_URL: 'http://localhost:5173' }
// Fora de pacote, o Ubuntu 24.04 aborta o Electron sem --no-sandbox (o chrome-sandbox).
const flags = win32 ? ['--remote-debugging-port=9222'] : ['--no-sandbox', '--remote-debugging-port=9222']
if (!window) {
  delete env.DISPLAY
  delete env.WAYLAND_DISPLAY
  // Sem janela, também sem som: ninguém o ouviria de propósito.
  if (win32) flags.push('--leme-headless', '--disable-gpu', '--mute-audio')
  else flags.push('--ozone-platform=headless', '--disable-gpu', '--mute-audio')
}
const vite = spawn(process.execPath, [path.join(here, 'node_modules', 'vite', 'bin', 'vite.js')], {
  cwd: here,
  stdio: 'inherit',
  windowsHide: true,
})
const electron = spawn(electronBin, ['.', ...flags], {
  cwd: here,
  env,
  stdio: 'inherit',
  windowsHide: true,
})
const stop = () => {
  electron.kill()
  vite.kill()
}
electron.on('exit', (code) => {
  vite.kill()
  process.exit(code ?? 0)
})
process.on('SIGINT', stop)
process.on('SIGTERM', stop)
