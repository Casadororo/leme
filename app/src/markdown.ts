// A resposta do cérebro em markdown, para a área do texto. Ela pode trazer texto de terceiros (Slack,
// web), então nada do que vem do modelo vira HTML ativo: HTML cru sai escapado, imagem não carrega
// (fica o texto alternativo e o endereço, como texto) e link só sai para http, https e mailto, que o
// processo principal abre no navegador do sistema. Dos cartões de proposta, só a mensagem do Slack passa por
// aqui (`message`); os outros mostram o texto exato que vai sair.
import { Marked, type MarkedExtension, type Token } from 'marked'

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`)

// Depois de certas tags no meio da linha, o marked dá o texto seguinte por já escapado e o devolve
// cru. Aqui nada vem escapado: todo texto passa pelo escape dele.
const raw = (t: Token) => {
  if ('escaped' in t) t.escaped = false
}

const anchor = (href: string, title: string, inner: string) => `<a href="${esc(href)}" title="${esc(title)}" target="_blank" rel="noopener noreferrer">${inner}</a>`

/** Um endereço solto, num nome curto: `dono/repo#12` num PR ou issue do GitHub; no resto, o site inteiro e o começo do
 * caminho. O endereço completo fica ao passar o mouse. */
function short(href: string): string {
  const pr = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/(?:pull|issues)\/(\d+)$/.exec(href)
  if (pr) return `${pr[1]}#${pr[2]}`
  try {
    const { host, pathname, search, hash } = new URL(href)
    let rest = `${pathname}${search}${hash}`.replace(/^\/$/, '')
    // O acento volta a ser letra, a não ser que venha junto um espaço ou um caractere que não aparece.
    const said = decodeURI(rest)
    if (!/[\p{C}\p{Z}]/u.test(said)) rest = said
    return host + (rest.length > 32 ? `${rest.slice(0, 31)}…` : rest)
  } catch {
    return href
  }
}

