// A resposta do cérebro em markdown, para a área do texto. Ela pode trazer texto de terceiros (Slack,
// web), então nada do que vem do modelo vira HTML ativo: HTML cru sai escapado, imagem não carrega
// (fica o texto alternativo e o endereço, como texto) e link só sai para http, https e mailto, que o
// processo principal abre no navegador do sistema. O cartão de proposta não passa por aqui: ele
// mostra o texto exato que vai sair.
import { Marked } from 'marked'

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`)

const md = new Marked({
  gfm: true,
  // Uma quebra de linha é uma quebra de linha, como na tela de antes e no Obsidian.
  breaks: true,
  // Depois de certas tags no meio da linha, o marked dá o texto seguinte por já escapado e o devolve
  // cru. Aqui nada vem escapado: todo texto passa pelo escape dele.
  walkTokens: (t) => {
    if ('escaped' in t) t.escaped = false
  },
  renderer: {
    html: ({ text }) => esc(text),
    link({ href, title, tokens }) {
      const text = this.parser.parseInline(tokens)
      if (!/^(https?|mailto):/i.test(href)) return text
      return `<a href="${esc(href)}" title="${esc(title || href)}" target="_blank" rel="noopener noreferrer">${text}</a>`
    },
    image: ({ href, text }) => `<span class="img">[imagem: ${esc(text)}] ${esc(href)}</span>`,
  },
})

/** O HTML de `text`. Markdown pela metade (a resposta ainda chegando) sai como o que já dá para
 * desenhar: uma cerca de código aberta é código até o fim, um `**` sem par fica como está. */
export function render(text: string): string {
  return md.parse(text, { async: false })
}
