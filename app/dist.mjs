// `npm run dist`: compila o núcleo em release, gera o bundle do Vite e empacota com o
// electron-builder para o sistema atual (AppImage + .deb no Linux; NSIS + portátil no Windows).
// O endereço do repositório vem do `gh repo view` na hora do build (.claude/rules/fronteira.md).
import { execFileSync, spawnSync } from 'node:child_process'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const here = fileURLToPath(new URL('.', import.meta.url))
const repo = path.join(here, '..')
const win32 = process.platform === 'win32'

function run(cmd, args, cwd = here) {
  const r = spawnSync(cmd, args, { cwd, stdio: 'inherit', windowsHide: true })
  if (r.error) {
    console.error(`leme dist: falha ao rodar ${cmd}: ${r.error.message}`)
    process.exit(1)
  }
  if (r.status !== 0) process.exit(r.status ?? 1)
}

function repoUrl() {
  try {
    const out = execFileSync('gh', ['repo', 'view', '--json', 'url', '-q', '.url'], {
      cwd: repo,
      encoding: 'utf8',
      windowsHide: true,
    }).trim()
    if (out) return out
  } catch {
    // No CI sem token do `gh`, o GitHub expõe GITHUB_REPOSITORY.
  }
  if (process.env.GITHUB_REPOSITORY) return `https://github.com/${process.env.GITHUB_REPOSITORY}`
  console.error('leme dist: não consegui descobrir o repositório via `gh repo view` nem GITHUB_REPOSITORY')
  process.exit(1)
}

run('cargo', ['build', '--release', '--locked', '--manifest-path', path.join(repo, 'Cargo.toml')], repo)
run(process.execPath, [path.join(here, 'node_modules', 'vite', 'bin', 'vite.js'), 'build'])

const targets = win32 ? ['--win', 'nsis', 'portable'] : ['--linux', 'AppImage', 'deb']
run(process.execPath, [
  path.join(here, 'node_modules', 'electron-builder', 'cli.js'),
  ...targets,
  `-c.extraMetadata.repository=${repoUrl()}`,
  ...process.argv.slice(2),
])
