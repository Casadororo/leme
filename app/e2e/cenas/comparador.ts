// Mede as peças do app e da página no mesmo instante e diz onde elas diferem. Cada peça (o que tem `data-m`) se compara
// sozinha, e só no que se vê: os textos, as caixas pintadas e os ícones, e não como cada lado montou a marcação.
import type { Page } from '@playwright/test'

/** Uma coisa à vista. `fim`: até que índice da lista vai o que está dentro dela. */
export type Vista = { que: 'texto' | 'caixa' | 'ícone' | 'imagem'; onde: string; text: string; x: number; y: number; w: number; h: number; css: Record<string, string>; fim: number }
export type Peca = { nome: string; x: number; y: number; w: number; h: number; vistas: Vista[] }
export type Pecas = Record<string, Peca>
/** Uma diferença: onde, em quê, e os dois valores. */
export type Dif = { peca: string; onde: string; que: string; pagina: string; app: string }

/** Roda dentro da página: as peças à vista, cada uma com o que se vê nela, no lugar que tem dentro dela. */
export const mede = (page: Page): Promise<Pecas> =>
  page.evaluate(() => {
    const paint = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
    const seen = new Map<string, string>()
    // A mesma cor escrita de dois jeitos (`oklch`, `color-mix`) é a mesma cor.
    const color = (c: string) => {
      if (!seen.has(c)) {
        paint.clearRect(0, 0, 1, 1)
        paint.fillStyle = c
        paint.fillRect(0, 0, 1, 1)
        const [r, g, b, a] = paint.getImageData(0, 0, 1, 1).data
        seen.set(c, a === 0 ? 'nenhuma' : `rgba(${r},${g},${b},${(a / 255).toFixed(2)})`)
      }
      return seen.get(c)!
    }
    const pieces: Record<string, Peca> = {}
    let writing = 0
    /** O nome da peça que começa neste elemento. A caixa de mensagem é parte da tela. */
    const keyOf = (el: Element) => {
      const m = el.getAttribute('data-m')
      if (m) return m.startsWith('caixa') ? null : m
      return el.matches('.resposta.escreve') ? `escreve-${writing++}` : el.matches('dialog.voice-modal') ? 'motor' : null
    }
    const nameOf = (el: Element) => (el.classList[0] ? `.${el.classList[0]}` : el.tagName.toLowerCase())
    const start = (key: string, el: Element, over: number) => {
      const r = el.getBoundingClientRect()
      const p: Peca = { nome: nameOf(el), x: r.x, y: r.y, w: r.width, h: r.height, vistas: [] }
      look(el, p, r, [], over)
      if (!p.vistas.length) return
      // Dois elementos com o nome da mesma peça: a segunda aparece como sobra de um dos lados.
      let name = key
      for (let i = 2; pieces[name]; i++) name = `${key}~${i}`
      pieces[name] = p
    }
    const look = (el: Element, p: Peca, from: DOMRect, path: string[], over: number) => {
      const s = getComputedStyle(el)
      const opacity = over * Number(s.opacity)
      if (s.display === 'none' || s.visibility === 'hidden' || el.classList.contains('sr-only')) return
      const r = el.getBoundingClientRect()
      if (r.height === 0 && s.overflowY !== 'visible') return
      const here = [...path, nameOf(el)].slice(-3)
      const add = (que: Vista['que'], text: string, b: DOMRect, css: Record<string, string>) =>
        p.vistas.push({ que, onde: here.join(' › '), text, x: b.x - from.x, y: b.y - from.y, w: b.width, h: b.height, css: { ...css, ...(opacity > 0.995 ? {} : { opacidade: opacity.toFixed(2) }) }, fim: 0 })
      if (el instanceof SVGElement) {
        // O desenho, sem o que o anel do progresso muda: a forma de cada traço, num número curto.
        const parts = Array.from(el.querySelectorAll('*')).map((e) => ['d', 'points', 'cx', 'cy', 'r', 'x', 'y', 'width', 'height', 'x1', 'y1', 'x2', 'y2'].map((a) => e.getAttribute(a) ?? '').join())
        const desenho = Array.from(parts.join('|')).reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 7).toString(36)
        if (r.width) add('ícone', '', r, { cor: color(s.color), desenho })
        if (r.width) p.vistas.at(-1)!.fim = p.vistas.length
        return
      }
      if (el instanceof HTMLImageElement) {
        paint.clearRect(0, 0, 1, 1)
        if (el.complete && el.naturalWidth) paint.drawImage(el, 0, 0, 1, 1)
        const [red, green, blue] = Array.from(paint.getImageData(0, 0, 1, 1).data).map((v) => Math.round(v / 16))
        add('imagem', '', r, { proporção: (el.naturalWidth / (el.naturalHeight || 1)).toFixed(1), 'cor média': `${red},${green},${blue}` })
        p.vistas.at(-1)!.fim = p.vistas.length
        return
      }
      const lines = ['Top', 'Right', 'Bottom', 'Left'].map((k) => {
        const width = s[`border${k}Width` as 'borderTopWidth']
        const c = color(s[`border${k}Color` as 'borderTopColor'])
        return width === '0px' || c === 'nenhuma' || s[`border${k}Style` as 'borderTopStyle'] === 'none' ? '' : `${width} ${c}`
      })
      const fundo = color(s.backgroundColor)
      const sombra = s.boxShadow === 'none' ? '' : s.boxShadow.replace(/(rgba?|oklch|oklab|color)\([^)]*\)/g, color)
      const papel = s.backgroundImage === 'none' ? '' : s.backgroundImage.replace(/(rgba?|oklch|oklab|color)\([^)]*\)/g, color).replace(/url\([^)]*\)/g, 'url')
      let box: Vista | undefined
      if (r.width && (fundo !== 'nenhuma' || papel || lines.some(Boolean) || (sombra && !sombra.startsWith('nenhuma')))) {
        add('caixa', '', r, { fundo, borda: lines.every((x) => x === lines[0]) ? lines[0] || 'nenhuma' : lines.map((x) => x || 'nenhuma').join(' / '), sombra: sombra || 'nenhuma', raio: s.borderTopLeftRadius, ...(papel ? { 'imagem de fundo': papel } : {}) })
        box = p.vistas.at(-1)
      }
      const field = el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement
      const nodes = Array.from(el.childNodes).filter((n) => n.nodeType === 3 && n.textContent!.trim())
      const text = field ? (el.type === 'checkbox' ? '' : el.value || el.placeholder) : nodes.map((n) => n.textContent).join('')
      if (text.trim()) {
        const range = document.createRange()
        if (nodes.length) {
          range.setStartBefore(nodes[0])
          range.setEndAfter(nodes.at(-1)!)
        }
        add('texto', text.replace(/\s+/g, ' ').trim(), field ? r : range.getBoundingClientRect(), {
          cor: color(s.color),
          letra: s.fontSize,
          peso: s.fontWeight,
          entrelinha: s.lineHeight,
          espaço: s.letterSpacing,
          família: s.fontFamily.split(',')[0].replace(/"/g, ''),
          ...(s.textDecorationLine === 'none' ? {} : { risco: s.textDecorationLine }),
          ...(s.fontStyle === 'normal' ? {} : { itálico: 'sim' }),
        })
        p.vistas.at(-1)!.fim = p.vistas.length
      }
      if (!field)
        for (const k of Array.from(el.children)) {
          const key = keyOf(k)
          if (key) start(key, k, opacity)
          else look(k, p, from, here, opacity)
        }
      if (box) box.fim = p.vistas.length
    }
    const root = document.querySelector('.corpo')
    if (root) start('tela', root, 1)
    for (const el of Array.from(document.querySelectorAll('[data-m], dialog.voice-modal[open]')))
      if (!root?.contains(el) && !el.parentElement?.closest('[data-m]')) {
        const key = keyOf(el)
        if (key) start(key, el, 1)
      }
    return pieces
  })

