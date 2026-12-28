// A rolagem da conversa: os três modos de leitura e o botão que conta o que chegou fora da vista.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type UIEvent } from 'react'
import type { Item } from './chat'
import { calm, EASE, MS } from './Mover'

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
  col.animate([{ transform: `translateY(${Math.round(y + up)}px)` }, { transform: 'none' }], { duration: MS.entra, easing: EASE, id: 'm' })
}

/** Quantas linhas a conversa desenha de uma vez. Uma longa mostra só o fim, e as de antes entram, mais este tanto, quando
 * a rolagem chega perto do alto. */
const SPAN = 100

/** Os três modos de leitura (`Reading`): `no-fim` segue o fim só se o operador estava nele; `sempre`
 * vai ao fim a cada coisa nova; `no-lugar` nunca anda sozinho. Fora do fim, o que chegou conta no
 * botão «N novas ↓». O texto que chega palavra por palavra é coisa nova, e a mensagem do próprio
 * operador sempre leva ao fim. `count` é quanto há na conversa (as linhas e o que está sendo escrito):
 * o que passa do que o operador viu no fim são as novas. `keys`: a identidade de cada linha da conversa; `from`, a
 * primeira que se desenha. */
export function useReading(mode: string, shown: Item[], keys: (string | null)[], count: number, partial: Record<string, string>, live: Record<string, unknown>) {
  const talk = useRef<HTMLDivElement>(null)
  // Segue o fim: o operador está nele e não rolou para cima. O texto que cresce depois da rolagem a afasta do fim sem
  // ser o operador: só rolar para cima deixa de seguir.
  const follow = useRef(true)
  const lastTop = useRef(0)
  /** O menor fim que a conversa teve desde o último aviso de rolagem: até ele, quem puxa a rolagem é o navegador, porque a
   * conversa encolheu, e não o operador. */
  const low = useRef(Infinity)
  /** Subiu além do que o navegador puxou: foi o operador. */
  const rose = (el: HTMLElement) => el.scrollTop < Math.min(lastTop.current, low.current - 1)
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
  /** Vai ao fim. O que a tela rola não conta como o operador subindo. */
  const down = useCallback((el: HTMLElement, soft = false) => {
    toEnd(el, soft)
    lastTop.current = el.scrollTop
    low.current = Infinity
  }, [])
  const end = useCallback(() => {
    follow.current = true
    seen.current = counted.current
    setNews(0)
    if (talk.current) down(talk.current)
  }, [down])

  // A primeira linha desenhada, pela identidade: o que chega ou sai não a troca. Vazia, a conversa inteira. Só quem está
  // no fim perde as de cima, que ninguém vê, e nunca com um texto em edição nelas: o rascunho iria junto.
  const first = useRef<string | null>(null)
  const [, redraw] = useState(0)
  /** A primeira linha com identidade a partir de `i`. */
  const at = (i: number) => {
    while (i > 0 && i < keys.length && keys[i] === null) i++
    return Math.max(0, i)
  }
  const were = useRef(keys)
  /** Quantas linhas havia quando as de antes entraram: só o que chega depois as tira. */
  const asked = useRef(0)
  // A primeira pode sair da conversa (o começo de um trabalho que terminou): vale a seguinte que ficou.
  if (first.current && !keys.includes(first.current)) first.current = were.current.slice(were.current.indexOf(first.current)).find((k) => k !== null && keys.includes(k)) ?? null
  were.current = keys
  let from = first.current === '' ? 0 : first.current === null ? -1 : keys.indexOf(first.current)
  const long = keys.length - from > 2 * SPAN && keys.length !== asked.current && mode !== 'no-lugar'
  if (from < 0 || (long && follow.current && talk.current && near(talk.current) && !talk.current.querySelector('[data-edicao], .livre button'))) {
    from = at(keys.length - SPAN)
  }
  first.current = from ? keys[from] : ''
  // Quem não segue o fim tem a linha que lê parada, chegue o que chegar em cima dela: as mensagens de antes, ou a resposta
  // que entra embaixo de outra mensagem. A rolagem anda o tanto que a primeira peça à vista andou.
  const seat = useRef<[HTMLElement, number][]>([])
  const mark = useCallback((el: HTMLElement) => {
    const kids = Array.from(el.firstElementChild!.children) as HTMLElement[]
    const i = kids.findIndex((k) => k.offsetTop + k.offsetHeight > el.scrollTop)
    seat.current = i < 0 ? [] : kids.slice(i).map((k) => [k, k.offsetTop])
  }, [])
  const hold = useCallback(() => {
    const el = talk.current
    if (el) low.current = Math.min(low.current, bottom(el))
    // A que se lia pode ter dado lugar a outra (o texto que terminou de chegar): vale a seguinte.
    const kept = el && seat.current.find(([k]) => k.isConnected)
    if (kept && kept[0].offsetTop !== kept[1]) {
      // O que encolheu acima mais do que faltava para o fim: o navegador já puxou a rolagem, e a conta parte de antes dele.
      el.scrollTop = (el.scrollTop >= bottom(el) - 1 ? Math.max(el.scrollTop, lastTop.current) : el.scrollTop) + kept[0].offsetTop - kept[1]
      lastTop.current = el.scrollTop
    }
    if (el && (!follow.current || modeRef.current === 'no-lugar')) mark(el)
    else seat.current = []
  }, [mark])
  useLayoutEffect(hold)
  const drawn = useRef(from)
  drawn.current = from
  const back = (i: number) => {
    if (!drawn.current || !talk.current) return
    first.current = i > 0 ? (keys[at(i)] ?? '') : ''
    asked.current = keys.length
    mark(talk.current)
    redraw((n) => n + 1)
  }
  const more = useRef(back)
  more.current = back
  // Pelo tamanho, e não pela mensagem: um cartão ou os passos abertos crescem depois de chegar, e o
  // texto aparece aos poucos (`Paced`).
  useEffect(() => {
    const el = talk.current
    if (!el?.firstElementChild) return
    const grow = new ResizeObserver(() => {
      if (follow.current && modeRef.current !== 'no-lugar') down(el, true)
      else hold()
      // Pouca altura não rola, e sem rolar as de antes nunca entrariam.
      if ((el.firstElementChild as HTMLElement).offsetHeight < 2 * el.clientHeight) more.current(drawn.current - SPAN)
    })
    grow.observe(el.firstElementChild)
    grow.observe(el) // a caixa que cresce encolhe a conversa
    return () => grow.disconnect()
  }, [down, hold])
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
    } else if (rose(el)) follow.current = false
    lastTop.current = el.scrollTop
    low.current = Infinity
    hold()
    if (el.scrollTop < el.clientHeight) more.current(drawn.current - SPAN)
  }, [hold])
  // Antes de o `Mover` medir onde as peças ficaram. A rolagem para cima que ainda não virou evento vale.
  const settle = useCallback(() => {
    hold()
    const el = talk.current
    if (el && follow.current && modeRef.current !== 'no-lugar' && !rose(el)) down(el)
  }, [hold, down])
  const sent = useCallback(() => {
    jump.current = mines.current
  }, [])
  /** Desenha a conversa inteira: o que se procura pode estar acima do que se vê. */
  const all = useCallback(() => more.current(0), [])
  /** Home vai ao começo da conversa, e não ao do que está desenhado. */
  const home = useCallback((e: KeyboardEvent) => void (e.key === 'Home' && e.target === talk.current && all()), [all])
  return { talk, sent, scroll, home, settle, news, from, all, toEnd: end }
}

/** O cartão está inteiro à vista na conversa? Se está fora dela, a conversa rola até ele; se um painel ou a ficha o cobre,
 * nem que seja um canto, ele não foi lido. Num mais alto que a tela, o
 * que conta são os botões, no fim dele. A folga é menor que a margem de dentro do cartão: um pixel cortado
 * na borda não esconde nada, e não gasta uma tecla. `longe`: ele está acima do que a conversa desenha. */
export function inView(selector: string): 'inteiro' | 'fora' | 'coberto' | 'longe' {
  const el = document.querySelector(`.column ${selector}`)
  const home = el?.closest('.talk')
  if (!el || !home) return 'longe'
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
