// A disposição «Doca» ao lado do «Fio»: a escolha em Configurações › Aparência (junto das cores e do claro ou
// escuro, as três independentes e guardadas no app.toml), a doca vazia, com 1, com 12 e com um trabalho que
// precisa de você, responder e parar pelo ladrilho, a gaveta, a janela baixa e o teclado.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

/** Uma pasta de demo que já abre na Doca (o `app.toml` com só a chave que importa). */
function docaDemo(): string {
  const demo = demoDir()
  fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'config', 'app.toml'), 'layout = "doca"\n')
  return demo
}

/** Ligado e já na Doca: as configurações chegam um pouco depois do «ligado», e sob carga um Ctrl+B antes delas cai no Fio. */
async function ready(page: Page) {
  await expect(page.getByTestId('link')).toHaveText('ligado')
  await expect(page.locator('html')).toHaveAttribute('data-layout', 'doca')
  await expect(page.getByTestId('contador')).toHaveAttribute('aria-expanded', 'false')
}

const tiles = (page: Page) => page.locator('[data-testid^="ladrilho-"]')
const layout = (page: Page) => page.evaluate(() => document.documentElement.dataset.layout)

test('as três escolhas, juntas: disposição, cores e claro ou escuro; trocam na hora e ficam ao reabrir', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  try {
    const page = first.page
    // De começo, o Fio, com o painel à direita e sem doca.
    await expect(page.getByTestId('tarefas')).toBeVisible()
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await expect(dialog.getByRole('radio', { name: 'Fio' })).toBeChecked()
    await dialog.getByRole('radio', { name: 'Doca' }).click()
    await expect(page.locator('html')).toHaveAttribute('data-layout', 'doca')
    await dialog.getByRole('radio', { name: 'Grafite' }).click()
    await dialog.getByLabel('Claro ou escuro').selectOption('escuro')
    await expect(page.locator('html')).toHaveAttribute('data-palette', 'grafite')
    await page.keyboard.press('Escape')
    // Na Doca o painel é uma gaveta: fechada, o painel não está na tela.
    await expect(page.getByTestId('tarefas')).toHaveCount(0)
    const tomlPath = path.join(demo, 'config', 'app.toml')
    const readToml = () => (fs.existsSync(tomlPath) ? fs.readFileSync(tomlPath, 'utf8') : '')
    await expect.poll(readToml).toContain('layout = "doca"')
    await expect.poll(readToml).toContain('palette = "grafite"')
    await expect.poll(readToml).toContain('theme = "escuro"')
    // A última aparência fica no perfil do app, para a janela nascer nela.
    const cache = path.join(demo, 'electron', 'aparencia.json')
    await expect
      .poll(() => (fs.existsSync(cache) ? JSON.parse(fs.readFileSync(cache, 'utf8')) : {}))
      .toMatchObject({ layout: 'doca', palette: 'grafite', theme: 'escuro' })
  } finally {
    await first.close()
  }
  // Reaberto: igual, e o quadro antes da primeira pintura já é o da Doca.
  const again = await launch({ demo })
  try {
    const page = again.page
    await page.addInitScript(() => {
      requestAnimationFrame(() => {
        ;(window as unknown as { first: unknown }).first = { layout: document.documentElement.dataset.layout, palette: document.documentElement.dataset.palette }
      })
    })
    await page.reload()
    await expect.poll(() => page.evaluate(() => (window as unknown as { first?: unknown }).first)).toEqual({ layout: 'doca', palette: 'grafite' })
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await expect(dialog.getByRole('radio', { name: 'Doca' })).toBeChecked()
    await expect(dialog.getByRole('radio', { name: 'Grafite' })).toBeChecked()
    await expect(dialog.getByLabel('Claro ou escuro')).toHaveValue('escuro')
  } finally {
    await again.close()
  }
})