const near = (a: number, b: number) => Math.abs(a - b) <= 1
const px = (n: number) => `${Math.round(n * 10) / 10}`
const label = (v: Vista) => (v.que === 'texto' ? `${v.onde} «${v.text.slice(0, 40)}»` : `${v.onde} (${v.que})`)

/** Casa o que se vê nos dois lados. O texto casa pelo que diz, e o que sobrou, com o mais perto do mesmo nome ou lugar. */
function pairs(p: Vista[], a: Vista[]): Map<Vista, Vista> {
  const both = new Map<Vista, Vista>()
  const left = new Set(a)
  const take = (n: Vista, test: (m: Vista) => boolean) => {
    let best: Vista | undefined
    const far = (m: Vista) => Math.abs(m.x - n.x) + Math.abs(m.y - n.y)
    for (const m of left) if (m.que === n.que && test(m) && (!best || far(m) < far(best))) best = m
    if (best) both.set(n, best), left.delete(best)
  }
  const last = (v: Vista) => v.onde.split(' › ').at(-1)
  for (const n of p) if (n.que === 'texto') take(n, (m) => m.text === n.text)
  for (const n of p) if (!both.has(n)) take(n, (m) => last(m) === last(n) && Math.abs(m.y - n.y) < 60)
  for (const n of p) if (!both.has(n)) take(n, (m) => (n.que === 'texto' ? near(m.x, n.x) && Math.abs(m.y - n.y) < 6 : Math.abs(m.w - n.w) + Math.abs(m.h - n.h) < 12 && Math.abs(m.y - n.y) < 40))
  return both
}

