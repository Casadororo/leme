// Os movimentos do app e da página, lado a lado. Os dois movem as peças com `Element.animate`: `espia` anota cada chamada
// (quem, de onde, quanto tempo, com que curva) e a segura parada, e `quadros` põe todas no mesmo instante, para a foto.
import type { Page } from '@playwright/test'

/** `quadros`: o que cada quadro da animação muda, sem os números do lugar. `at`: o segundo do roteiro. */
export type Mov = { jeito: 'voa' | 'anda' | 'aparece' | 'surge' | 'some' | 'texto sobe' | 'estilo'; peca: string; texto: string; dx: number; dy: number; ms: number; espera: number; curva: string; quadros: string; at: number }
export type DifMov = { peca: string; jeito: string; que: string; pagina: string; app: string }

type Janela = { __mov: Mov[]; __gela: boolean; __ritmo: number[] | null; __at: number }

/** Roda dentro da página, antes dela. */
export function espia() {
  const w = window as unknown as Janela
  Object.assign(w, { __mov: [], __gela: false, __ritmo: null, __at: 0 })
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
    w.__mov.push({ jeito, peca: this.closest<HTMLElement>('[data-m]')?.dataset.m ?? '', texto, dx, dy, ms: Number(o.duration ?? 0), espera: Number(o.delay ?? 0), curva: String(o.easing ?? 'linear'), quadros: f.map((k) => ['opacity', 'offset'].filter((p) => k[p] !== undefined).map((p) => `${p} ${k[p]}`).concat(k.clipPath ? 'recorte' : [], k.transform && k.transform !== 'none' ? 'lugar' : []).join(', ')).join(' → '), at: w.__at })
    return a
  }
  // As transições e as animações do CSS: o elemento se conhece pela classe, que os dois lados dão igual.
  const css = (e: TransitionEvent | AnimationEvent) => {
    const el = e.target as HTMLElement
    if (!(el instanceof Element)) return
    const prop = 'propertyName' in e ? e.propertyName : e.animationName
    const mine = el.getAnimations().find((x) => (x as CSSTransition).transitionProperty === prop || (x as CSSAnimation).animationName === prop)
    const t = mine?.effect?.getComputedTiming()
    if (t && t.endTime !== Infinity) w.__mov.push({ jeito: 'estilo', peca: '', texto: `.${el.classList[0] ?? el.tagName.toLowerCase()} ${prop}`, dx: 0, dy: 0, ms: Number(t.duration), espera: Number(t.delay), curva: String(t.easing), quadros: '', at: w.__at })
  }
  document.addEventListener('transitionrun', css, true)
  document.addEventListener('animationstart', css, true)
  // O tempo entre um quadro e o seguinte, só enquanto algo se move.
  let last = 0
  const tick = (now: number) => {
    const moving = w.__ritmo && document.getAnimations().some((a) => a.playState === 'running' && a.effect?.getComputedTiming().endTime !== Infinity)
    // O quadro que abre o movimento também conta: é nele que a tela mede tudo.
    if (moving && last) w.__ritmo!.push(now - last)
    last = now
    requestAnimationFrame(tick)
  }
  requestAnimationFrame(tick)
}

const finitas = `document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity)`

export const gela = (p: Page, on: boolean) => p.evaluate((x) => void ((window as unknown as Janela).__gela = x), on)
export const segundo = (p: Page, at: number) => p.evaluate((x) => void ((window as unknown as Janela).__at = x), at)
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
 * está em volta muda de um lado para o outro. Do CSS, conta se existe e o tempo; quantas vezes depende de cada tela. */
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
    const jeito = (n[0] ?? m[0]).jeito
    const nome = `${k.slice(jeito.length + 1)} «${(n[0] ?? m[0]).texto}»`
    const dif = (que: string, pagina: string, app: string) => out.push({ peca: nome, jeito, que, pagina, app })
    // O texto sobe a cada linha que chega: um pedaço a mais ou a menos não se vê.
    const slack = jeito === 'texto sobe' ? Math.max(2, n.length * 0.2) : jeito === 'estilo' ? Infinity : 0
    if (!n.length || !m.length || Math.abs(n.length - m.length) > slack) dif('quantas vezes', String(n.length), String(m.length))
    const seen = new Set<string>()
    for (let i = 0; i < Math.min(n.length, m.length); i++) {
      const [x, y] = [n[i], m[i]]
      const say = (que: string, a: string, b: string) => {
        if (a !== b && !seen.has(que + a + b)) seen.add(que + a + b), dif(que, a, b)
      }
      say('tempo (ms, espera)', `${x.ms}, ${x.espera}`, `${y.ms}, ${y.espera}`)
      say('curva', x.curva.replace(/\s/g, ''), y.curva.replace(/\s/g, ''))
      if (jeito === 'estilo' || jeito === 'texto sobe') continue
      say('quadros', x.quadros, y.quadros)
      if (n.length === m.length && Math.abs(x.at - y.at) > 0.3) dif('segundo do roteiro', x.at.toFixed(1), y.at.toFixed(1))
      if (Math.abs(x.dx - y.dx) + Math.abs(x.dy - y.dy) > 12) dif('caminho', `${Math.round(x.dx)}, ${Math.round(x.dy)}`, `${Math.round(y.dx)}, ${Math.round(y.dy)}`)
    }
  }
  return out
}
