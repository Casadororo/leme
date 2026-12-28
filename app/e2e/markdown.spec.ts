// O markdown da resposta: a renderização sozinha (no Node, sem o app) e no app de verdade, headless,
// com o `claude` do demo respondendo em markdown.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import { plain as notice, work, type Event } from '../src/chat'
import { gist, message, render, summary, tidy } from '../src/markdown'
import { demoDir, launch, removeDir } from './app'

/** Uma tag de verdade (não escapada) com `attr` no HTML. */
const tagWith = (html: string, attr: string) => new RegExp(`<[a-z][^>]*\\s${attr}`, 'i').test(html)

/** Tudo o que o render pode pôr na tela: as tags do markdown, só com os atributos que ele escreve. */
const OURS =
  /^<(\/?(p|h[1-6]|strong|em|del|code|pre|blockquote|[uo]l|li|table|thead|tbody|tr|t[hd])|\/(a|span)|br|hr|t[hd] align="(left|right|center)"|ol start="\d+"|code class="language-[^"<>]*"|span class="img"|input (checked="" )?disabled="" type="checkbox"|a href="(https?|mailto):[^"<>]*" title="[^"<>]*" target="_blank" rel="noopener noreferrer")>$/
const foreign = (html: string) => (html.match(/<[^>]*>?/g) ?? []).filter((t) => !OURS.test(t))