test('a doca vazia não ocupa altura; com 1 trabalho aparece o ladrilho, e a conversa fica com uma linha', async () => {
  const { page, close } = await launch({ demo: docaDemo() })
  try {
    await ready(page)
    expect(await layout(page)).toBe('doca')
    await expect(page.getByTestId('doca')).toHaveCount(0)
    const talk = await page.locator('.talk').boundingBox()
    const composer = await page.locator('.composer').boundingBox()
    // Nenhum espaço entre a conversa e a caixa de mensagem além da própria caixa.
    expect(Math.round(talk!.y + talk!.height)).toBe(Math.round(composer!.y))

    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const tile = tiles(page)
    await expect(tile).toHaveCount(1)
    await expect(tile.locator('header .t-kind')).toHaveText('trabalho')
    await expect(tile.locator('b')).toHaveText('listar a raiz')
    await expect(tile.locator('.t-time')).toHaveText(/^\d+ s$/)
    await expect(tile.getByRole('button', { name: /^parar (o trabalho|a pesquisa|a análise)$/ })).toBeVisible()
    // O ladrilho fica logo acima da caixa de mensagem.
    const dock = await page.getByTestId('doca').boundingBox()
    const box = await page.locator('.composer').boundingBox()
    expect(Math.round(dock!.y + dock!.height)).toBeLessThanOrEqual(Math.round(box!.y))
    // Na conversa, uma linha no lugar do bloco; ao parar, o resultado chega como o bloco do fim.
    const line = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(line).toHaveClass(/folded/)
    await expect(page.locator('section.block')).toHaveCount(0)
    await tile.getByRole('button', { name: /^parar (o trabalho|a pesquisa|a análise)$/ }).click()
    await expect(tiles(page)).toHaveCount(0)
    await expect(page.getByTestId('doca')).toHaveCount(0)
    await expect(page.locator('section.block[data-testid^="bloco-trabalho:"]')).toBeVisible()
  } finally {
    await close()
  }
})

test('com 12 trabalhos: até 4 ladrilhos, o que precisa de você primeiro, e «todo o trabalho» abre a gaveta', async () => {
  const demo = docaDemo()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    await expect(tiles(page)).toHaveCount(4)
    await expect(tiles(page).first()).toHaveClass(/precisa-de-voce/)
    await expect(tiles(page).first().locator('header .t-kind')).toHaveText('precisa de você')
    const all = page.getByTestId('doca-tudo')
    await expect(all).toHaveText(/todo o trabalho\+\d+/)
    // A gaveta fechada: o painel não está lá. O contador do topo a abre, e Esc a fecha.
    await expect(page.getByTestId('tarefas')).toHaveCount(0)
    await all.click()
    const drawer = page.getByTestId('tarefas')
    await expect(drawer).toBeVisible()
    await expect(drawer.getByTestId('tarefas-conta')).toHaveText('13 rodando · 1 precisa de você')
    await expect(drawer.getByTestId('grupo-precisa')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(drawer).toHaveCount(0)
    await page.getByTestId('contador').click()
    await expect(drawer).toBeVisible()
    await expect(page.getByTestId('contador')).toHaveAttribute('aria-expanded', 'true')
    await page.getByRole('button', { name: 'Fechar a gaveta (Ctrl+B)' }).click()
    await expect(drawer).toHaveCount(0)
    // Ctrl+B abre e fecha.
    await page.locator('body').press('Control+b')
    await expect(drawer).toBeVisible()
    await page.locator('body').press('Control+b')
    await expect(drawer).toHaveCount(0)
  } finally {
    await close()
  }
})