const options: MarkedExtension = {
  gfm: true,
  // Uma quebra de linha é uma quebra de linha, como na tela de antes e no Obsidian.
  breaks: true,
  walkTokens: raw,
  renderer: {
    html: ({ text }) => esc(text),
    link({ href, title, tokens, raw }) {
      // Um link dentro do nome de outro (um `dono/repo#12`) viraria dois.
      const text = this.parser.parseInline(tokens).replace(/<\/?a\b[^>]*>/g, '')
      if (!/^(https?|mailto):/i.test(href)) return text
      return anchor(href, title || href, !raw.startsWith('[') && /^https?:/i.test(href) ? esc(short(href)) : text)
    },
    image: ({ href, text }) => `<span class="img">[imagem: ${esc(text)}] ${esc(href)}</span>`,
  },
}
// ponytail: pasta e extensão de código ficam de fora por lista; só os repositórios que o leme conhece seria exato.
const PR = /^(?!(?:src|app|apps|lib|libs|docs?|tests?|e2e|crates|packages|and|e)\/)([A-Za-z0-9-]+\/(?![\w.-]*\.(?:md|html|css|rs|[cm]?[jt]sx?|json|toml|ya?ml|rb|py|go|java|sh|sql|txt)#)[\w.-]+)#(\d+)$/

// `dono/repo#12` leva ao PR (o GitHub manda de lá à issue, se for uma). Só na resposta: no cartão do Slack o código
// chega como código, sem link.
const md = new Marked(options, {
  renderer: {
    codespan({ text }) {
      const pr = PR.exec(text)
      if (!pr) return false
      const href = `https://github.com/${pr[1]}/pull/${pr[2]}`
      return anchor(href, href, `<code>${text}</code>`)
    },
  },
})

// O cartão do Slack: o endereço de um link fica à vista.
const slack = new Marked(options, {
  renderer: {
    link: ({ href, text, raw }) => (!raw.startsWith('[') && [href, href.replace(/^(https?:\/\/|mailto:)/, '')].includes(text) ? esc(text) : `${esc(text)} (${esc(href)})`),
  },
})
/** O que se lê, sem espaço, pontuação nem marca de formatação. */
const read = (s: string) => s.replace(/[\s\p{P}|>`~+=<^]/gu, '')

/** A mensagem do Slack que o conector recebe (`sent`), com o negrito, o itálico, o código e os links de cada linha. As
 * linhas ficam como estão escritas: um bloco (lista, citação, tabela) podia pôr texto fora da vista ou trocar um número.
 * `null` se a formatação esconderia alguma palavra: quem aprova lê tudo o que vai sair, e o cartão mostra o texto cru. */
export function message(sent: string): string | null {
  // Um bloco sem fechar, ou com `~~~`, é código no Slack, e aqui perderia os asteriscos.
  if (/```|^\s*~~~/m.test(sent.replace(/```[^]*?```/g, ''))) return null
  const inline = (s: string) => s.split('\n').map((l) => slack.parseInline(l, { async: false })).join('\n')
  const html = sent
    .split(/(```[^]*?```)/)
    .flatMap((x, i) => (i % 2 ? `<pre><code>${esc(x.slice(3, -3).replace(/^\n|\n$/g, ''))}</code></pre>` : x.split(/\n{2,}|^\n|\n$/).filter(Boolean).map((p) => `<p>${inline(p)}</p>`)))
    .join('')
  const seen = new DOMParser().parseFromString(html, 'text/html').body.textContent ?? ''
  return read(seen) === read(sent) ? html : null
}

/** As notas de uma versão (o cartão «Publicar a versão»), formatadas como a janela de atualização as mostra. `null` se a
 * formatação esconderia alguma palavra, como o endereço de um link: aí o cartão mostra o texto cru. */
export function notes(text: string): string | null {
  const html = render(text)
  const seen = new DOMParser().parseFromString(html, 'text/html').body.textContent ?? ''
  return read(seen) === read(text) ? html : null
}

/** O HTML de `text`. Uma cerca de código aberta é código até o fim; o resto do que ainda chega passa antes por `tidy`.
 * `words` muda só as palavras: nem o código nem o endereço de um link. */
export function render(text: string, words?: (s: string) => string): string {
  if (!words) return md.parse(text, { async: false })
  const walkTokens = (t: Token) => {
    raw(t)
    if (t.type === 'text' && !('tokens' in t && t.tokens)) t.text = words(t.text)
  }
  return md.parse(text, { async: false, walkTokens })
}

/** O HTML de um resumo que o núcleo cortou («…»): sem a marca que ficou aberta nem o endereço pela metade. */
export function summary(text: string): string {
  if (!text.endsWith('…')) return render(text)
  const [, body, space] = /^([^]*?)(\s*)…$/.exec(text)!
  // Com um espaço antes do «…», o endereço do fim está inteiro. E uma tabela cortada numa linha só não vira nada: fica
  // como veio.
  const whole = tidy(space ? body : body.replace(/https?:\/\/[^\s)]*$/, '')) || body
  return render(`${whole}${space}…`)
}

const ENTITY: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"' }

/** O resumo numa linha só de texto, sem as marcas, para onde ele não é desenhado. */
export const gist = (text: string): string =>
  summary(text)
    .replace(/<br>/g, ' ')
    .replace(/<[^>]*>/g, '')
    .replace(/&(#(\d+)|amp|lt|gt|quot);/g, (_, name, code) => (code ? String.fromCharCode(Number(code)) : ENTITY[name]))
    .replace(/\s+/g, ' ')
    .trim()

/** As notas de um release, que o GitHub manda em HTML, como texto simples com as marcas de título e de lista, que o
 * markdown desenha. Lidas num documento inerte: nada carrega nem roda, e nenhuma tag delas chega à página. */
export function releaseNotes(html: string): string {
  const body = new DOMParser().parseFromString(html, 'text/html').body
  body.querySelectorAll('script, style').forEach((e) => e.remove())
  body.querySelectorAll('li').forEach((e) => e.prepend('- '))
  body.querySelectorAll('h1, h2, h3, h4, h5, h6').forEach((e) => e.prepend('## '))
  body.querySelectorAll('p, h1, h2, h3, h4, h5, h6, ul, ol, pre, blockquote, br, tr').forEach((e) => e.after('\n\n'))
  return render((body.textContent ?? '').replace(/\n\s*\n(- )/g, '\n$1').trim())
}

const FENCE = /^\s*(?:>\s*)*(`{3,}|~{3,})(.*)$/

/** Uma cerca de código ainda aberta no fim do texto. */
function fenced(lines: string[]): boolean {
  let open = ''
  for (const l of lines) {
    const [, mark = '', rest = ''] = l.match(FENCE) ?? []
    if (!open) open = mark
    else if (mark.startsWith(open) && !rest.trim()) open = ''
  }
  return !!open
}

/** O texto enquanto chega, sem markdown pela metade: a tabela entra com a primeira linha inteira e cresce de linha em
 * linha, o que abriu sem fechar (`**`, `*`, crase, link) se fecha, e a marca sem texto (`-`, `>`, `#`) espera. O que fica
 * de fora aparece quando chega o resto, ou no fim, com o texto como veio. */
export function tidy(text: string): string {
  const lines = text.trimEnd().split('\n')
  if (fenced(lines)) return text
  let i = lines.length
  while (i > 0 && lines[i - 1].startsWith('|')) i--
  const table = lines.splice(i)
  // Com menos barras que o cabeçalho, a linha sumiria e voltaria a cada palavra.
  const bars = (l: string) => l.split('|').length
  if (table.length && (!/\|\s*$/.test(table.at(-1)!) || bars(table.at(-1)!) < bars(table[0]))) table.pop()
  if (table.length >= 3 && /^[|:\-\s]+$/.test(table[1])) return [...lines, ...table].join('\n')
  if (!lines.length) return ''
  let l = lines.pop()!.trimEnd().replace(/^\s*(#{1,6}|>|[-=]+|[-*+] \[.?\]?|[*+]|\d{1,3}[.)]|`{1,2}|~{1,2})$/, '')
  const odd = (s: string, re: RegExp) => (s.match(re)?.length ?? 0) % 2 === 1
  if (odd(l, /`/g)) l = l.endsWith('`') ? l.slice(0, -1).trimEnd() : `${l}\``
  else l = l.replace(/\[([^\]`]*)\]\([^)`]*$/, '$1')
  // Só o asterisco que pode abrir ou fechar algo: nem o da lista, nem o de dentro do código, nem o de uma conta.
  const stars = () => l.replace(/`[^`]*`/g, '').replace(/^\s*\* /, '').replace(/\\\*|(?<=\s)\*(?=\s)/g, '')
  const loose = () => [odd(stars(), /\*\*/g), odd(stars().replaceAll('**', ''), /\*/g)]
  if (loose().includes(true)) {
    l = l.replace(/\s*\*+$/, '')
    const [strong, em] = loose()
    l += (em ? '*' : '') + (strong ? '**' : '')
  }
  return [...lines, l].join('\n')
}

/** Põe `html` (o que `render` escreveu) em `box` trocando só o que mudou: no texto que cresce, o que já estava na tela não
 * se refaz nem se mede de novo a cada quadro. */
export function patch(box: Element, html: string) {
  const next = document.createElement('template')
  next.innerHTML = html
  const want = Array.from(next.content.childNodes)
  let i = 0
  while (i < want.length && box.childNodes[i]?.isEqualNode(want[i])) i++
  while (box.childNodes.length > i) box.lastChild!.remove()
  box.append(...want.slice(i))
}
