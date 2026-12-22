// O markdown da resposta: a renderização sozinha (no Node, sem o app) e no app de verdade, headless,
// com o `claude` do demo respondendo em markdown.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { render } from '../src/markdown'
import { demoDir, launch } from './app'

/** Uma tag de verdade (não escapada) com `attr` no HTML. */
const tagWith = (html: string, attr: string) => new RegExp(`<[a-z][^>]*\\s${attr}`, 'i').test(html)

test.describe('render', () => {
  test('HTML cru sai escapado: <script> e onerror não viram tag', () => {
    const html = render('<script>alert(1)</script>\n\noi <img src=x onerror="alert(2)"> e <b onclick=x>b</b>')
    expect(html).not.toMatch(/<script/i)
    expect(html).not.toMatch(/<img/i)
    expect(tagWith(html, 'onerror')).toBe(false)
    expect(tagWith(html, 'onclick')).toBe(false)
    expect(html).toContain('&#60;script&#62;alert(1)&#60;/script&#62;')
    expect(html).toContain('&#60;img src=x onerror=&#34;alert(2)&#34;&#62;')
  })

  test('a imagem remota não vira <img>: fica o texto alternativo e o endereço, como texto', () => {
    const html = render('![um gato](https://ex.dev/p.png?d=segredo "t")')
    expect(html).not.toMatch(/<img/i)
    expect(html).toContain('<span class="img">[imagem: um gato] https://ex.dev/p.png?d=segredo</span>')
  })

  test('o link sai com o alvo externo, e só http, https e mailto', () => {
    expect(render('[docs](https://ex.dev/d)')).toContain(
      '<a href="https://ex.dev/d" title="https://ex.dev/d" target="_blank" rel="noopener noreferrer">docs</a>',
    )
    expect(render('<https://ex.dev>')).toContain('href="https://ex.dev"')
    expect(render('<eu@ex.dev>')).toContain('href="mailto:eu@ex.dev"')
    for (const bad of ['javascript:alert(1)', 'data:text/html,oi', 'file:///etc/passwd', 'vbscript:x']) {
      const html = render(`[clique](${bad})`)
      expect(html, bad).not.toMatch(/<a/i)
      expect(html, bad).toContain('clique')
    }
    expect(render('[x](https://ex.dev/"onmouseover=y)')).not.toMatch(/"onmouseover/)
  })

  test('a tabela e a lista de tarefas renderizam', () => {
    const html = render('| PR | estado |\n|:-|-:|\n| #12 | mergeado |\n\n- [x] feito\n- [ ] falta')
    expect(html).toMatch(/<table>[\s\S]*<th align="left">PR<\/th>[\s\S]*<td align="right">mergeado<\/td>/)
    expect(html).toContain('<li><input checked="" disabled="" type="checkbox"> feito</li>')
    expect(html).toContain('<li><input disabled="" type="checkbox"> falta</li>')
  })

  test('títulos, ênfase, código, citação e linha horizontal', () => {
    const html = render('## T\n\n**n** *i* `c<d>`\n\n```rust\nlet a = 1 < 2;\n```\n\n> q\n\n---')
    expect(html).toContain('<h2>T</h2>')
    expect(html).toContain('<strong>n</strong> <em>i</em> <code>c&lt;d&gt;</code>')
    expect(html).toContain('<pre><code class="language-rust">let a = 1 &lt; 2;\n</code></pre>')
    expect(html).toContain('<blockquote>\n<p>q</p>\n</blockquote>')
    expect(html).toContain('<hr>')
  })

  test('o markdown pela metade não quebra: cada pedaço da resposta renderiza, sem tag ativa', () => {
    const md = '# T\n\n**negr* e `cod <img src=x onerror=y>\n\n| a | b |\n|-|-|\n| 1 | 2 |\n\n[li](https://ex.dev/a)\n\n```\nfn x\n'
    for (let end = 0; end <= md.length; end++) {
      const html = render(md.slice(0, end))
      expect(html).not.toMatch(/<img/i)
      expect(tagWith(html, 'onerror')).toBe(false)
    }
    expect(render('```\nfn x')).toBe('<pre><code>fn x\n</code></pre>\n')
    expect(render('um **meio')).toBe('<p>um **meio</p>\n')
  })
})

test('no app: a resposta em markdown, o link fora da janela, o cartão com o texto exato', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar?')
    await box.press('Enter')
    const md = page.locator('.text.md').last()
    await expect(md.locator('p').first()).toHaveText(/^Voltou, mas não pelo mesmo motivo/)
    await expect(md.locator('strong').first()).toHaveText('não pelo mesmo motivo')
    await expect(md.locator('h3')).toHaveText(['Onde está', 'O que falta'])
    await expect(md.locator('table tr')).toHaveCount(3)
    await expect(md.locator('th')).toHaveText(['PR', 'o quê', 'estado'])
    await expect(md.locator('li input[type=checkbox]')).toHaveCount(2)
    await expect(md.locator('li input[type=checkbox]').first()).toBeChecked()
    await expect(md.locator('pre code')).toHaveText('if existe(&chave)? { return Ok(()); }')
    await expect(md.locator('code').first()).toHaveText('src/importacao.rs:40-58')
    await expect(md.locator('img')).toHaveCount(0)
    await expect(md).not.toContainText('**')
    await expect(md).not.toContainText('|')

    // O link abre fora: a janela continua na interface, e o processo principal o anota (no demo, em
    // vez de abrir o navegador).
    const link = md.getByRole('link', { name: 'desenho da importação' })
    await expect(link).toHaveAttribute('href', 'https://example.com/loja/importacao')
    const before = page.url()
    const links = path.join(demo, 'links-abertos.txt')
    await link.click()
    await expect.poll(() => (fs.existsSync(links) ? fs.readFileSync(links, 'utf8').trim() : ''), { timeout: 5_000 }).toBe('https://example.com/loja/importacao')
    await link.click({ modifiers: ['Control'] })
    await expect.poll(() => (fs.existsSync(links) ? fs.readFileSync(links, 'utf8').trim().split('\n').length : 0)).toBe(2)
    expect(page.url()).toBe(before)
    await expect(page.getByTestId('link')).toHaveText('ligado')

    // A coluna de leitura: nada estoura a largura, nem cada pedaço de uma resposta comprida enquanto
    // ela chega (tabela larga, linha de código longa, endereço sem espaço).
    const long = `# Título\n\n**Negrito** e um endereço https://example.com/${'a'.repeat(200)} sem espaço.\n\n| ${Array.from({ length: 12 }, (_, i) => `coluna ${i}`).join(' | ')} |\n|${'-|'.repeat(12)}\n| ${Array.from({ length: 12 }, () => 'valor').join(' | ')} |\n\n- item\n  - dentro\n- [ ] tarefa\n\n> citação\n\n\`\`\`\n${'let x = 1; '.repeat(30)}\n\`\`\`\n`
    const pieces = Array.from({ length: long.length + 1 }, (_, i) => render(long.slice(0, i)))
    const overflow = await page.evaluate((pieces) => {
      const column = document.querySelector('.column')!
      const probe = document.createElement('div')
      probe.className = 'text md'
      // Fora da vista, a coluna não desenha o item (content-visibility) e ele não teria largura.
      probe.style.contentVisibility = 'visible'
      column.append(probe)
      const right = column.getBoundingClientRect().right
      const bad = pieces.filter((html) => {
        probe.innerHTML = html
        return probe.scrollWidth > probe.clientWidth + 1 || probe.getBoundingClientRect().right > right
      })
      probe.remove()
      return bad.length
    }, pieces)
    expect(overflow).toBe(0)

    // O cartão de proposta mostra o texto exato que vai sair, sem renderizar.
    await box.fill('responde no fio do time que voltou por outro motivo')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    // Recolhido, o texto que cabe aparece inteiro, como ele é; aberto, o cartão o mostra no bloco.
    await expect(card.getByTestId('resumo-do-cartao')).toHaveText(/pela \*importação em lote\*, não pelo webhook/)
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('blockquote')).toHaveText(/pela \*importação em lote\*, não pelo webhook/)
    await expect(card.locator('blockquote :is(em, strong)')).toHaveCount(0)

    // Depois da resposta alta, a conversa continua seguindo o fim: o cartão fica à vista.
    await expect.poll(() => page.locator('.talk').evaluate((e) => e.scrollHeight - e.scrollTop - e.clientHeight)).toBeLessThan(40)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})
