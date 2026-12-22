// Os ajustes depois da tela nova: a janela sem menu (e as teclas que eram dele), a tela de
// configurações e cada configuração guardada pelo núcleo, a verificação ortográfica em português, os
// sons (no fim, nunca pelo que volta ao reabrir), o painel recolhido e os três modos de leitura.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, killCore, launch, removeDir } from './app'
import { dictionaries } from './dicionarios'

/** Abre a tela de configurações (se fechada) na seção. */
async function section(page: Page, name: string) {
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  if (!(await dialog.isVisible())) await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
  await dialog.getByRole('navigation').getByRole('button', { name, exact: true }).click()
  await expect(dialog.getByRole('heading', { name })).toBeVisible()
  return dialog
}

/** O que o núcleo gravou em `app.toml`, na pasta de configuração do demo. */
const saved = (demo: string) => {
  const f = path.join(demo, 'config', 'app.toml')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
}

/** O que o botão direito teria mostrado (no demo o menu não abre: `main.cjs` anota em menu.txt). */
function menus(demo: string): { word: string; items: string[] }[] {
  const f = path.join(demo, 'menu.txt')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []
}

/** O começo de cada tentativa de baixar: o primeiro pedido dela, de qualquer idioma (um nome repetido abre a
 * seguinte). O leme conta o intervalo do primeiro idioma que falha, e não de um em particular. */
function attempts(asked: { name: string; at: number }[]): number[] {
  const starts: number[] = []
  let seen = new Set<string>()
  for (const { name, at } of asked) {
    if (!starts.length || seen.has(name)) {
      starts.push(at)
      seen = new Set()
    }
    seen.add(name)
  }
  return starts
}

/** Espera a conversa parar de mudar: a resposta aparece no ritmo de leitura, e o que vem depois
 * dela (o fim do turno, o bloco) chega logo atrás. */
async function settle(page: Page) {
  let last = ''
  for (let i = 0; i < 40; i++) {
    const now = await page.locator('.column').innerHTML()
    if (now === last) return
    last = now
    await page.waitForTimeout(300)
  }
}

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.locator('.done')).toHaveCount(done, { timeout: 30_000 })
}