/** O que há de diferente entre a peça da página e a do app. */
export function compara(peca: string, p: Peca, a: Peca): Dif[] {
  const out: Dif[] = []
  const dif = (v: Vista, que: string, x: string, y: string) => out.push({ peca, onde: label(v), que, pagina: x, app: y })
  const both = pairs(p.vistas, a.vistas)
  const mine = new Set(both.values())
  for (const m of a.vistas) if (!mine.has(m)) dif(m, 'sobra no app', '', m.que)
  // Uma peça empurra a de baixo e a do lado: o lugar só conta onde ele muda de uma para a seguinte.
  let was: { n: Vista; m: Vista } | null = null
  p.vistas.forEach((n, i) => {
    const m = both.get(n)
    if (!m) return void dif(n, 'falta no app', n.que, '')
    if (n.text !== m.text) dif(n, 'texto', n.text, m.text)
    for (const k of new Set([...Object.keys(n.css), ...Object.keys(m.css)])) if (n.css[k] !== m.css[k]) dif(n, k, n.css[k] ?? 'nenhum', m.css[k] ?? 'nenhum')
    const inside = p.vistas.slice(i + 1, n.fim)
    const grew = inside.some((v) => !both.has(v) || both.get(v)!.text !== v.text || !near(both.get(v)!.w, v.w) || !near(both.get(v)!.h, v.h)) || m.fim - a.vistas.indexOf(m) !== n.fim - i
    if (n.text === m.text && !grew && (!near(n.w, m.w) || !near(n.h, m.h))) dif(n, 'tamanho', `${px(n.w)} × ${px(n.h)}`, `${px(m.w)} × ${px(m.h)}`)
    const now = { n, m }
    const whole = was && a.vistas.indexOf(m) - a.vistas.indexOf(was.m) === i - p.vistas.indexOf(was.n)
    if (n.text === m.text && (!was || whole)) {
      // Do lado do anterior, conta da borda direita dele; embaixo, da borda de baixo; dentro dele, do canto.
      const gap = (v: Vista, o: Vista | undefined, kind: 'lado' | 'baixo' | 'dentro') =>
        !o ? [v.x, v.y] : kind === 'lado' ? [v.x - o.x - o.w, v.y + v.h / 2 - o.y - o.h / 2] : kind === 'baixo' ? [v.x - o.x, v.y - o.y - o.h] : [v.x - o.x, v.y - o.y]
      const o = was?.n
      const kind = !o ? 'dentro' : n.x >= o.x + o.w - 1 ? 'lado' : n.y >= o.y + o.h - 1 ? 'baixo' : 'dentro'
      const [x, y] = [gap(n, o, kind), gap(m, was?.m, kind)]
      if (!near(x[0], y[0]) || !near(x[1], y[1])) dif(n, `distância (${kind === 'dentro' ? 'do canto' : kind === 'lado' ? 'do que está ao lado' : 'do que está em cima'})`, x.map(px).join(', '), y.map(px).join(', '))
    }
    was = now
  })
  return out
}

