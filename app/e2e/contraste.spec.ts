// O contraste dos pares de cor que o app usa, no claro e no escuro, lido de `themes.css`: 4,5 para texto e 3 para o
// que é só forma (os pontos de estado). Não sobe o app.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

const css = fs.readFileSync(fileURLToPath(new URL('../src/themes.css', import.meta.url)), 'utf8').replace(/\r\n/g, '\n')
const dark = /@media \(prefers-color-scheme: dark\) \{([\s\S]*?\n)\}\n/g

type Vars = Record<string, string>
/** As variáveis dos blocos `:root`. */
const vars = (text: string): Vars =>
  Object.fromEntries([...text.matchAll(/:root\s*\{([^}]*)\}/g)].flatMap(([, body]) => [...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()])))
const light = vars(css.replace(dark, ''))
const night = { ...light, ...vars([...css.matchAll(dark)].map((m) => m[1]).join('\n')) }
const MODES = [['claro', light], ['escuro', night]] as const

const lum = (hex: string) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
const ratio = (a: string, b: string) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

// [texto ou forma, fundo, mínimo]. O texto neutro vale sobre todo fundo (os cinzas, o balão «mine» e as
// cores suaves dos estados); o colorido, sobre os cinzas e o balão, e sobre o suave dele; o acento do foco e os
// pontos de estado são forma (3); `--edge` é a borda de quem só tem a borda para aparecer (3).
const GREYS = ['bg', 'bg2', 'surface', 'surface2', 'mine']
const SOFTS = ['accent-soft', 'warn-soft', 'ok-soft', 'fail-soft']
const pair = (a: string[], b: string[], min: number) => a.flatMap((x) => b.map((y): [string, string, number] => [x, y, min]))
const PAIRS: [string, string, number][] = [
  ...pair(['fg', 'dim'], [...GREYS, ...SOFTS], 4.5),
  ...pair(['accent', 'code', 'warn', 'ok', 'fail'], GREYS, 4.5),
  // O passo embaixo da frase, só sobre as folhas da conversa.
  ...pair(['leve'], ['bg', 'bg2', 'surface'], 4.5),
  ...pair(['accent-fg'], ['accent'], 4.5),
  ...pair(['prim-fg'], ['prim'], 4.5),
  ...pair(['accent'], ['accent-soft'], 4.5),
  ...pair(['warn'], ['warn-soft'], 4.5),
  ...pair(['ok'], ['ok-soft'], 4.5),
  ...pair(['fail'], ['fail-soft'], 4.5),
  ...pair(['accent', 'warn', 'ok', 'fail', 'ok-full'], ['bg', 'bg2', 'surface'], 3),
  ...pair(['accent'], [...GREYS, 'accent-soft'], 3),
  ...pair(['edge'], ['bg', 'surface', 'surface2'], 3),
  // O âmbar cheio (a barra da pergunta, a marca e o ponto) sobre os fundos, e o «!» dentro da marca.
  ...pair(['warn-full'], [...GREYS, 'warn-soft'], 3),
  ...pair(['warn-ink'], ['warn-full'], 3),
]
// A exceção: no claro, o âmbar cheio do desenho aprovado fica entre 1,98 e 2,26 sobre os claros. A barra e a marca
// nunca são o único sinal: há sempre «!» e texto, no âmbar de texto (`--warn`), que passa. Cada par vale como piso,
// o contraste de hoje: não pode piorar. No escuro, todo par vale inteiro.
const AMBAR: Record<string, number> = {
  'claro:warn-full/bg': 2.03,
  'claro:warn-full/bg2': 2.25,
  'claro:warn-full/surface': 2.25,
  'claro:warn-full/surface2': 1.98,
  'claro:warn-full/mine': 1.99,
  'claro:warn-full/warn-soft': 2.0,
  'claro:warn-ink/warn-full': 2.25,
}

for (const [mode, v] of MODES) {
  test(`contraste: ${mode}`, () => {
    const short: string[] = []
    for (const [a, b, min] of PAIRS) {
      expect(v[a], `falta --${a}`).toMatch(/^#[0-9a-f]{6}$/i)
      expect(v[b], `falta --${b}`).toMatch(/^#[0-9a-f]{6}$/i)
      const r = ratio(v[a], v[b])
      if (r >= min || r >= (AMBAR[`${mode}:${a}/${b}`] ?? Infinity)) continue
      short.push(`${mode}:${a}/${b}: ${r.toFixed(2)} (mínimo ${min})`)
    }
    expect(short).toEqual([])
  })
}

test('o acento se distingue do verde, do âmbar e do vermelho no claro e no escuro', () => {
  const hue = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    const d = Math.max(r, g, b) - Math.min(r, g, b)
    const h = d === 0 ? 0 : Math.max(r, g, b) === r ? ((g - b) / d) % 6 : Math.max(r, g, b) === g ? (b - r) / d + 2 : (r - g) / d + 4
    return (h * 60 + 360) % 360
  }
  for (const [mode, v] of MODES)
    for (const state of ['ok', 'warn', 'fail']) {
      const d = Math.abs(hue(v.accent) - hue(v[state]))
      expect(Math.min(d, 360 - d), `${mode}: acento perto de --${state}`).toBeGreaterThan(30)
    }
})