test('responder pelo ladrilho: as mesmas opções e o mesmo caminho do painel', async () => {
  const { page, close } = await launch({ demo: docaDemo() })
  try {
    await ready(page)
    await say(page, 'começa um trabalho na loja para conferir a raiz')
    const ask = page.locator('[data-testid^="ladrilho-trabalho:"].precisa-de-voce')
    await expect(ask).toHaveCount(1, { timeout: 20_000 })
    await expect(ask.locator('.t-step')).toHaveText('Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await expect(ask.locator('.opts button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    // O ladrilho inteiro abre a tarefa (o título é o botão), então não há «abrir» nem «responder»; «parar» é um ícone com nome.
    await expect(ask.getByRole('button', { name: /^(abrir|responder)$/ })).toHaveCount(0)
    await expect(ask.getByRole('button', { name: /^parar (o trabalho|a pesquisa|a análise)$/ })).toBeVisible()
    await ask.getByRole('button', { name: 'Só as visíveis' }).click()
    // A resposta foi ao trabalho: o ladrilho volta a rodar e termina.
    await expect(page.locator('[data-testid^="ladrilho-trabalho:"].rodando')).toHaveCount(1)
    await expect(tiles(page)).toHaveCount(0, { timeout: 90_000 })
    await expect(page.locator('[data-testid^="pergunta-"] header b')).toHaveText('Você respondeu')

  } finally {
    await close()
  }
})

test('parar pelo ladrilho: o trabalho fica parado, como pelo painel', async () => {
  const { page, close } = await launch({ demo: docaDemo() })
  try {
    await ready(page)
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const run = page.locator('[data-testid^="ladrilho-trabalho:"]')
    await expect(run).toHaveCount(1)
    await run.getByRole('button', { name: /^parar (o trabalho|a pesquisa|a análise)$/ }).click()
    await expect(run).toHaveCount(0)
    await page.getByTestId('contador').click()
    const job = page.locator('[data-testid^="tarefa-trabalho:"]').filter({ hasText: 'listar a raiz' })
    await expect(job.locator('.state')).toHaveText('parado')
    await expect(job.locator('.summary')).toHaveText('parou a seu pedido')
  } finally {
    await close()
  }
})

test('trocar de layout no meio de um trabalho não perde o que se digita nem o que roda', async () => {
  const { page, close } = await launch({ demo: docaDemo() })
  try {
    await ready(page)
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    await expect(tiles(page)).toHaveCount(1)
    await page.getByLabel('mensagem').fill('um rascunho que ainda não mandei')
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('radio', { name: 'Fio' }).click()
    await page.keyboard.press('Escape')
    expect(await layout(page)).toBe('fio')
    await expect(tiles(page)).toHaveCount(0)
    await expect(page.getByLabel('mensagem')).toHaveValue('um rascunho que ainda não mandei')
    await expect(page.locator('[data-testid^="tarefa-trabalho:"] .state')).toHaveText('rodando')
    // E de volta.
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    await dialog.getByRole('radio', { name: 'Doca' }).click()
    await page.keyboard.press('Escape')
    await expect(tiles(page)).toHaveCount(1)
    await expect(page.getByLabel('mensagem')).toHaveValue('um rascunho que ainda não mandei')
  } finally {
    await close()
  }
})

test('janela baixa: a doca não espreme a conversa; teclado e leitor de tela chegam aos ladrilhos', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    await expect(tiles(page)).toHaveCount(4)
    await page.setViewportSize({ width: 1100, height: 480 })
    // A conversa mantém bem mais de 40% da janela, e a doca no máximo um terço (com a linha de espera, se vier).
    await expect.poll(async () => (await page.locator('.talk').boundingBox())!.height).toBeGreaterThan(480 * 0.4)
    expect((await page.getByTestId('doca').boundingBox())!.height).toBeLessThan(480 * 0.36)

    // O leitor de tela: a região da doca e cada ladrilho com o tipo, o título e o estado.
    await expect(page.getByRole('region', { name: 'Trabalho em andamento' })).toBeVisible()
    await expect(page.getByRole('article', { name: /^trabalho: .*, precisa de você$/ })).toHaveCount(1)
    // O teclado: de dentro da caixa de mensagem, Shift+Tab sai para a doca, e Enter num botão do ladrilho age.
    await page.getByLabel('mensagem').focus()
    await page.keyboard.press('Shift+Tab')
    expect(await page.evaluate(() => !!document.activeElement?.closest('.dock'))).toBe(true)
    await page.keyboard.press('Shift+Tab')
    expect(await page.evaluate(() => !!document.activeElement?.closest('.dock'))).toBe(true)
  } finally {
    await close()
  }
})

