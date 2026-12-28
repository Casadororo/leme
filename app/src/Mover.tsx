// O movimento da tela. Quando a estrutura muda (`step`), mede onde cada peça estava e onde ficou, e anima a diferença:
// quem mudou de lugar anda, quem mudou de casa (da lateral para a conversa) voa por cima das duas, quem chegou aparece,
// quem saiu some. Só `transform`, `opacity` e `clip-path`; nada em laço.
//
// data-m      a identidade da peça (a mesma tarefa, onde quer que esteja)
// data-home   a casa dela (lateral, conversa, ficha): se muda, ela voa
// data-from   de quem ela nasce quando é nova (o trabalho nasce da mensagem que o pediu)
// data-era    a identidade que ela tinha antes (a resposta que terminou era a que se escrevia): continua de lá, sem voar
// data-sec    a lista da lateral em que ela está: quem troca de lista aparece na nova, sem passar por cima das outras
import { Component, createContext, createRef, type ReactNode } from 'react'

type Was = { r: DOMRect; el: HTMLElement; home: string; sec: string; below: boolean; /** Está à vista, ainda que mal tenha começado a aparecer. */ here: boolean; seen: boolean; voo?: HTMLElement }
type Props = {
  /** Outro valor: a estrutura mudou. */
  step: string
  still: boolean
  /** Põe a rolagem no lugar antes de se medir onde cada peça ficou. */
  settle: () => void
  className: string
  children: ReactNode
}

/** Avisa que uma peça muda de forma por conta própria (o cartão que vira uma linha), junto com a mudança dela. */
export const Moves = createContext<() => void>(() => {})

export const EASE = 'cubic-bezier(.2,.8,.2,1)'
/** As mesmas durações do CSS (`themes.css`): o que reage ao toque ou some, o que entra, o que anda e o que voa. */
export const MS = { toque: 150, entra: 260, anda: 340, voa: 460 }
/** Mais que isto voando de uma vez não se acompanha: os outros aparecem no lugar. */
const FLIGHTS = 4
export const calm = matchMedia('(prefers-reduced-motion: reduce)')

/** O retângulo que se vê: cortado pela rolagem em que a peça está. */
const inSight = (el: HTMLElement, r: DOMRect) => {
  const box = el.closest('[data-rola]')?.getBoundingClientRect()
  return r.width > 0 && r.height > 0 && (!box || (r.bottom > box.top + 2 && r.top < box.bottom - 2))
}

/** Quanto do pé de uma linha ainda está cortado pela animação em curso: a altura que se vê é a medida menos isto. */
const hidden = (el: HTMLElement) => {
  const cut = /inset\(([^)]*?)(?: round|\))/.exec(getComputedStyle(el).clipPath)?.[1].split(' ')
  return cut ? Math.max(0, parseFloat(cut[2] ?? cut[0])) : 0
}

/** A linha da lateral no tamanho em que se vê agora. */
const box = (el: HTMLElement) => {
  const r = el.getBoundingClientRect()
  return el.dataset.sec ? new DOMRect(r.x, r.y, r.width, r.height - hidden(el)) : r
}

export default class Mover extends Component<Props, { nudges: number }> {
  state = { nudges: 0 }
  nudge = () => this.setState((s) => ({ nudges: s.nudges + 1 }))
  root = createRef<HTMLDivElement>()
  /** Quem está voando agora: se a tela muda no meio, a peça continua de onde o retrato estava. */
  flying = new Map<string, HTMLElement>()
  /** Para onde cada peça em movimento vai. */
  to = new WeakMap<HTMLElement, DOMRect>()

  /** Anima a peça até onde ela ficou. */
  go(el: HTMLElement, r: DOMRect, frames: Keyframe[], timing: KeyframeAnimationOptions) {
    this.to.set(el, r)
    return el.animate(frames, { ...timing, id: 'm' })
  }

  getSnapshotBeforeUpdate(prev: Props, was: { nudges: number }): Map<string, Was> | null {
    if ((prev.step === this.props.step && was.nudges === this.state.nudges) || prev.still || this.props.still || calm.matches || document.hidden) return null
    const old = new Map<string, Was>()
    this.root.current?.querySelectorAll<HTMLElement>('[data-m]').forEach((el) => {
      const { m = '', home = '', sec = '' } = el.dataset
      const voo = this.flying.get(m)
      if (voo?.isConnected) {
        const r = voo.getBoundingClientRect()
        old.set(m, { r, el, home, sec, below: true, here: true, seen: true, voo })
        return
      }
      const r = box(el)
      // A linha que ainda está aparecendo conta como nova: nada a move do meio do caminho.
      const here = inSight(el, r)
      const seen = here && (!sec || +getComputedStyle(el).opacity >= 0.1)
      old.set(m, { r, el, home, sec, below: !!el.closest('.meio'), here, seen })
    })
    return old
  }

