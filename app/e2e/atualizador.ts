// O lado dos testes do dublê do atualizador (`update.cjs`): antes de abrir o app, liga o dublê na pasta do demo; depois,
// emite o que o atualizador de verdade emitiria e lê o que foi pedido a ele.
import fs from 'node:fs'
import path from 'node:path'

export function double(demo: string) {
  const script = path.join(demo, 'atualizador.json')
  let n = 0
  const emit = (event?: string, data?: unknown) => fs.writeFileSync(script, JSON.stringify([++n, event, data]))
  emit()
  const calls = () => (fs.existsSync(path.join(demo, 'atualizador.txt')) ? fs.readFileSync(path.join(demo, 'atualizador.txt'), 'utf8').trim().split('\n') : [])
  return { emit, calls, count: (what: string) => calls().filter((c) => c.startsWith(`${what} `)).length }
}
