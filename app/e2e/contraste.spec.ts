// O contraste dos pares de cor que o app usa, nos 6 casos (3 temas × claro e escuro), lido de
// `themes.css`: 4,5 para texto e 3 para o que é só forma (os pontos de estado). Não sobe o app.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

const css = fs.readFileSync(fileURLToPath(new URL('../src/themes.css', import.meta.url)), 'utf8')
const dark = /@media \(prefers-color-scheme: dark\) \{([\s\S]*?\n)\}\n/g

type Vars = Record<string, string>
function blocks(text: string): Record<string, Vars> {
  const out: Record<string, Vars> = {}
  for (const [, sel, body] of text.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
    const id = /data-palette='(\w+)'/.exec(sel)?.[1]
    if (!id) continue
    out[id] = Object.fromEntries([...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]))
  }
  return out
}
const light = blocks(css.replace(dark, ''))
const night = blocks([...css.matchAll(dark)].map((m) => m[1]).join('\n'))

const lum = (hex: string) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
const ratio = (a: string, b: string) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

// [texto ou forma, fundo, mínimo]
const TEXT = ['fg', 'dim', 'faint', 'accent', 'title', 'code', 'warn', 'ok', 'fail']
const PAIRS: [string, string, number][] = [
  ...['bg', 'surface', 'surface2'].flatMap((bg) => TEXT.map((t): [string, string, number] => [t, bg, 4.5])),
  ['fg', 'mine', 4.5],
  ['accent-fg', 'accent', 4.5],
  ['accent', 'accent-soft', 4.5],
  ['warn', 'warn-soft', 4.5],
  ['ok', 'ok-soft', 4.5],
  ...['accent', 'warn', 'ok', 'fail'].flatMap((f): [string, string, number][] => [[f, 'bg', 3], [f, 'surface', 3]]),
]
// O Papel é «o de hoje, sem mudar nada»: estes pares já ficavam abaixo no desenho original (o texto
// apagado e o âmbar sobre o fundo mais cinza). Valem como piso: não podem piorar. Nos outros, valem inteiros.
const PAPEL_ABAIXO = new Set(['faint/bg', 'faint/surface', 'faint/surface2', 'dim/surface2', 'warn/surface2'])

for (const id of Object.keys(light)) {
  for (const [mode, set] of [['claro', light], ['escuro', night]] as const) {
    test(`contraste: ${id}, ${mode}`, () => {
      const v = { ...light[id], ...set[id] }
      const short: string[] = []
      for (const [a, b, min] of PAIRS) {
        expect(v[a], `${id}: falta --${a}`).toMatch(/^#[0-9a-f]{6}$/i)
        expect(v[b], `${id}: falta --${b}`).toMatch(/^#[0-9a-f]{6}$/i)
        const r = ratio(v[a], v[b])
        if (r >= min) continue
        if (id === 'papel' && mode === 'claro' && PAPEL_ABAIXO.has(`${a}/${b}`) && r >= 2.1) continue
        if (id === 'papel' && mode === 'escuro' && a === 'faint' && r >= 2.6) continue
        short.push(`--${a} sobre --${b}: ${r.toFixed(2)} (mínimo ${min})`)
      }
      expect(short).toEqual([])
    })
  }
}

test('o acento se distingue do verde, do âmbar e do vermelho em todo tema', () => {
  const hue = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    const d = Math.max(r, g, b) - Math.min(r, g, b)
    const h = d === 0 ? 0 : Math.max(r, g, b) === r ? ((g - b) / d) % 6 : Math.max(r, g, b) === g ? (b - r) / d + 2 : (r - g) / d + 4
    return (h * 60 + 360) % 360
  }
  for (const id of Object.keys(light))
    for (const set of [light, night]) {
      const v = { ...light[id], ...set[id] }
      for (const state of ['ok', 'warn', 'fail']) {
        const d = Math.abs(hue(v.accent) - hue(v[state]))
        expect(Math.min(d, 360 - d), `${id}: acento perto de --${state}`).toBeGreaterThan(30)
      }
    }
})