  componentDidUpdate(_p: Props, _s: unknown, old: Map<string, Was> | null) {
    const root = this.root.current
    if (!old || !root) return
    const els = Array.from(root.querySelectorAll<HTMLElement>('[data-m]')).filter((el) => !el.closest('.voo'))
    const under = new Map<HTMLElement, { a: Animation; t: Animation['currentTime'] }>()
    for (const el of els) {
      for (const a of el.getAnimations()) {
        if (a.id !== 'm') continue
        under.set(el, { a, t: a.currentTime })
        a.cancel()
      }
    }
    for (const col of Array.from(root.querySelectorAll('.column'))) for (const a of col.getAnimations()) if (a.id === 'm') a.cancel()
    this.props.settle()
    const zero = root.getBoundingClientRect()
    const now = els.map((el) => [el, el.getBoundingClientRect()] as const)
    const keys = new Set(els.map((el) => el.dataset.m!))
    // Quem já era outra peça continua de onde ela estava, e o que vier com a identidade antiga é novo.
    for (const el of els) {
      const { m = '', era } = el.dataset
      const was = era && !old.has(m) && old.get(era)
      if (!was) continue
      old.delete(era)
      old.set(m, was)
    }
    // O quanto cada peça que desliza leva consigo o que está dentro dela: a de dentro anda só a diferença.
    const rides = new Map<Element, [number, number]>()
    // Quem já ia para onde ficou segue o caminho dele, sem recomeçar.
    const going = new Set<HTMLElement>()
    for (const [el, r] of now) {
      const [run, to] = [under.get(el), this.to.get(el)]
      if (!run || !to || Math.abs(to.x - r.x) + Math.abs(to.y - r.y) + Math.abs(to.width - r.width) + Math.abs(to.height - r.height) > 2) continue
      run.a.play()
      run.a.currentTime = run.t
      going.add(el)
      const at = el.getBoundingClientRect()
      rides.set(el, [at.left - r.left, at.top - r.top])
    }
    if (!Array.from(going).some((el) => el.dataset.m === 'folha')) root.querySelector('.folha')?.classList.remove('sobra')
    const kept = new Set(Array.from(going, (el) => el.dataset.m!))
    for (const [m, voo] of this.flying) {
      if (kept.has(m)) continue
      voo.remove()
      this.flying.delete(m)
    }
    const carried = (el: HTMLElement) => {
      for (let p = el.parentElement?.closest('[data-m]'); p; p = p.parentElement?.closest('[data-m]')) {
        const by = rides.get(p)
        if (by) return by
      }
      return [0, 0]
    }
    for (const [el, r] of now) {
      const { m = '', home = '', sec = '', from } = el.dataset
      if (going.has(el) || !inSight(el, r)) continue
      let was = old.get(m)
      const born = !was
      // O que se escreve na ficha sai da caixa dela, e não da caixa da conversa.
      const out = el.closest('.ficha') ? from?.replace(/^caixa$/, 'caixa-lado') : from
      if (!was && out) was = out.split(' ').flatMap((k) => old.get(k) ?? []).find((x) => x.here)
      const known = born ? !!was : was!.seen
      if (sec && (!known || (!born && was!.sec !== sec))) {
        // Na lateral, a linha nova espera as outras abrirem o lugar dela. A que troca de lista não sobe: ela já estava ali.
        if (known) this.go(el, r, [{ opacity: 0 }, { opacity: 1 }], { duration: MS.entra, delay: 320, fill: 'backwards', easing: 'ease-out' })
        else this.go(el, r, [{ opacity: 0, transform: 'translateY(10px)' }, { opacity: 1, transform: 'none' }], { duration: MS.entra, delay: 240, fill: 'backwards', easing: EASE })
        continue
      }
      if (!was || !known) {
        this.go(el, r, [{ opacity: 0, transform: 'translateY(10px)' }, { opacity: 1, transform: 'none' }], { duration: MS.entra, delay: 90, fill: 'backwards', easing: EASE })
        continue
      }
      if (born || was.home !== home) {
        if (this.flying.size >= FLIGHTS) {
          this.go(el, r, [{ opacity: 0 }, { opacity: 1 }], { duration: MS.entra, easing: 'ease-out' })
          continue
        }
        this.flying.set(m, this.fly(root, zero, el, r, was, !was.el.isConnected && !born))
        continue
      }
      const [ux, uy] = carried(el)
      const [ax, ay] = [was.r.left - r.left, was.r.top - r.top]
      const [dx, dy, grew] = [ax - ux, ay - uy, r.height - was.r.height]
      if (Math.abs(ax) + Math.abs(ay) >= 1) rides.set(el, [ax, ay])
      else if (ux || uy) rides.set(el, [0, 0])
      if (Math.abs(dx) + Math.abs(dy) < 1 && Math.abs(grew) < 6) continue
      const start: Keyframe = { transform: `translate(${dx}px,${dy}px)` }
      const end: Keyframe = { transform: 'none' }
      if (grew > 6) {
        start.clipPath = `inset(-8px -8px ${grew}px -8px round 12px)`
        end.clipPath = 'inset(-8px -8px -8px -8px round 12px)'
      }
      const run = this.go(el, r, [start, end], { duration: MS.anda, easing: EASE })
      if (m === 'folha' && dx < 0) {
        el.style.setProperty('--sobra', `${-dx}px`)
        el.classList.add('sobra')
        run.onfinish = () => el.classList.remove('sobra')
      }
    }
    // Quem saiu da tela some no lugar em que estava; da lateral, some sem deixar rastro sob as linhas que sobem.
    for (const [k, was] of old) if (!keys.has(k) && was.seen && !was.sec && !was.el.isConnected) this.ghost(root, zero, was.el, was.r, [{ opacity: 1 }, { opacity: 0 }], MS.toque, was.below ? 'voo sob' : 'voo')
  }