/** As peças dos dois lados, casadas pelo nome que a página lhes dá: o que falta, o que sobra e o que difere. */
export function comparaTudo(pagina: Pecas, app: Pecas): Dif[] {
  const out: Dif[] = []
  const says = (p: Peca) => p.vistas.map((v) => v.text).filter(Boolean).join(' ').slice(0, 90)
  for (const [k, n] of Object.entries(pagina)) {
    const m = app[k]
    if (!m) out.push({ peca: k, onde: `${n.nome} «${says(n)}»`, que: 'peça que falta no app', pagina: '', app: '' })
    else {
      // Na conversa a altura de uma empurra as outras: a margem e a largura dizem o que é da peça.
      if (k !== 'tela' && !near(n.x, m.x)) out.push({ peca: k, onde: n.nome, que: 'margem', pagina: px(n.x), app: px(m.x) })
      if (k !== 'tela' && !near(n.w, m.w)) out.push({ peca: k, onde: n.nome, que: 'largura', pagina: px(n.w), app: px(m.w) })
      out.push(...compara(k, n, m))
    }
  }
  // O lugar de uma peça embaixo da outra: a ordem, a distância entre duas vizinhas e onde a primeira começa.
  const [ps, as] = [pagina, app].map((x) => Object.keys(x).filter((k) => k !== 'tela'))
  ps.forEach((k, i) => {
    const up = ps[i - 1]
    const [j, u] = [as.indexOf(k), as.indexOf(up)]
    if (j < 0) return
    const onde = `${pagina[k].nome} «${says(pagina[k])}»`
    if (!up) {
      if (j === 0 && Math.abs(pagina[k].y - app[k].y) > 2) out.push({ peca: k, onde, que: 'altura na tela', pagina: px(pagina[k].y), app: px(app[k].y) })
    } else if (u > j) out.push({ peca: k, onde, que: 'ordem', pagina: `depois de ${up}`, app: 'antes dela' })
    else if (u >= 0 && u === j - 1) {
      const gap = (x: Pecas) => (near(x[k].x, x[up].x) || x[k].y >= x[up].y + x[up].h ? x[k].y - x[up].y - x[up].h : x[k].y - x[up].y)
      if (Math.abs(gap(pagina) - gap(app)) > 2) out.push({ peca: k, onde, que: 'distância da peça de cima', pagina: px(gap(pagina)), app: px(gap(app)) })
    }
  })
  for (const [k, n] of Object.entries(app)) if (!pagina[k]) out.push({ peca: k, onde: `${n.nome} «${says(n)}»`, que: 'peça que sobra no app', pagina: '', app: '' })
  return out
}

/** Só as letras e os números: o texto igual, com ou sem a marcação. */
export const letras = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '')

/** O nome que a página dá à peça do app: os ids do núcleo levam o tipo, e a resposta, um número de ordem. */
export function nomeDaPagina(full: string, n: { textos: Map<string, string>; writing: string[]; asks: Map<number, string>; ids: Map<string, string> }, texto = ''): string {
  const [key, twin] = full.split('~')
  if (twin) return `${nomeDaPagina(key, n, texto)}~${twin}`
  const [, head, , id] = /^(l|t|d|a):(\w+):(\w+)$/.exec(key) ?? []
  if (head) return `${head}:${id}`
  if (/^c:\d+$/.test(key)) return key.replace('c:', 'c:c')
  if (key.startsWith('lc:')) return key.replace('lc:', 'lc:c')
  if (key.startsWith('r:')) return `a:${n.asks.get(Number(key.slice(2))) ?? '?'}`
  if (key.startsWith('escreve-')) return n.writing[Number(key.slice(8))] ?? key
  if (key.startsWith('reply-')) {
    // A tela numera também as notas: a resposta se acha pelo que diz.
    const t = letras(texto).slice(0, 24)
    return (t && Array.from(n.textos).find(([, x]) => letras(x).startsWith(t))?.[0]) || key
  }
  for (const [cena, tela] of n.ids) if (tela === key) return cena
  return key
}
