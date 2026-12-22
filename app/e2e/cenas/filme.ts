// Os movimentos do app e da página, lado a lado. Os dois movem as peças com `Element.animate`: `espia` anota cada chamada
// (quem, de onde, quanto tempo, com que curva) e a segura parada, e `quadros` põe todas no mesmo instante, para a foto.
import type { Page } from '@playwright/test'

export type Mov = { jeito: 'voa' | 'anda' | 'aparece' | 'surge' | 'some' | 'texto sobe'; peca: string; texto: string; dx: number; dy: number; ms: number; espera: number; curva: string }
export type DifMov = { peca: string; jeito: string; que: string; pagina: string; app: string }

type Janela = { __mov: Mov[]; __gela: boolean; __ritmo: number[] | null }

/** Roda dentro da página, antes dela. */
export function espia() {
  const w = window as unknown as Janela
  Object.assign(w, { __mov: [], __gela: false, __ritmo: null })
  const real = Element.prototype.animate
  Element.prototype.animate = function (this: HTMLElement, frames, opts) {
    const a = real.call(this, frames, opts)
    const f = (Array.isArray(frames) ? frames : []) as Keyframe[]
    const o = (typeof opts === 'object' ? opts : { duration: opts }) as KeyframeAnimationOptions
    if (w.__gela) a.pause()
    const m = String(f[0]?.transform ?? '').match(/-?[\d.]+(?=px)/g)?.map(Number) ?? []
    const [dx, dy] = m.length > 1 ? m : [0, m[0] ?? 0]
    const fades = f[0]?.opacity !== undefined
    // O retrato já não tem o nome da peça: a de verdade o dá, ao se apagar enquanto ele voa.
    if (fades && f[0].opacity === 0 && f.at(-1)?.opacity === 0) {
      const last = w.__mov.filter((x) => x.jeito === 'voa').at(-1)
      if (last) last.peca = this.closest<HTMLElement>('[data-m]')?.dataset.m ?? ''
      return a
    }
    const portrait = this.classList.contains('voo')
    const jeito = portrait ? (f[0]?.transform ? 'voa' : 'some') : !this.dataset.m ? (f[0]?.transform && !fades ? 'texto sobe' : 'surge') : f[0]?.transform ? (fades ? 'aparece' : 'anda') : 'surge'
    const texto = (this.textContent ?? '').replace(/\s+/g, ' ').trim().slice(0, 40)
    w.__mov.push({ jeito, peca: this.closest<HTMLElement>('[data-m]')?.dataset.m ?? '', texto, dx, dy, ms: Number(o.duration ?? 0), espera: Number(o.delay ?? 0), curva: String(o.easing ?? 'linear') })
    return a
  }
  // O tempo entre um quadro e o seguinte, só enquanto algo se move.
  let last = 0
  const tick = (now: number) => {
    const moving = w.__ritmo && document.getAnimations().some((a) => a.playState === 'running' && a.effect?.getComputedTiming().endTime !== Infinity)
    if (moving && last) w.__ritmo!.push(now - last)
    last = moving ? now : 0
    requestAnimationFrame(tick)
  }
  requestAnimationFrame(tick)
}

const finitas = `document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity)`

export const gela = (p: Page, on: boolean) => p.evaluate((x) => void ((window as unknown as Janela).__gela = x), on)
export const movs = (p: Page): Promise<Mov[]> => p.evaluate(() => (window as unknown as Janela).__mov)
/** Todas as animações em curso no instante `ms` delas. */
export const noInstante = (p: Page, ms: number) => p.evaluate(`${finitas}.forEach((a) => { a.pause(); a.currentTime = Math.min(${ms}, Number(a.effect.getComputedTiming().endTime) - 0.01) })`)
export const termina = (p: Page) => p.evaluate(`${finitas}.forEach((a) => a.finish())`)
export const ritmo = (p: Page, on: boolean): Promise<number[]> =>
  p.evaluate((x) => {
    const w = window as unknown as Janela
    const was = w.__ritmo ?? []
    w.__ritmo = x ? [] : null
    return was
  }, on)

/** O que cada peça faz de diferente nos dois lados, na ordem em que faz. O caminho só conta acima de 12 px: a altura do que
 * está em volta muda de um lado para o outro. */
export function comparaMovs(pagina: Mov[], app: Mov[]): DifMov[] {
  const out: DifMov[] = []
  const by = (ms: Mov[]) => {
    const g = new Map<string, Mov[]>()
    for (const m of ms) {
      const k = m.jeito === 'texto sobe' ? 'texto sobe|' : `${m.jeito}|${m.peca || m.texto}`
      g.set(k, [...(g.get(k) ?? []), m])
    }
    return g
  }
  const [p, a] = [by(pagina), by(app)]
  for (const k of new Set([...p.keys(), ...a.keys()])) {
    const [n, m] = [p.get(k) ?? [], a.get(k) ?? []]
    const [jeito] = k.split('|')
    const nome = `${k.split('|')[1]} «${(n[0] ?? m[0]).texto}»`
    if (!n.length || !m.length || (jeito !== 'texto sobe' && n.length !== m.length)) out.push({ peca: nome, jeito, que: 'quantas vezes', pagina: String(n.length), app: String(m.length) })
    for (let i = 0; i < Math.min(n.length, m.length, jeito === 'texto sobe' ? 1 : Infinity); i++) {
      const [x, y] = [n[i], m[i]]
      if (x.ms !== y.ms || x.espera !== y.espera) out.push({ peca: nome, jeito, que: 'tempo (ms, espera)', pagina: `${x.ms}, ${x.espera}`, app: `${y.ms}, ${y.espera}` })
      if (x.curva.replace(/\s/g, '') !== y.curva.replace(/\s/g, '')) out.push({ peca: nome, jeito, que: 'curva', pagina: x.curva, app: y.curva })
      if (jeito !== 'texto sobe' && Math.abs(x.dx - y.dx) + Math.abs(x.dy - y.dy) > 12) out.push({ peca: nome, jeito, que: 'caminho', pagina: `${Math.round(x.dx)}, ${Math.round(x.dy)}`, app: `${Math.round(y.dx)}, ${Math.round(y.dy)}` })
    }
  }
  return out
}