test('a análise que roda é um ladrilho como a pesquisa e o trabalho, e o contador a conta', async () => {
  const { page, close } = await launch({ demo: docaDemo() })
  try {
    await ready(page)
    // A análise do demo dura pouco: um observador guarda o que o ladrilho e o contador mostraram, em vez de contar com pegá-la a tempo.
    await page.evaluate(() => {
      const seen: Record<string, string> = ((window as unknown as { seen: Record<string, string> }).seen = {})
      new MutationObserver(() => {
        const tile = document.querySelector('[data-testid^="ladrilho-analise:"]')
        if (!tile || seen.kind) return
        seen.kind = tile.querySelector('.t-kind')?.textContent ?? ''
        seen.title = tile.querySelector('b')?.textContent ?? ''
        seen.time = tile.querySelector('.t-time')?.textContent ?? ''
        seen.count = document.querySelector('[data-testid="contador"]')?.textContent ?? ''
      }).observe(document.body, { childList: true, subtree: true, characterData: true })
    })
    await say(page, 'investiga na loja por que a importação em lote está lenta')
    await expect.poll(() => page.evaluate(() => (window as unknown as { seen: Record<string, string> }).seen.kind), { timeout: 40_000 }).toBe('análise')
    const seen = await page.evaluate(() => (window as unknown as { seen: Record<string, string> }).seen)
    expect(seen.title).toBe('importação lenta')
    expect(seen.time).toMatch(/^\d+ s$/)
    expect(seen.count).toContain('rodando')
  } finally {
    await close()
  }
})

test('na Doca, a linha «PRs travadas» fica com os ladrilhos, logo acima da caixa de mensagem', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_PRS: 'zera' } })
  try {
    await ready(page)
    const line = page.getByTestId('esperam')
    await expect(line.locator('.ev-line')).toHaveText('2 PRs suas travadas · 1 review pedido')
    const l = await line.boundingBox()
    const c = await page.locator('.composer').boundingBox()
    expect(Math.round(l!.y + l!.height)).toBeLessThanOrEqual(Math.round(c!.y))
    await expect(page.locator('.column').getByTestId('esperam')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('um Esc, uma coisa: com a gaveta aberta ele só a fecha, e o rascunho fica', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    const box = page.getByLabel('mensagem')
    await box.fill('um rascunho')
    await box.press('Control+b')
    await expect(page.getByTestId('tarefas')).toBeVisible()
    // O foco foi para a gaveta; volta para a caixa ao fechar. Esc na caixa, com a gaveta aberta, só fecha a gaveta.
    await box.focus()
    await box.press('Escape')
    await expect(page.getByTestId('tarefas')).toHaveCount(0)
    await expect(box).toHaveValue('um rascunho')
    await box.press('Escape')
    await expect(box).toHaveValue('')
  } finally {
    await close()
  }
})

test('o foco da gaveta: vai para ela ao abrir, volta ao contador ou à caixa ao fechar, e na janela estreita o Tab não sai', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    const inDrawer = () => page.evaluate(() => !!document.activeElement?.closest('[data-testid="tarefas"]'))
    await page.getByTestId('contador').click()
    await expect(page.getByTestId('tarefas')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('contador')).toBeFocused()
    // Ctrl+B de dentro da caixa: ao fechar, o foco volta para a caixa.
    await page.getByLabel('mensagem').focus()
    await page.keyboard.press('Control+b')
    await expect(page.getByTestId('tarefas')).toBeFocused()
    await page.keyboard.press('Control+b')
    await expect(page.getByLabel('mensagem')).toBeFocused()
    // Janela estreita: a gaveta cobre a conversa e o Tab fica dentro dela, nos dois sentidos.
    await page.setViewportSize({ width: 800, height: 700 })
    await page.getByTestId('contador').click()
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press('Tab')
      expect(await inDrawer()).toBe(true)
    }
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press('Shift+Tab')
      expect(await inDrawer()).toBe(true)
    }
  } finally {
    await close()
  }
})

