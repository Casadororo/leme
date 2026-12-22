// O movimento da tela. Quando a estrutura muda (`step`), mede onde cada peça estava e onde ficou, e anima a diferença:
// quem mudou de lugar anda, quem mudou de casa (da lateral para a conversa) voa por cima das duas, quem chegou aparece,
// quem saiu some. Só `transform`, `opacity` e `clip-path`; nada em laço.
//
// data-m      a identidade da peça (a mesma tarefa, onde quer que esteja)
// data-home   a casa dela (lateral, conversa, ficha): se muda, ela voa
// data-voa    a parte dela que voa, quando a peça inteira é larga demais
// data-from   de quem ela nasce quando é nova (o trabalho nasce da mensagem que o pediu)
// data-sec    a lista da lateral em que ela está: quem troca de lista aparece na nova, sem passar por cima das outras
import { Component, createRef, type ReactNode } from 'react'

type Was = { r: DOMRect; from: DOMRect; el: HTMLElement; home: string; sec: string; below: boolean; seen: boolean; voo?: HTMLElement }
type Props = { step: number; still: boolean; className: string; children: ReactNode }

const EASE = 'cubic-bezier(.2,.8,.2,1)'
/** Mais que isto voando de uma vez não se acompanha: os outros aparecem no lugar. */
const FLIGHTS = 4
const calm = matchMedia('(prefers-reduced-motion: reduce)')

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

export default class Mover extends Component<Props> {
  root = createRef<HTMLDivElement>()
  /** Quem está voando agora: se a tela muda no meio, a peça continua de onde o retrato estava. */
  flying = new Map<string, HTMLElement>()

  getSnapshotBeforeUpdate(prev: Props): Map<string, Was> | null {
    if (prev.step === this.props.step || this.props.still || calm.matches || document.hidden) return null
    const old = new Map<string, Was>()
    this.root.current?.querySelectorAll<HTMLElement>('[data-m]').forEach((el) => {
      const { m = '', home = '', sec = '' } = el.dataset
      const voo = this.flying.get(m)
      if (voo?.isConnected) {
        const r = voo.getBoundingClientRect()
        old.set(m, { r, from: r, el, home, sec: voo.classList.contains('sob') ? sec : '', below: true, seen: true, voo })
        return
      }
      const r = box(el)
      // A linha que ainda está aparecendo conta como nova: nada a move do meio do caminho.
      const seen = inSight(el, r) && (!sec || +getComputedStyle(el).opacity >= 0.1)
      old.set(m, { r, from: el.querySelector('[data-voa]')?.getBoundingClientRect() ?? r, el, home, sec, below: !!el.closest('.meio'), seen })
    })
    return old
  }

  componentDidUpdate(_p: Props, _s: unknown, old: Map<string, Was> | null) {
    const root = this.root.current
    if (!old || !root) return
    const els = Array.from(root.querySelectorAll<HTMLElement>('[data-m]')).filter((el) => !el.closest('.voo'))
    for (const el of els) for (const a of el.getAnimations()) if (a.id === 'm') a.cancel()
    for (const was of old.values()) was.voo?.remove()
    this.flying.clear()
    const zero = root.getBoundingClientRect()
    const now = els.map((el) => [el, el.getBoundingClientRect()] as const)
    const keys = new Set(els.map((el) => el.dataset.m!))
    for (const [el, r] of now) {
      const { m = '', home = '', sec = '', from } = el.dataset
      if (!inSight(el, r)) continue
      let was = old.get(m)
      const born = !was
      if (!was && from) was = from.split(' ').flatMap((k) => old.get(k) ?? []).find((x) => x.seen)
      if (sec && (!was?.seen || (!born && was.sec !== sec))) {
        // Na lateral, a linha nova espera as outras abrirem o lugar dela.
        el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, delay: 320, fill: 'backwards', easing: 'ease-out', id: 'm' })
        continue
      }
      if (!was?.seen) {
        el.animate([{ opacity: 0, transform: 'translateY(10px)' }, { opacity: 1, transform: 'none' }], { duration: 260, delay: 90, fill: 'backwards', easing: EASE, id: 'm' })
        continue
      }
      const voa = el.querySelector<HTMLElement>('[data-voa]')
      if (was.voo && voa) continue
      if (born || was.home !== home) {
        if (this.flying.size >= FLIGHTS) {
          el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 260, easing: 'ease-out', id: 'm' })
          continue
        }
        if (voa) el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 300, easing: 'ease-out', id: 'm' })
        this.flying.set(m, this.fly(root, zero, voa ?? el, voa ? voa.getBoundingClientRect() : r, was, !was.el.isConnected && !born, !!sec || !!was.sec))
        continue
      }
      const [dx, dy, grew] = [was.r.left - r.left, was.r.top - r.top, r.height - was.r.height]
      if (Math.abs(dx) + Math.abs(dy) < 1 && Math.abs(grew) < 6) continue
      const start: Keyframe = { transform: `translate(${dx}px,${dy}px)` }
      const end: Keyframe = { transform: 'none' }
      if (grew > 6) {
        start.clipPath = `inset(-8px -8px ${grew}px -8px round 12px)`
        end.clipPath = 'inset(-8px -8px -8px -8px round 12px)'
      }
      el.animate([start, end], { duration: 340, easing: EASE, id: 'm' })
    }
    // Quem saiu da tela some no lugar em que estava; da lateral, some sem deixar rastro sob as linhas que sobem.
    for (const [k, was] of old) if (!keys.has(k) && was.seen && !was.sec && !was.el.isConnected) this.ghost(root, zero, was.el, was.r, [{ opacity: 1 }, { opacity: 0 }], 110, was.below ? 'voo sob' : 'voo')
  }

  /** A peça vai de uma casa à outra por cima de tudo: um retrato dela voa, e a de verdade aparece quando ele pousa. */
  fly(root: HTMLElement, zero: DOMRect, el: HTMLElement, r: DOMRect, was: Was, gone: boolean, side: boolean) {
    const ms = 460
    const [dx, dy] = [was.from.left - r.left, was.from.top - r.top]
    const cut = `inset(0 ${Math.max(0, r.width - was.from.width)}px ${Math.max(0, r.height - was.from.height)}px 0 round 14px)`
    const voo = this.ghost(
      root,
      zero,
      el.cloneNode(true) as HTMLElement,
      r,
      [
        { transform: `translate(${dx}px,${dy}px)`, clipPath: cut, opacity: side ? 1 : 0.35 },
        { opacity: 1, offset: 0.15 },
        { transform: 'none', clipPath: 'inset(-12px -12px -12px -12px round 14px)', opacity: 1 },
      ],
      ms,
      side ? 'voo anda sob' : 'voo anda',
    )
    if (gone) this.ghost(root, zero, was.el, was.r, [{ opacity: 1 }, { opacity: 0 }], 110)
    if (el.dataset.sec) el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, delay: 320, fill: 'backwards', easing: 'ease-out', id: 'm' })
    else el.animate([{ opacity: 0 }, { opacity: 0 }], { duration: ms, id: 'm' })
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
      <div ref={this.root} className={this.props.className}>
        {this.props.children}
      </div>
    )
  }
}