test.describe('o texto que chega', () => {
  const plain = (md: string) => render(tidy(md)).replace(/<code>.*?<\/code>/g, '').replace(/<[^>]*>/g, '')

  test('nenhum pedaço mostra marca solta, e a tabela cresce de linha em linha', () => {
    const text = [
      'Voltou, mas **não pelo mesmo motivo**: é a *importação em lote* e o `a * b`.',
      '',
      '## Onde está',
      '',
      '| PR | o quê |',
      '|:-|:-|',
      '| #12 | dedup do **webhook** |',
      '| #31 | dedup da importação |',
      '',
      '* grava antes de conferir (`src/importacao.rs`)',
      '- [x] confere',
      '1. um',
      '> uma citação',
      '',
      '---',
      'Mais no [desenho](https://ex.dev/a) e no **fim**.',
    ].join('\n')
    const rows = new Set<number>()
    for (let n = 0; n <= text.length; n++) {
      const cut = text.slice(0, n)
      const html = render(tidy(cut))
      expect(plain(cut), `até «${cut.slice(-30)}»`).not.toMatch(/\*|\||`|\]\(|^\s*(#|&#62;|-)\s*$/m)
      // Uma linha com o traço de baixo («texto» e, na seguinte, «-») não vira título.
      expect(html.match(/<h\d/g)?.length ?? 0).toBeLessThanOrEqual(1)
      rows.add(html.match(/<tr>/g)?.length ?? 0)
      for (const row of html.match(/<tr>[\s\S]*?<\/tr>/g) ?? []) expect(row).toMatch(/PR|webhook|importação/)
    }
    expect([...rows]).toEqual([0, 2, 3])
    // Inteiro, é o que o modelo escreveu.
    expect(render(tidy(text))).toBe(render(text))
  })

  test('dentro de uma cerca de código aberta, nada se mexe', () => {
    for (const text of ['```sh\nls **/*.rs | wc', '~~~\n| a', '```\na\n```\n\n```md\n- **x\n```js', '```sql\nselect `']) expect(tidy(text)).toBe(text)
    expect(tidy('```\na\n```\n**x')).toBe('```\na\n```\n**x**')
  })
})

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

  test('HTML perto de outra tag, em qualquer lugar do markdown, sai escapado', () => {
    const tags = ['pre', 'code', 'kbd', 'script', 'style', 'textarea', 'svg', 'a', 'b', 'x-y']
    const before = ['', ...tags.flatMap((t) => [`<${t}>`, `<${t} a="b">`, `<${t}/>`, `</${t}>`, `<${t.toUpperCase()}>`])]
    const inside = ['<u>x</u>', '<u/title=x>x', '<u/onclick="x">x</u>', '<u title="a<u/x>">x', '</p><u/x>x', '<u/x', '&lt;u/x&gt;', '&#60;u/x&#62;', '\\<u/x>']
    const places = ['a X b', '# a X', '- a X\n- b X', '> a X', '| a X |\n|:-|\n| b X |', '**a X** b', '[a X](https://ex.dev)', '![a X](https://ex.dev/p.png)', 'a X\n\nb X']
    const cases = before.flatMap((b) => inside.flatMap((i) => places.map((p) => p.replaceAll('X', `${b} ${i}`))))
    expect(cases.filter((md) => foreign(render(md)).length)).toEqual([])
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

  test('o endereço solto vira um nome curto, com o site à vista, e dono/repo#12 vira link', () => {
    const link = (md: string) => /<a href="([^"]*)"[^>]*>(.*?)<\/a>/.exec(render(md))?.slice(1)
    expect(link('veja https://github.com/acme/loja/pull/12')).toEqual(['https://github.com/acme/loja/pull/12', 'acme/loja#12'])
    const sheet = `https://docs.exemplo.com/planilha/d/${'a'.repeat(60)}/edit?gid=1`
    expect(link(sheet)).toEqual([sheet, `docs.exemplo.com/planilha/d/${'a'.repeat(19)}…`])
    expect(link('https://ex.dev/')).toEqual(['https://ex.dev/', 'ex.dev'])
    expect(link('`acme/loja#14`')).toEqual(['https://github.com/acme/loja/pull/14', '<code>acme/loja#14</code>'])
    for (const code of ['`docs/guia.md#2`', '`loja#14`', '`a[i]#1`', '`src/main.rs#12`', '`app/App.tsx#40`', '`crates/core#2`', '`and/or#1`']) expect(render(code), code).not.toContain('<a')
    expect(link('https://pt.wikipedia.org/wiki/Programação')?.[1]).toBe('pt.wikipedia.org/wiki/Programação')
    expect(link('https://ex.dev/a%20b%E2%80%AE')?.[1]).toBe('ex.dev/a%20b%E2%80%AE')
    // Dentro do nome de outro link, não vira um segundo.
    expect(render('[PR `acme/loja#14`](https://ex.dev/a)').match(/<a /g)).toHaveLength(1)
    for (const md of ['https://ex.dev/a?b="><img>', '`acme/loja#14`']) expect(foreign(render(md)), md).toEqual([])
  })

  test('no cartão do Slack, o código não vira link', () => {
    // `message` confere o que se lê num documento inerte; sem ele no Node, um dublê que tira as tags.
    Object.assign(globalThis, { DOMParser: class { parseFromString = (html: string) => ({ body: { textContent: html.replace(/<[^>]*>/g, '') } }) } })
    try {
      expect(message('veja `acme/loja#14`')).toBe('<p>veja <code>acme/loja#14</code></p>')
    } finally {
      delete (globalThis as { DOMParser?: unknown }).DOMParser
    }
  })

  test('o resumo cortado não mostra marca aberta nem endereço pela metade', () => {
    expect(summary('Falta a [revisão](https://github.com/acme/lo…')).toBe('<p>Falta a revisão…</p>\n')
    expect(summary('O PR é https://github.com/acme/lo…')).toBe('<p>O PR é…</p>\n')
    expect(summary('A **importação grav…')).toBe('<p>A <strong>importação grav</strong>…</p>\n')
    expect(summary('Pronto.')).toBe('<p>Pronto.</p>\n')
    expect(summary('O PR é https://github.com/acme/loja/pull/12 …')).toContain('href="https://github.com/acme/loja/pull/12"')
    expect(summary('| PR | estado | |:-|:-| | acme/loja#12 | falta rev…')).toContain('falta rev…')
    expect(gist('Falta a [revisão](https://github.com/acme/lo…')).toBe('Falta a revisão…')
    expect(gist('Subi o PR.\nFalta a revisão.')).toBe('Subi o PR. Falta a revisão.')
    expect(summary('rode `cargo test …')).toBe('<p>rode <code>cargo test</code> …</p>\n')
    expect(gist('**Feito**: `a<b` & veja https://github.com/acme/loja/pull/12')).toBe('Feito: a<b & veja acme/loja#12')
  })

  test('o rodapé não parte o parêntese da pesquisa, e o aviso não leva o endereço inteiro', () => {
    expect(work('lembrou 1 · pesquisei (48 s · US$ 0,41) · 55,1 s · US$ 0,444')).toEqual(['lembrou 1', 'pesquisei'])
    expect(work('pesquisei (48 s · US$ 0,41 · parou no teto) · leu 1 arquivo')).toEqual(['pesquisei (parou no teto)', 'leu 1 arquivo'])
    expect(notice({ line: '14:04 · merge https://github.com/acme/loja/pull/12', ws: null } as Event)).toBe('Merge loja#12')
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
      // Como uma resposta: o texto dentro da caixa dela.
      const reply = document.createElement('div')
      reply.className = 'resposta'
      const probe = document.createElement('div')
      probe.className = 'text md'
      reply.append(probe)
      column.append(reply)
      const right = column.getBoundingClientRect().right
      const bad = pieces.filter((html) => {
        probe.innerHTML = html
        return probe.scrollWidth > probe.clientWidth + 1 || probe.getBoundingClientRect().right > right
      })
      reply.remove()
      return bad.length
    }, pieces)
    expect(overflow).toBe(0)

    // Nos itens de um trabalho, a nota longa segue o texto: não o espreme numa coluna.
    const narrow = await page.evaluate(() => {
      const box = document.createElement('div')
      box.style.width = '420px'
      box.innerHTML = `<ul class="partes"><li><span>${'etiquetar as caixas do estoque antes do inventário '.repeat(2)}</span><em>${'sem leitor de código na bancada para testar '.repeat(2)}</em></li></ul>`
      document.body.append(box)
      const width = box.querySelector('li')!.querySelector('span')!.getBoundingClientRect().width
      box.remove()
      return width
    })
    expect(narrow).toBeGreaterThan(300)

    // O cartão de uma mensagem do Slack mostra o texto como ele chega lá.
    await box.fill('responde no fio do time que voltou por outro motivo')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    // O texto que cabe aparece inteiro, como ele é.
    await expect(card.getByTestId('texto-do-cartao')).toHaveText(/pela importação em lote, não pelo webhook/)
    await expect(card.locator('blockquote strong')).toHaveText('importação em lote')

    // Depois da resposta alta, a conversa continua seguindo o fim: o cartão fica à vista.
    await expect.poll(() => page.locator('.talk').evaluate((e) => e.scrollHeight - e.scrollTop - e.clientHeight)).toBeLessThan(40)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('no app: o HTML de um texto aparece como texto, e a janela só roda o que é da interface', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.getByRole('button', { name: 'Memória', exact: true }).click()
    const memory = page.getByRole('dialog', { name: 'Memória' })
    await memory.locator('summary', { hasText: 'Frentes' }).click()
    const front = memory.locator('[data-testid^="frente-"]').first()
    await front.locator('summary').click()
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    await front.locator('textarea').fill('veja <code> <u/title=x>sublinhado')
    await front.getByRole('button', { name: 'Salvar' }).click()
    const card = front.locator('.cartao-frente')
    await expect(card).toHaveText('veja <code> <u/title=x>sublinhado')
    await expect(card.locator('p > *')).toHaveCount(0)

    // A interface vem do esquema próprio: um arquivo do disco não roda nela, nem um de fora de `dist/`.
    expect(page.url()).toBe('leme://app/index.html')
    const outside = path.join(demo, 'fora.js')
    fs.writeFileSync(outside, '')
    const run = (src: string) =>
      page.evaluate(
        (src) =>
          new Promise<string>((done) => {
            const s = Object.assign(document.createElement('script'), { src, onload: () => done('rodou'), onerror: () => done('barrado') })
            document.head.append(s)
          }),
        src,
      )
    expect(await run('leme://app/inter-OFL.txt')).toBe('rodou')
    for (const src of [pathToFileURL(outside).href, 'leme://app/..%2fpreload.cjs', 'leme://outro/inter-OFL.txt']) expect(await run(src), src).toBe('barrado')

    // Sem clique, nada abre: a página que tenta navegar sozinha fica onde está. Por último, porque o
    // Playwright espera essa navegação, que nunca termina, antes do próximo clique.
    await page.evaluate(() => {
      Object.assign(document.createElement('a'), { href: 'https://example.com/sozinha' }).click()
      return new Promise((done) => setTimeout(done, 500))
    })
    expect(fs.existsSync(path.join(demo, 'links-abertos.txt'))).toBe(false)
    expect(page.url()).toBe('leme://app/index.html')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o cartão do Slack mostra a formatação sem esconder nada do que vai sair', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const show = async (id: number, sent: string | null, text = sent) => {
    const card = { t: 'proposal', id, ws: 'geral', at: 0, kind: sent ? 'envio' : 'card', title: 'Enviar no Slack', tier: 'T2', to: '#loja', text, sent, rationale: '', lines: [], boards: [], checks: [], bad: [], needs_enter: true, verb: 'Enviar', doing: 'Enviando', done: 'Enviado', summary: '', whole: true, tier_label: '', open: false, images: [] }
    await main(`require('electron').BrowserWindow.getAllWindows()[0].webContents.send('leme:out', ${JSON.stringify(card)})`)
    return page.getByTestId(`proposta-${id}`).getByTestId('texto-do-cartao')
  }
  const code = (s: string) => `\`\`\`${s}\`\`\``
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const text = await show(1, '**O que muda**\n• o _prazo_ e o `*.csv`\n\n[a página](https://example.com/x) para <@U0ANA|Ana>, <!channel> e https://example.com/?a=1&b=2')
    await expect(text.locator('strong')).toHaveText('O que muda')
    await expect(text.locator('em')).toHaveText('prazo')
    await expect(text.locator('code')).toHaveText('*.csv')
    // O endereço de um link e as menções ficam à vista.
    await expect(text).toContainText('a página (https://example.com/x) para <@U0ANA|Ana>, <!channel> e https://example.com/?a=1&b=2')
    // As linhas ficam como foram escritas, com os números delas, e nada sai pelo lado.
    const lines = `10. um\n12. dois\n2026. três\n${'>'.repeat(200)} quatro\n| a | b |`
    await expect(await show(2, `**oi**\n\n${lines}\n\n${code(`sql\nselect ${'x'.repeat(300)} fim`)}`)).toContainText(lines)
    const wide = await show(2, `**oi**\n\n${lines}\n\n${code(`sql\nselect ${'x'.repeat(300)} fim`)}`)
    await expect(wide.locator('strong')).toHaveText('oi')
    await expect(wide.locator('pre')).toHaveText(/^sql\nselect x+ fim$/)
    expect(await wide.evaluate((e) => [e, ...Array.from(e.querySelectorAll('*'))].filter((x) => x.scrollWidth > x.clientWidth + 1 && getComputedStyle(x).display !== 'inline').length)).toBe(0)
    // O que a formatação esconderia aparece como está escrito.
    await expect(await show(3, '**oi** [a](https://example.com/y "z")')).toHaveText('**oi** [a](https://example.com/y "z")')
    await expect(await show(5, '```\nrm a*b* c*d*')).toHaveText('```\nrm a*b* c*d*')
    await expect(await show(6, '**oi** [https://example.com/x](https://example.com/x)')).toHaveText('oi https://example.com/x (https://example.com/x)')
    // Os outros cartões continuam com o texto como ele é.
    await expect(await show(4, null, '*oi*')).toHaveText('*oi*')
  } finally {
    await close()
  }
})
