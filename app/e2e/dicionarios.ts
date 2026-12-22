// Os dicionários da ortografia, servidos desta máquina: o teste não depende do servidor do Google. Os arquivos
// não vão no repositório: ficam em ~/.cache/leme-dicionarios (no CI, no cache do GitHub), e só quem ainda não
// os tem os baixa, uma vez, conferidos pelo SHA-256. Quando o Electron novo pedir outro nome, ponha-o aqui.
import crypto from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import type { AddressInfo } from 'node:net'
import os from 'node:os'
import path from 'node:path'

const SHA256: Record<string, string> = {
  'en-us-10-2.bdic': 'b0d80e6b6c5491879365e176ecbd98074602a663429bcfcfb0a5a8375c051f13',
  'pt-br-3-0.bdic': '6b2850f5a54994a5204a9a88d4b586e9d4e028a0360b67352b04cffdb2a3e0ea',
}

async function file(name: string): Promise<Buffer> {
  const at = path.join(os.homedir(), '.cache', 'leme-dicionarios', name)
  const right = (b: Buffer) => crypto.createHash('sha256').update(b).digest('hex') === SHA256[name]
  if (fs.existsSync(at) && right(fs.readFileSync(at))) return fs.readFileSync(at)
  for (let i = 1; ; i++) {
    try {
      const r = await fetch(`https://redirector.gvt1.com/edgedl/chrome/dict/${name}`, { signal: AbortSignal.timeout(15_000) })
      const b = Buffer.from(await r.arrayBuffer())
      if (!right(b)) throw new Error(`${name}: HTTP ${r.status}, e o SHA-256 não é o esperado`)
      fs.mkdirSync(path.dirname(at), { recursive: true })
      fs.writeFileSync(at, b)
      return b
    } catch (e) {
      if (i === 3) throw e
      await new Promise((ok) => setTimeout(ok, 2000 * i))
    }
  }
}

/** O servidor local. `env` vai no `launch`; com `up = false` ele recusa tudo, como uma rede ruim, e com
 * `hang` não responde nunca; `asked` guarda o nome e a hora de cada pedido. */
export async function dictionaries() {
  const files = new Map<string, Buffer>()
  for (const name of Object.keys(SHA256)) files.set(name, await file(name))
  const asked: { name: string; at: number }[] = []
  const server = http.createServer((req, res) => {
    const name = path.basename(req.url ?? '').toLowerCase()
    asked.push({ name, at: Date.now() })
    const b = files.get(name)
    if (!b) console.error(`dicionário fora da lista de e2e/dicionarios.ts: ${name}`)
    if (it.hang) return
    if (it.up && b) res.end(b)
    else res.writeHead(b ? 503 : 404).end()
  })
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok))
  const it = {
    up: true,
    hang: false,
    asked,
    env: { LEME_DEMO_DICIONARIOS: `http://127.0.0.1:${(server.address() as AddressInfo).port}/` },
    close() {
      server.close()
      server.closeAllConnections()
    },
  }
  return it
}