  /** A peça vai de uma casa à outra por cima de tudo: um retrato dela voa, e a de verdade aparece quando ele pousa. */
  fly(root: HTMLElement, zero: DOMRect, el: HTMLElement, r: DOMRect, was: Was, gone: boolean) {
    const ms = MS.voa
    const [dx, dy] = [was.r.left - r.left, was.r.top - r.top]
    const cut = `inset(0 ${Math.max(0, r.width - was.r.width)}px ${Math.max(0, r.height - was.r.height)}px 0 round 14px)`
    const voo = this.ghost(
      root,
      zero,
      el.cloneNode(true) as HTMLElement,
      r,
      [
        { transform: `translate(${dx}px,${dy}px)`, clipPath: cut, opacity: 0.35 },
        { opacity: 1, offset: 0.15 },
        { transform: 'none', clipPath: 'inset(-12px -12px -12px -12px round 14px)', opacity: 1 },
      ],
      ms,
      'voo anda',
    )
    if (gone) this.ghost(root, zero, was.el, was.r, [{ opacity: 1 }, { opacity: 0 }], MS.toque)
    this.go(el, r, [{ opacity: 0 }, { opacity: 0 }], { duration: ms })
    return voo
  }

  ghost(root: HTMLElement, zero: DOMRect, el: HTMLElement, r: DOMRect, frames: Keyframe[], duration: number, name = 'voo') {
    const at = document.createElement('div')
    at.className = name
    at.setAttribute('aria-hidden', 'true')
    at.inert = true
    Object.assign(at.style, { left: `${r.left - zero.left}px`, top: `${r.top - zero.top}px`, width: `${r.width}px`, height: `${r.height}px` })
    // O retrato não é a peça: sem identidade, sem id repetido e sem nada que um teste ou um leitor de tela ache em dobro.
    for (const x of [el, ...Array.from(el.querySelectorAll<HTMLElement>('[data-m], [data-testid], [id]'))]) for (const a of ['data-m', 'data-testid', 'id']) x.removeAttribute(a)
    Object.assign(el.style, { width: '100%', height: '100%', margin: '0', maxWidth: 'none', position: 'relative', left: '0', right: 'auto', top: '0', transform: 'none' })
    at.append(el)
    root.append(at)
    const off = () => at.remove()
    at.animate(frames, { duration, easing: EASE, fill: 'both' }).finished.then(off, off)
    return at
  }

  render() {
    return (
      <Moves.Provider value={this.nudge}>
        <div ref={this.root} className={this.props.className}>
          {this.props.children}
        </div>
      </Moves.Provider>
    )
  }
}