test('a janela sem menu, e as teclas que eram dele: copiar, colar, desfazer, selecionar tudo e o zoom', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    // Com a barra de menu, a janela é 27 px mais alta que a página. No Linux sem tela a janela não tem
    // moldura (0 px); no Windows ela tem a barra de título nativa, e o processo principal anota o tamanho
    // dela em janela.txt: a diferença é exatamente a moldura, e o menu é nulo.
    const win = JSON.parse(fs.readFileSync(path.join(demo, 'janela.txt'), 'utf8')) as { frame: number; menu: boolean }
    expect(win.menu).toBe(false)
    expect(await page.evaluate(() => innerHeight)).toBe(800)
    expect(await page.evaluate(() => outerHeight - innerHeight)).toBe(process.platform === 'win32' ? win.frame : 0)

    const box = page.getByLabel('mensagem')
    await box.click()
    await page.keyboard.type('primeira linha')
    await page.keyboard.press('Control+A')
    await page.keyboard.press('Control+C')
    await page.keyboard.press('Delete')
    await expect(box).toHaveValue('')
    await page.keyboard.press('Control+V')
    await expect(box).toHaveValue('primeira linha')
    await page.keyboard.press('Control+Z')
    await expect(box).toHaveValue('')

    // O texto da resposta também se copia.
    await ask(page, 'a tabela_pedidos voltou a duplicar linha?', 1)
    await settle(page)
    await page.locator('.text.md p').first().selectText()
    await page.keyboard.press('Control+C')
    await box.click()
    await page.keyboard.press('Control+V')
    await expect(box).toHaveValue(/^Voltou, mas não pelo mesmo motivo/)

    // O botão direito na caixa: desfazer, recortar, copiar, colar e selecionar tudo.
    await box.click({ button: 'right' })
    await expect.poll(() => menus(demo).at(-1)?.items).toEqual(['Desfazer', 'Refazer', '—', 'Recortar', 'Copiar', 'Colar', '—', 'Selecionar tudo'])

    // O zoom: Ctrl+= aumenta (a página fica mais estreita em pixels CSS), Ctrl+- diminui, Ctrl+0 volta.
    const width = () => page.evaluate(() => innerWidth)
    await page.keyboard.press('Control+Equal')
    await expect.poll(width).toBeLessThan(1280)
    await page.keyboard.press('Control+Minus')
    await page.keyboard.press('Control+Minus')
    await expect.poll(width).toBeGreaterThan(1280)
    await page.keyboard.press('Control+0')
    await expect.poll(width).toBe(1280)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('as configurações: abrir pela engrenagem e por Ctrl+,, mudar cada uma, e ficam guardadas ao reabrir', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    const page = first.page
    try {
      // Ctrl+, abre, Esc fecha.
      await page.locator('body').press('Control+Comma')
      const dialog = page.getByRole('dialog', { name: 'Configurações' })
      await expect(dialog).toBeVisible()
      await expect(dialog.getByRole('navigation').getByRole('button')).toHaveText(['Aparência', 'Conversa', 'Leitura', 'Editor', 'Sons', 'Voz', 'Notificações', 'Agenda', 'Análises', 'Atalho', 'Sobre'])
      await page.keyboard.press('Escape')
      await expect(dialog).toBeHidden()

      // Aparência: o tema troca o da janela (testa claro e escuro independente do tema do sistema).
      const dark = () => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches)
      const theme = (await section(page, 'Aparência')).getByLabel('Claro ou escuro')
      await theme.selectOption('claro')
      await expect.poll(dark).toBe(false)
      await theme.selectOption('escuro')
      await expect.poll(dark).toBe(true)
      // As cores: três temas com amostra, o Papel de começo, e a troca é na hora.
      const looks = await section(page, 'Aparência')
      await expect(looks.getByRole('radiogroup', { name: 'Cores' }).getByRole('radio')).toHaveText(['Papel', 'Grafite', 'Petróleo'])
      await expect(looks.getByRole('radio', { name: 'Papel' })).toBeChecked()
      const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor)
      const papel = await bg()
      await looks.getByRole('radio', { name: 'Grafite' }).click()
      await expect(page.locator('html')).toHaveAttribute('data-palette', 'grafite')
      await expect.poll(bg).not.toBe(papel)
      // Conversa: o modo de leitura, com a frase do modo escolhido.
      const talk = await section(page, 'Conversa')
      await expect(talk.getByLabel('Modo de leitura')).toHaveValue('no-fim')
      await talk.getByLabel('Modo de leitura').selectOption('no-lugar')
      await expect(talk.getByText(/nunca anda sozinha/)).toBeVisible()
      // Leitura: as pastas que o leme lê além dos repositórios; vazia de começo, uma ficha por pasta.
      const reading = await section(page, 'Leitura')
      const folders = reading.getByTestId('pastas').locator('li > span')
      await expect(folders).toHaveCount(0)
      for (const f of ['~/notas', ' /srv/base/ ', '~/notas']) {
        await reading.getByLabel('Acrescentar pasta').fill(f)
        await reading.getByLabel('Acrescentar pasta').press('Enter')
      }
      await expect(folders).toHaveText(['~/notas', '/srv/base'])
      await expect(reading.getByLabel('Acrescentar pasta')).toHaveValue('')
      await reading.getByRole('button', { name: 'Tirar /srv/base' }).click()
      await expect(folders).toHaveText(['~/notas'])
      // Editor: a verificação ortográfica e os idiomas, pt-BR e en-US de começo.
      const editor = await section(page, 'Editor')
      await expect(editor.getByTestId('idiomas').locator('li > span')).toHaveText(['português (Brasil)', 'inglês (Estados Unidos)'])
      await editor.getByRole('button', { name: 'Tirar inglês (Estados Unidos)' }).click()
      await editor.getByLabel('Acrescentar idioma').selectOption('es')
      await expect(editor.getByTestId('idiomas').locator('li > span')).toHaveText(['português (Brasil)', 'espanhol'])
      await editor.getByRole('switch', { name: 'Verificação ortográfica' }).uncheck()
      await expect(editor.getByTestId('idiomas')).toBeHidden()
      // Sons: «a resposta terminou» e «precisa de você» ligados de começo; a tarefa liga aqui.
      const sounds = await section(page, 'Sons')
      await expect(sounds.getByRole('switch', { name: 'A resposta terminou' })).toBeChecked()
      await expect(sounds.getByRole('switch', { name: 'Precisa de você' })).toBeChecked()
      await expect(sounds.getByRole('switch', { name: 'Uma tarefa terminou' })).not.toBeChecked()
      await sounds.getByRole('switch', { name: 'Uma tarefa terminou' }).check()
      await sounds.getByLabel('Som de precisa de você').selectOption('bolha')
      await sounds.getByLabel('Volume').focus()
      await page.keyboard.press('ArrowLeft')
      await page.keyboard.press('ArrowLeft')
      // Sobre: a versão e a atualização (no demo, não há).
      const about = await section(page, 'Sobre')
      await expect(about.getByTestId('versao')).toHaveText(/^leme \d+\.\d+\.\d+/)
      await expect(about.getByTestId('atualizacao')).toHaveText('só no app instalado')

      // O núcleo gravou cada uma.
      await expect.poll(() => saved(demo)).toContain('volume = 0.5\n')
      const toml = saved(demo)
      for (const line of ['theme = "escuro"', 'palette = "grafite"', 'reading = "no-lugar"', 'spellcheck = false', 'languages = ["pt-BR", "es"]', 'folders = ["~/notas"]', 'tone = "bolha"']) {
        expect(toml).toContain(line)
      }
      expect(toml).toMatch(/\[sounds\.task\]\non = true/)
    } finally {
      await first.close()
    }

    // Reaberto, o app volta com tudo como ficou.
    const again = await launch({ demo })
    try {
      const page = again.page
      await expect.poll(() => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches)).toBe(true)
      await expect(page.locator('html')).toHaveAttribute('data-palette', 'grafite')
      await expect((await section(page, 'Aparência')).getByRole('radio', { name: 'Grafite' })).toBeChecked()
      await expect((await section(page, 'Conversa')).getByLabel('Modo de leitura')).toHaveValue('no-lugar')
      await expect((await section(page, 'Leitura')).getByTestId('pastas').locator('li > span')).toHaveText(['~/notas'])
      await expect((await section(page, 'Editor')).getByRole('switch', { name: 'Verificação ortográfica' })).not.toBeChecked()
      const sounds = await section(page, 'Sons')
      await expect(sounds.getByRole('switch', { name: 'Uma tarefa terminou' })).toBeChecked()
      await expect(sounds.getByLabel('Som de precisa de você')).toHaveValue('bolha')
      await expect(sounds.getByLabel('Volume')).toHaveValue('0.5')
    } finally {
      await again.close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('a verificação ortográfica em português: a frase certa sem marca, a palavra errada com sugestões', async () => {
  const demo = demoDir()
  const local = await dictionaries()
  const { page, close } = await launch({ demo, env: local.env })
  try {
    // A tela diz enquanto baixam. Se cair, o erro traz o texto do aviso de cada idioma.
    const editor = await section(page, 'Editor')
    await expect(editor.getByTestId('idiomas').locator('li.warn small')).toHaveText([], { timeout: 30_000 })
    await page.keyboard.press('Escape')

    const box = page.getByLabel('mensagem')
    const right = async (word: string) => {
      const n = menus(demo).length
      // Digitada, como o operador: o Chromium confere a palavra quando ela termina.
      await box.fill('')
      await box.pressSequentially(`${word} `)
      await box.click({ button: 'right', position: { x: 4, y: 10 } })
      await expect.poll(() => menus(demo).length).toBe(n + 1)
      return menus(demo).at(-1)!
    }
    // A palavra errada: o menu traz as sugestões do dicionário em português e «adicionar». Sem aviso
    // na tela não quer dizer baixado, e o inglês sozinho já marca a palavra: espera a sugestão que só
    // o português dá.
    await expect.poll(async () => (await right('pedidu')).items, { timeout: 30_000 }).toContain('pedido')
    const wrong = menus(demo).at(-1)!
    expect(wrong.word).toBe('pedidu')
    expect(wrong.items).toContain('Adicionar ao dicionário')
    // Cada palavra de uma frase em português: nenhuma marcada.
    for (const word of 'a importação em lote grava antes de conferir a chave do pedido'.split(' ')) {
      expect((await right(word)).word, word).toBe('')
    }
  } finally {
    await close()
    local.close()
    await removeDir(demo)
  }
})

test('o dicionário que não baixa: a tela diz, e o leme tenta de novo sozinho, cada vez mais espaçado e quando a rede volta', async () => {
  const local = await dictionaries()
  local.up = false
  const { page, close } = await launch({ env: local.env })
  try {
    // Só o português: no Windows, o inglês é do corretor do próprio sistema, que não baixa nada.
    const says = (await section(page, 'Editor')).getByTestId('idiomas').locator('li.warn', { hasText: 'português' }).locator('small')
    await expect(says).toHaveText([/^sem dicionário: /])
    const asked = () => local.asked.filter((a) => a.name.startsWith('pt-br'))
    await expect.poll(() => asked().length, { timeout: 20_000 }).toBe(3)
    const [first, second, third] = attempts(local.asked)
    expect(second - first).toBeGreaterThan(1900)
    expect(third - second).toBeGreaterThan(3900)
    // A próxima seria só dali a 8 s: a rede que volta não espera por ela.
    local.up = true
    await page.context().setOffline(true)
    await page.context().setOffline(false)
    await expect(says).toHaveText([], { timeout: 4_000 })
    expect(asked()).toHaveLength(4)
  } finally {
    await close()
    local.close()
  }
})

test('o dicionário que baixa e não se grava: a tela diz, e as tentativas se espaçam', async () => {
  test.skip(process.platform === 'win32', 'no Windows, o Chromium grava na raiz do perfil quando a pasta não aceita')
  const demo = demoDir()
  // Um arquivo no lugar da pasta, no perfil: o download chega e não tem onde ficar.
  fs.mkdirSync(path.join(demo, 'electron'))
  fs.writeFileSync(path.join(demo, 'electron', 'Dictionaries'), '')
  const local = await dictionaries()
  const { page, close } = await launch({ demo, env: local.env })
  try {
    const says = (await section(page, 'Editor')).getByTestId('idiomas').locator('li.warn', { hasText: 'português' }).locator('small')
    const asked = () => local.asked.filter((a) => a.name.startsWith('pt-br'))
    await expect.poll(() => asked().length, { timeout: 20_000 }).toBe(3)
    const [first, second, third] = attempts(local.asked)
    expect(second - first).toBeGreaterThan(1900)
    expect(third - second).toBeGreaterThan(3900)
    await expect(says).toHaveText([/^sem dicionário: /])
  } finally {
    await close()
    local.close()
    await removeDir(demo)
  }
})

test('a ortografia desligada: para de tentar e não marca; religada, baixa na hora', async () => {
  const demo = demoDir()
  const local = await dictionaries()
  local.up = false
  const { page, close } = await launch({ demo, env: local.env })
  try {
    const flip = async () => {
      await (await section(page, 'Editor')).getByRole('switch', { name: 'Verificação ortográfica' }).click()
      await page.keyboard.press('Escape')
    }
    const asked = () => local.asked.length
    await expect.poll(asked).toBeGreaterThanOrEqual(2)
    await flip()
    await page.waitForTimeout(500)
    const before = asked()
    // A próxima tentativa sairia em 2 s, ou em 4 s.
    await page.waitForTimeout(5000)
    expect(asked()).toBe(before)
    local.up = true
    await flip()
    await expect.poll(asked, { timeout: 2000 }).toBeGreaterThan(before)
    const says = (await section(page, 'Editor')).getByTestId('idiomas').locator('li.warn small')
    await expect(says).toHaveText([])
    // Desligada com os dicionários já baixados: a palavra errada não é marcada.
    await page.keyboard.press('Escape')
    await flip()
    const box = page.getByLabel('mensagem')
    await box.pressSequentially('pedidu ')
    await box.click({ button: 'right', position: { x: 4, y: 10 } })
    await expect.poll(() => menus(demo).length).toBe(1)
    expect(menus(demo)[0].word).toBe('')
  } finally {
    await close()
    local.close()
    await removeDir(demo)
  }
})

test('o download que nunca termina: a rede que volta começa outro', async () => {
  const local = await dictionaries()
  local.hang = true
  const { page, close } = await launch({ env: local.env })
  try {
    const says = (await section(page, 'Editor')).getByTestId('idiomas').locator('li.warn', { hasText: 'português' }).locator('small')
    await expect(says).toHaveText(['baixando o dicionário…'])
    const asked = () => local.asked.filter((a) => a.name.startsWith('pt-br')).length
    await expect.poll(asked).toBe(1)
    local.hang = false
    await page.context().setOffline(true)
    await page.context().setOffline(false)
    await expect(says).toHaveText([], { timeout: 4_000 })
    expect(asked()).toBe(2)
  } finally {
    await close()
    local.close()
  }
})

/** Conta cada nota tocada pelo Web Audio, desde o carregamento da página. */
function spy() {
  const w = window as unknown as { tones: number }
  w.tones = 0
  const start = OscillatorNode.prototype.start
  OscillatorNode.prototype.start = function (...a: Parameters<typeof start>) {
    w.tones++
    return start.apply(this, a)
  }
}

test('o som toca no fim da resposta e não pela conversa que volta ao recarregar ou quando o núcleo sobe de novo', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await ask(page, 'a tabela_pedidos voltou a duplicar linha?', 1)
    await page.addInitScript(spy)
    const tones = () => page.evaluate(() => (window as unknown as { tones: number }).tones)
    // Recarregar traz a conversa de volta, com a resposta que terminou: nenhum som.
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('.done')).toHaveCount(1)
    await page.waitForTimeout(500)
    expect(await tones()).toBe(0)

    // Uma resposta nova: o som da resposta.
    await ask(page, 'e a importação em lote?', 2)
    await expect.poll(tones).toBeGreaterThan(0)
    const after = await tones()

    // O núcleo cai e sobe de novo: a conversa inteira volta, sem som.
    killCore(demo)
    // O core.pid some com o núcleo, antes de o novo (500 ms depois) gravar o dele: o número não sobra
    // para o Windows dar a outro processo.
    await expect.poll(() => fs.existsSync(path.join(demo, 'core.pid')), { intervals: [20] }).toBe(false)
    await expect(page.getByTestId('link')).toHaveText('religando')
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('.done')).toHaveCount(2)
    await page.waitForTimeout(500)
    expect(await tones()).toBe(after)

    // «Ouvir» toca; com o som da resposta desligado, a resposta não toca.
    const sounds = await section(page, 'Sons')
    await sounds.getByRole('button', { name: 'Ouvir a resposta terminou' }).click()
    await expect.poll(tones).toBeGreaterThan(after)
    await sounds.getByRole('switch', { name: 'A resposta terminou' }).uncheck()
    await page.keyboard.press('Escape')
    const quiet = await tones()
    await ask(page, 'e o webhook?', 3)
    await page.waitForTimeout(500)
    expect(await tones()).toBe(quiet)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o painel recolhe numa faixa que conta em âmbar o que precisa de você, abre com um clique e fica como estava', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const page = first.page
      await page.getByRole('button', { name: 'Recolher as tarefas (Ctrl+B)' }).click()
      const strip = page.getByTestId('tarefas-recolhidas')
      await expect(strip).toBeVisible()
      await expect(page.getByTestId('tarefas')).toBeHidden()
      // A conversa fica com a largura que era do painel.
      expect((await page.locator('.main').boundingBox())!.width).toBeGreaterThan(1200)
      // Um trabalho que pergunta algo: a faixa conta, em âmbar.
      await ask(page, 'começa um trabalho na loja para conferir a raiz', 1)
      await expect(strip.getByTestId('recolhidas-precisa')).toHaveText('1', { timeout: 20_000 })
      await strip.getByRole('button').click()
      await expect(page.getByTestId('tarefas')).toBeVisible()
      // Ctrl+B recolhe de novo, e assim fica.
      await page.locator('body').press('Control+B')
      await expect(strip).toBeVisible()
      await expect.poll(() => saved(demo)).toContain('panel_closed = true')
    } finally {
      await first.close()
    }
    const again = await launch({ demo })
    try {
      await expect(again.page.getByTestId('tarefas-recolhidas')).toBeVisible()
      await again.page.locator('body').press('Control+B')
      await expect(again.page.getByTestId('tarefas')).toBeVisible()
    } finally {
      await again.close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('os três modos de leitura, com uma resposta longa chegando fora do fim', async () => {
  const { page, close } = await launch()
  try {
    const talk = page.locator('.talk')
    const gap = () => talk.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)
    const top = () => talk.evaluate((el) => el.scrollTop)
    const news = page.getByTestId('novas')
    // Uma conversa mais alta que a janela.
    await ask(page, 'a tabela_pedidos voltou a duplicar linha?', 1)
    await ask(page, 'e a importação em lote?', 2)
    const mode = async (m: string) => {
      await (await section(page, 'Conversa')).getByLabel('Modo de leitura').selectOption(m)
      await page.keyboard.press('Escape')
    }
    const send = async (text: string) => {
      const box = page.getByLabel('mensagem')
      await box.fill(text)
      await box.press('Enter')
    }

    // Acompanhar quando estiver no fim (o padrão): fora do fim, a conversa fica, e o botão leva ao fim.
    await send('e o webhook?')
    await expect(page.getByTestId('partial')).toBeVisible()
    await talk.evaluate((el) => (el.scrollTop = 0))
    await expect(news).toBeVisible()
    await expect(news).toHaveText(/^\d+ novas? ↓$/)
    await expect(page.locator('.done')).toHaveCount(3)
    expect(await top()).toBeLessThan(5)
    await news.click()
    await expect.poll(gap).toBeLessThan(40)
    await expect(news).toBeHidden()

    // Acompanhar sempre: mesmo fora do fim, a conversa vai ao fim quando chega texto.
    await mode('sempre')
    await send('e o lote de ontem?')
    await expect(page.getByTestId('partial')).toBeVisible()
    await talk.evaluate((el) => (el.scrollTop = 0))
    await expect.poll(gap).toBeLessThan(40)
    await expect(page.locator('.done')).toHaveCount(4)
    await expect.poll(gap).toBeLessThan(40)
    await expect(news).toBeHidden()

    // Ficar no lugar: a mensagem do operador leva ao fim, mas a resposta cresce abaixo, sem mexer na
    // conversa; o botão aparece.
    await mode('no-lugar')
    await send('e a correção, entra quando?')
    await expect(page.locator('.mine').last()).toHaveText('e a correção, entra quando?')
    await expect(page.getByTestId('partial')).toBeVisible()
    const at = await top()
    await expect(news).toBeVisible()
    await expect(page.locator('.done')).toHaveCount(5)
    expect(Math.abs((await top()) - at)).toBeLessThan(5)
    expect(await gap()).toBeGreaterThan(40)
    await news.click()
    await expect.poll(gap).toBeLessThan(40)
  } finally {
    await close()
  }
})