test('o contador diz quantos precisam de você a quem usa leitor de tela, e avisa com calma', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    await expect(page.getByRole('button', { name: /^1 precisa de você · abrir o painel das tarefas/ })).toBeVisible()
    const note = page.getByTestId('aviso-contador')
    await expect(note).toHaveAttribute('role', 'status')
    await expect(note).toHaveText('1 tarefa precisa de você')
  } finally {
    await close()
  }
})

test('o tamanho dos ladrilhos: uns 100 px, na largura da conversa, sem barra, e o anel diz «%»', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    await expect(tiles(page)).toHaveCount(4)
    const dock = await page.getByTestId('doca').boundingBox()
    const column = await page.locator('.composer').boundingBox()
    expect(Math.round(dock!.x)).toBe(Math.round(column!.x))
    expect(Math.round(dock!.width)).toBe(Math.round(column!.width))
    // Os que não pedem você ficam em ~100 px, todos do mesmo tamanho e alinhados embaixo.
    const calm = page.locator('[data-testid^="ladrilho-"]:not(.precisa-de-voce)')
    const boxes = await calm.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ h: r.height, b: r.bottom })))
    for (const b of boxes) expect(b.h).toBeLessThan(112)
    expect(new Set(boxes.map((b) => Math.round(b.b))).size).toBe(1)
    // Sem barra de rolagem: a fileira rola, mas nada aparece.
    expect(await page.locator('.dock-row').evaluate((el) => getComputedStyle(el).scrollbarWidth)).toBe('none')
    // O «todo o trabalho» fica fora da parte que rola.
    expect(await page.getByTestId('doca-tudo').evaluate((el) => !!el.closest('.dock-row'))).toBe(false)
    // O anel: «25%» (e «progresso 25%» para o leitor de tela), e sem anel quando não se sabe o progresso.
    const ring = page.locator('.ring').first()
    await expect(ring).toHaveText(/^\d+%$/)
    await expect(ring).toHaveAttribute('aria-label', /^progresso \d+%$/)
    await expect(page.locator('.ring', { hasText: /^0%$/ })).toHaveCount(0)
  } finally {
    await close()
  }
})

test('com 3 e com 6 perguntas entre 12 trabalhos: as que pedem você ficam à vista, e o botão avisa as que não couberam', async () => {
  for (const [n, hidden] of [[3, 0], [6, 2]] as const) {
    const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio', LEME_DEMO_PEDEM: String(n) } })
    try {
      await ready(page)
      await expect(page.getByTestId('contador')).toHaveText(`${n} precisam de você`)
      await expect(page.locator('[data-testid^="ladrilho-"].precisa-de-voce')).toHaveCount(Math.min(n, 4))
      // A fileira começa no começo: o primeiro ladrilho está inteiro dentro da conversa.
      expect(await page.locator('.dock-row').evaluate((el) => el.scrollLeft)).toBe(0)
      const first = await tiles(page).first().boundingBox()
      const dock = await page.getByTestId('doca').boundingBox()
      expect(first!.x).toBeGreaterThanOrEqual(dock!.x)
      const all = page.getByTestId('doca-tudo')
      if (hidden > 0) {
        await expect(all).toHaveText(`+${hidden} precisam de você`)
        await expect(all).toHaveClass(/urgent/)
      } else {
        await expect(all).toHaveText(/todo o trabalho\+\d+/)
        await expect(all).not.toHaveClass(/urgent/)
      }
    } finally {
      await close()
    }
  }
})

test('na Doca o lote de trabalhos é uma linha na conversa, sem repetir os ladrilhos', async () => {
  const { page, close } = await launch({ demo: docaDemo(), env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await ready(page)
    const batch = page.getByTestId('lote')
    await expect(batch).toHaveClass(/folded/)
    await expect(batch).toContainText('4 trabalhos')
    await expect(batch).toContainText(/\d rodando/)
    await expect(batch.locator('.b-rows')).toHaveCount(0)
  } finally {
    await close()
  }
})
