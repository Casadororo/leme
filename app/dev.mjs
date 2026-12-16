// `npm run dev`: compila o núcleo, sobe o Vite e o Electron headless com o CDP na 9222
// (.claude/rules/app.md). `--window` abre a janela de verdade, só quando o operador pedir.
// LEME_DEMO=<pasta> sobe o núcleo com os dados sintéticos do `leme serve --demo`.
import { spawn, spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const here = fileURLToPath(new URL('.', import.meta.url))
const window = process.argv.includes('--window')
const built = spawnSync('cargo', ['build', '--manifest-path', `${here}../Cargo.toml`], { stdio: 'inherit' })
if (built.status !== 0) process.exit(built.status ?? 1)

const env = { ...process.env, VITE_DEV_URL: 'http://localhost:5173' }
// Fora de pacote, o Ubuntu 24.04 aborta o Electron sem --no-sandbox (o chrome-sandbox).
const flags = ['--no-sandbox', '--remote-debugging-port=9222']
if (!window) {
  delete env.DISPLAY
  delete env.WAYLAND_DISPLAY
  // Sem janela, também sem som: ninguém o ouviria de propósito.
  flags.push('--ozone-platform=headless', '--disable-gpu', '--mute-audio')
}
const vite = spawn(`${here}node_modules/.bin/vite`, [], { cwd: here, stdio: 'inherit' })
const electron = spawn(`${here}node_modules/.bin/electron`, ['.', ...flags], { cwd: here, env, stdio: 'inherit' })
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
