// A rolagem da conversa: os três modos de leitura e o botão que conta o que chegou fora da vista.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type UIEvent } from 'react'
import type { Item } from './chat'
import { calm } from './Mover'

/** Onde a rolagem chega ao fim, pelo desenho: uma peça em movimento estica o `scrollHeight` e levaria a rolagem junto. */
const bottom = (el: HTMLElement) => {
  const col = el.firstElementChild as HTMLElement
  return Math.max(0, col.offsetTop + col.offsetHeight - el.clientHeight)
}
export const near = (el: HTMLElement) => bottom(el) - el.scrollTop < 40

/** Vai ao fim. `soft`: a linha nova do texto que chega empurra o resto em vez de saltar; mais que umas linhas de uma vez
 * (uma peça que chegou, que o `Mover` já anima), não. */
export function toEnd(el: HTMLElement, soft = false) {
  const was = el.scrollTop
  el.scrollTop = bottom(el)
  const up = el.scrollTop - was
  if (!soft || up <= 0 || up > 120 || calm.matches || document.hidden) return
  const col = el.firstElementChild!
  const y = new DOMMatrix(getComputedStyle(col).transform).m42
  for (const a of col.getAnimations()) if (a.id === 'm') a.cancel()
  col.animate([{ transform: `translateY(${y + up}px)` }, { transform: 'none' }], { duration: 220, easing: 'ease-out', id: 'm' })
}

/** Os três modos de leitura (`Reading`): `no-fim` segue o fim só se o operador estava nele; `sempre`
 * vai ao fim a cada coisa nova; `no-lugar` nunca anda sozinho. Fora do fim, o que chegou conta no
 * botão «N novas ↓». O texto que chega palavra por palavra é coisa nova, e a mensagem do próprio
 * operador sempre leva ao fim. `count` é quanto há na conversa (as linhas e o que está sendo escrito):
 * o que passa do que o operador viu no fim são as novas. */
export function useReading(mode: string, shown: Item[], count: number, partial: Record<string, string>, live: Record<string, unknown>) {
  const talk = useRef<HTMLDivElement>(null)
  // Segue o fim: o operador está nele e não rolou para cima. Um bloco alto que o navegador só desenha
  // ao aparecer (content-visibility) cresce depois da rolagem e a afasta do fim sem ser o operador:
  // só rolar para cima deixa de seguir.
  const follow = useRef(true)
  const lastTop = useRef(0)
  // O operador mandou uma mensagem: quando ela aparecer (uma mensagem dele a mais na conversa), a
  // conversa vai ao fim, em qualquer modo.
  const mine = shown.filter((it) => it.k === 'mine').length
  const mines = useRef(mine)
  mines.current = mine
  const jump = useRef<number | null>(null)
  const seen = useRef(0)
  const counted = useRef(count)
  counted.current = count
  const modeRef = useRef(mode)
  modeRef.current = mode
  const [news, setNews] = useState(0)
  const end = useCallback(() => {
    const el = talk.current
    if (!el) return
    follow.current = true
    seen.current = counted.current
    setNews(0)
    // O que o navegador só desenha ao aparecer (content-visibility) cresce no caminho e afasta o fim:
    // vai de novo, quadro a quadro, até chegar, ou até o operador rolar para cima.
    let n = 0
    const go = () => {
      toEnd(el)
      requestAnimationFrame(() => follow.current && !near(el) && n++ < 30 && go())
    }
    go()
  }, [])
  // Pelo tamanho, e não pela mensagem: um cartão ou os passos abertos crescem depois de chegar, e o
  // texto aparece aos poucos (`Paced`).
  useEffect(() => {
    const el = talk.current
    if (!el?.firstElementChild) return
    const grow = new ResizeObserver(() => {
      if (follow.current && modeRef.current !== 'no-lugar') toEnd(el, true)
    })
    grow.observe(el.firstElementChild)
    grow.observe(el) // a caixa que cresce encolhe a conversa
    return () => grow.disconnect()
  }, [])
  // Coisa nova: a linha que chegou, o pedaço de texto, o passo do pensamento. Seguir o fim é do
  // observador de tamanho, que roda depois de o navegador entregar a rolagem do operador: rolar aqui,
  // na hora em que a mensagem chega, desfaria a rolagem para cima que ainda não virou evento.
  useLayoutEffect(() => {
    const el = talk.current
    if (!el) return
    // A conversa recomeça (o núcleo religou, `/clear`): volta a seguir o fim. O navegador leva a rolagem ao alto quando
    // ela esvazia, e isso não é o operador rolando para cima.
    if (shown.length === 0) {
      follow.current = true
      lastTop.current = 0
      seen.current = 0
      return setNews(0)
    }
    if (jump.current !== null && mine > jump.current) {
      jump.current = null
      return end()
    }
    if (mode === 'sempre') return end()
    if (follow.current && mode === 'no-fim') {
      seen.current = counted.current
      return
    }
    // Parado: o que chegou fica abaixo e entra no botão, se ficou fora da vista.
    if (!near(el)) setNews(Math.max(1, counted.current - seen.current))
    else seen.current = counted.current
  }, [shown, partial, live, mode, end, mine])
  const scroll = useCallback((e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget
    if (near(el)) {
      follow.current = true
      seen.current = counted.current
      setNews(0)
    } else if (el.scrollTop < lastTop.current) follow.current = false
    lastTop.current = el.scrollTop
  }, [])
  // Antes de o `Mover` medir onde as peças ficaram. A rolagem para cima que ainda não virou evento vale.
  const settle = useCallback(() => {
    const el = talk.current
    if (el && follow.current && modeRef.current !== 'no-lugar' && el.scrollTop >= lastTop.current - 1) toEnd(el)
  }, [])
  const sent = useCallback(() => {
    jump.current = mines.current
  }, [])
  return { talk, sent, scroll, settle, news, toEnd: end }
}

/** O cartão está inteiro à vista na conversa? Se está fora dela, a conversa rola até ele; se um painel ou a ficha o cobre,
 * nem que seja um canto, ele não foi lido. Num mais alto que a tela, o
 * que conta são os botões, no fim dele. A folga é menor que a margem de dentro do cartão: um pixel cortado
 * na borda não esconde nada, e não gasta uma tecla. */
export function inView(selector: string): 'inteiro' | 'fora' | 'coberto' {
  const el = document.querySelector(`.column ${selector}`)
  const home = el?.closest('.talk')
  if (!el || !home) return 'fora'
  const talk = home.getBoundingClientRect()
  const box = el.getBoundingClientRect()
  const tall = box.height > talk.height
  if (box.bottom <= talk.bottom + 8 && (tall ? box.bottom > talk.top : box.top >= talk.top - 8)) return covered(home, box) ? 'coberto' : 'inteiro'
  el.scrollIntoView({ block: tall ? 'end' : 'center' })
  return 'fora'
}

/** Algo por cima da conversa esconde parte deste retângulo? Olha uma grade de pontos, de borda a borda. */
function covered(home: Element, box: DOMRect): boolean {
  const talk = home.getBoundingClientRect()
  const [top, bottom] = [Math.max(box.top, talk.top) + 8, Math.min(box.bottom, talk.bottom) - 8]
  for (let i = 0; i <= 8; i++) {
    for (let j = 0; j <= 8; j++) {
      const hit = document.elementFromPoint(box.left + 8 + ((box.width - 16) * i) / 8, top + ((bottom - top) * j) / 8)
      if (!home.contains(hit)) return true
    }
  }
  return false
}