test('a janela abre já nas cores da última vez, antes das configurações chegarem', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  try {
    const looks = await section(first.page, 'Aparência')
    await looks.getByRole('radio', { name: 'Petróleo' }).click()
    await looks.getByLabel('Claro ou escuro').selectOption('escuro')
    // O processo principal guarda o tema e a cor de fundo que a tela mostrou, para a janela nascer nela.
    const cache = path.join(demo, 'electron', 'aparencia.json')
    await expect.poll(() => fs.existsSync(cache) && fs.readFileSync(cache, 'utf8')).toContain('rgb(15, 27, 30)')
    expect(JSON.parse(fs.readFileSync(cache, 'utf8'))).toEqual({ theme: 'escuro', palette: 'petroleo', layout: 'fio', bg: 'rgb(15, 27, 30)' })
  } finally {
    await first.close()
  }

  const again = await launch({ demo })
  try {
    // O quadro antes da primeira pintura da página recarregada: as configurações voltam do processo
    // principal depois dele, então só o que a tela guardou da última vez o pode ter colorido.
    await again.page.addInitScript(() => {
      requestAnimationFrame(() => {
        ;(window as unknown as { first: unknown }).first = {
          palette: document.documentElement.dataset.palette,
          bg: getComputedStyle(document.body).backgroundColor,
          dark: matchMedia('(prefers-color-scheme: dark)').matches,
        }
      })
    })
    await again.page.reload()
    await expect.poll(() => again.page.evaluate(() => (window as unknown as { first?: unknown }).first)).toEqual({ palette: 'petroleo', bg: 'rgb(15, 27, 30)', dark: true })
  } finally {
    await again.close()
  }
})
