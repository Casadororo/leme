// O contraste dos pares de cor que o app usa, nos 6 casos (3 temas × claro e escuro), lido de
// `themes.css`: 4,5 para texto e 3 para o que é só forma (os pontos de estado). Não sobe o app.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

const css = fs.readFileSync(fileURLToPath(new URL('../src/themes.css', import.meta.url)), 'utf8').replace(/\r\n/g, '\n')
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

// [texto ou forma, fundo, mínimo]. O texto neutro vale sobre todo fundo (os cinzas, o balão «mine» e as
// cores suaves dos estados); o colorido, sobre os cinzas e o balão; o acento do foco e os pontos de
// estado são forma (3); `--edge` é a borda de quem só tem a borda para aparecer (3).
const GREYS = ['bg', 'bg2', 'surface', 'surface2', 'mine']
const SOFTS = ['accent-soft', 'warn-soft', 'ok-soft']
const pair = (a: string[], b: string[], min: number) => a.flatMap((x) => b.map((y): [string, string, number] => [x, y, min]))
// Cores que o CSS calcula com `color-mix(in srgb, …)`: viram um fundo a mais, do mesmo jeito (a % de uma
// cor sobre a outra). `held` é o aviso fixo da Memória; `quote`, o texto da citação.
const MIXED: Record<string, [string, number, string]> = { held: ['warn', 0.14, 'bg'], quote: ['fg', 0.82, 'bg'], failsoft: ['fail', 0.12, 'surface'] }
const mix = (a: string, pct: number, b: string) =>
  '#' + [1, 3, 5].map((i) => Math.round(parseInt(a.slice(i, i + 2), 16) * pct + parseInt(b.slice(i, i + 2), 16) * (1 - pct)).toString(16).padStart(2, '0')).join('')
const PAIRS: [string, string, number][] = [
  ['warn', 'held', 4.5],
  ['quote', 'bg', 4.5],
  // O selo «difícil de desfazer» do cartão de ação: vermelho sobre o vermelho suave que o CSS mistura.
  ['fail', 'failsoft', 4.5],
  ...pair(['fg', 'dim', 'faint'], [...GREYS, ...SOFTS], 4.5),
  ...pair(['accent', 'title', 'code', 'warn', 'ok', 'fail'], GREYS, 4.5),
  ...pair(['accent-fg'], ['accent'], 4.5),
  ...pair(['accent', 'title'], ['accent-soft'], 4.5),
  ...pair(['warn'], ['warn-soft'], 4.5),
  ...pair(['ok'], ['ok-soft'], 4.5),
  ...pair(['accent', 'warn', 'ok', 'fail'], ['bg', 'bg2', 'surface'], 3),
  ...pair(['accent'], [...GREYS, 'accent-soft'], 3),
  ...pair(['edge'], ['bg', 'surface', 'surface2'], 3),
]
// O Papel é «o de hoje, sem mudar nada»: estes pares já ficavam abaixo no desenho original (o texto
// apagado, o cinza secundário sobre o fundo mais escuro, as bordas só de linha fina…). Cada um vale como
// piso, o contraste de hoje: não pode piorar. Nos outros temas, todo par vale inteiro.
const PAPEL_HOJE: Record<string, number> = {
  'claro:warn/held': 4.0,
  'claro:dim/bg2': 4.34,
  'claro:dim/surface2': 4.19,
  'claro:dim/mine': 3.98,
  'claro:dim/accent-soft': 4.05,
  'claro:dim/warn-soft': 4.27,
  'claro:dim/ok-soft': 4.14,
  'claro:faint/bg': 2.39,
  'claro:faint/bg2': 2.27,
  'claro:faint/surface': 2.5,
  'claro:faint/surface2': 2.2,
  'claro:faint/mine': 2.08,
  'claro:faint/accent-soft': 2.12,
  'claro:faint/warn-soft': 2.24,
  'claro:faint/ok-soft': 2.17,
  'claro:warn/surface2': 4.43,
  'claro:warn/mine': 4.2,
  'claro:ok/mine': 4.42,
  'claro:edge/bg': 1.23,
  'claro:edge/surface': 1.29,
  'claro:edge/surface2': 1.13,
  'escuro:faint/bg': 3.27,
  'escuro:faint/bg2': 3.14,
  'escuro:faint/surface': 2.96,
  'escuro:faint/surface2': 2.67,
  'escuro:faint/mine': 2.66,
  'escuro:faint/accent-soft': 2.64,
  'escuro:faint/warn-soft': 2.53,
  'escuro:faint/ok-soft': 2.57,
  'escuro:edge/bg': 1.39,
  'escuro:edge/surface': 1.26,
  'escuro:edge/surface2': 1.14,
}

for (const id of Object.keys(light)) {
  for (const [mode, set] of [['claro', light], ['escuro', night]] as const) {
    test(`contraste: ${id}, ${mode}`, () => {
      const v: Vars = { ...light[id], ...set[id] }
      for (const [k, [a, pct, b]] of Object.entries(MIXED)) v[k] = mix(v[a], pct, v[b])
      const short: string[] = []
      for (const [a, b, min] of PAIRS) {
        expect(v[a], `${id}: falta --${a}`).toMatch(/^#[0-9a-f]{6}$/i)
        expect(v[b], `${id}: falta --${b}`).toMatch(/^#[0-9a-f]{6}$/i)
        const r = ratio(v[a], v[b])
        if (r >= min) continue
        if (id === 'papel' && r >= (PAPEL_HOJE[`${mode}:${a}/${b}`] ?? Infinity)) continue
        short.push(`${mode}:${a}/${b}: ${r.toFixed(2)} (mínimo ${min})`)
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
