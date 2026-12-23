// Três ajustes de tela: as pastas da Leitura em linhas de largura inteira (caminho longo cortado no
// meio, numa linha só), o clique no fundo que fecha as Configurações, o Esc que fecha elas e a Memória (sem perder
// cartão por salvar), e o «Não vale mais» alinhado nas linhas de trecho da Memória. Com
// `LEME_SHOTS=<pasta>`, grava os prints (rode com `LEME_SCHEME=dark` para o escuro).
import { expect, test, type Locator, type Page } from '@playwright/test'
import path from 'node:path'
import { launch, say } from './app'

const shots = process.env.LEME_SHOTS
const shot = (page: Page, name: string) => (shots ? page.screenshot({ path: path.join(shots, name) }) : undefined)

const LONG = '~/.claude/plugins/data/um-plugin-com-nome-comprido/uma-pasta/outra-pasta-mais-funda/base'

/** O botão da lateral, o painel curto, «Todas as configurações» e a seção. */
async function openSettings(page: Page, section: string) {
  const dialog = page.getByTestId('configuracoes')
  if (!(await dialog.isVisible())) {
    await page.getByRole('button', { name: 'Configurações', exact: true }).click()
    await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
  }
  await dialog.getByRole('navigation').getByRole('button', { name: section, exact: true }).click()
  return dialog
}

const memoryButton = (page: Page) => page.getByRole('button', { name: 'Memória', exact: true })

/** O cartão da frente «pedidos», em edição, no painel da memória: as frentes vêm recolhidas. */
async function editFront(dialog: Locator) {
  await dialog.locator('summary', { hasText: 'Frentes' }).click()
  const front = dialog.getByTestId('frente-pedidos')
  await front.locator('summary').click()
  await front.getByRole('button', { name: 'Editar o cartão' }).click()
  return front
}

/** Um clique no fundo escurecido, fora do diálogo (que fica no meio da janela). */
const backdrop = (page: Page) => page.mouse.click(8, 8)

test('Leitura: as pastas em linhas de largura inteira, o caminho longo cortado no meio numa linha só', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const dialog = await openSettings(page, 'Leitura')
    for (const f of ['~/notas', LONG]) {
      await dialog.getByLabel('Acrescentar pasta').fill(f)
      await dialog.getByLabel('Acrescentar pasta').press('Enter')
    }
    const rows = dialog.getByTestId('pastas').locator('li')
    await expect(rows).toHaveCount(2)
    await shot(page, 'leitura.png')
    const [short, long] = await rows.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height))
    expect(long).toBe(short) // o caminho longo não quebra: a mesma altura da linha curta
    // a lista ocupa a largura do corpo da seção, e o campo de adicionar alinha com as linhas
    const body = (await dialog.locator('.s-body').boundingBox())!
    const list = (await rows.first().boundingBox())!
    const input = (await dialog.getByLabel('Acrescentar pasta').boundingBox())!
    expect(list.width).toBeGreaterThan(body.width * 0.85)
    expect(input.x).toBeCloseTo(list.x, 0)
    expect(input.width).toBeCloseTo(list.width, 0)
    // o caminho inteiro está no title, o começo e o fim aparecem, e o remover fica no fim da linha
    await expect(rows.nth(1)).toHaveAttribute('title', LONG)
    await expect(rows.nth(1)).toContainText('~/.claude')
    await expect(rows.nth(1)).toContainText('base')
    // o fim do caminho nunca é cortado: a barra e a última parte ficam inteiras, também com um nome
    // enorme ou uma parte só
    for (const f of ['~/x/' + 'n'.repeat(80), '/' + 'm'.repeat(90)]) {
      await dialog.getByLabel('Acrescentar pasta').fill(f)
      await dialog.getByLabel('Acrescentar pasta').press('Enter')
    }
    await expect(rows).toHaveCount(4)
    const tails = rows.locator('.path-tail')
    await expect(tails.nth(1)).toHaveText('/base')
    for (let i = 0; i < 4; i++) expect(await tails.nth(i).evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true)
    expect(await rows.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height))).toEqual([short, short, short, short])
    await shot(page, 'leitura.png')
    const x = (await rows.nth(1).getByRole('button').boundingBox())!
    expect(x.x + x.width).toBeGreaterThan(list.x + list.width - 14)
  } finally {
    await close()
  }
})

test('as Configurações fecham com o clique no fundo e com o Esc, e não com o arrasto de dentro para fora', async () => {
  const { page, close } = await launch()
  try {
    const dialog = await openSettings(page, 'Leitura')
    await backdrop(page)
    await expect(dialog).toBeHidden()

    await openSettings(page, 'Leitura')
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()

    // o arrasto que começa dentro (selecionando texto) e termina no fundo não fecha
    await openSettings(page, 'Leitura')
    const b = (await dialog.locator('.s-body p').first().boundingBox())!
    await page.mouse.move(b.x + 20, b.y + 8)
    await page.mouse.down()
    await page.mouse.move(8, 8, { steps: 6 })
    await page.mouse.up()
    await expect(dialog).toBeVisible()
    // o que se digitou num campo que se salva ao sair fica salvo ao fechar pelo fundo
    const agenda = await openSettings(page, 'Agenda')
    await agenda.getByLabel('Teto por vez').fill('0,40')
    await backdrop(page)
    await expect(dialog).toBeHidden()
    expect(await (await openSettings(page, 'Agenda')).getByLabel('Teto por vez').inputValue()).toBe('0,40')
  } finally {
    await close()
  }
})

test('fechado o que se abriu com o mouse, o que se digita vai para a caixa; quem chegou ao botão pelo Tab volta a ele', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_PRS: '1' } })
  try {
    const [box, painel] = [page.getByLabel('mensagem'), page.locator('.painel-lado')]
    let typed = ''
    const lands = async (gone: Locator) => {
      await expect(gone).toHaveCount(0)
      await page.keyboard.type('oi ')
      await expect(box).toHaveValue((typed += 'oi '))
    }
    const all = [memoryButton(page), page.getByRole('button', { name: 'Configurações', exact: true }), page.getByTestId('porta-prs')]
    for (const b of all)
      for (const leave of [() => page.keyboard.press('Escape'), () => painel.getByRole('button', { name: 'Fechar' }).click(), () => b.click()]) {
        await b.click()
        await expect(painel).toBeVisible()
        await leave()
        await lands(painel)
      }
    // De um painel para o outro, e a tela inteira das Configurações.
    await all[0].click()
    await all[1].click()
    await expect(page.getByTestId('painel-config')).toBeVisible()
    await page.keyboard.press('Escape')
    await lands(painel)
    await openSettings(page, 'Voz')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('configuracoes')).toHaveCount(0)
    if (await painel.count()) await page.keyboard.press('Escape')
    await lands(painel)
    // Pelo teclado, o botão continua com o foco, para o Tab seguir dali.
    for (let i = 0; i < 40 && !(await all[0].evaluate((e) => e === document.activeElement)); i++) await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(painel).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(painel).toHaveCount(0)
    await expect(all[0]).toBeFocused()
  } finally {
    await close()
  }
})

test('o foco volta ao campo em que se escrevia: a caixa de um trabalho, o cartão em edição; e a ficha que se abre fica com ele', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    const [box, painel, sheet] = [page.getByLabel('mensagem', { exact: true }), page.locator('.painel-lado'), page.getByTestId('ficha')]
    const config = page.getByRole('button', { name: 'Configurações', exact: true })
    const jobs = page.getByTestId('lateral').getByRole('button', { name: /, rodando$/ })
    const within = () => sheet.evaluate((el) => el.contains(document.activeElement))
    await expect(jobs.nth(1)).toBeVisible()
    await jobs.first().click()
    const side = page.getByLabel(/^perguntar sobre /)
    await side.click()
    await page.keyboard.type('metade ')
    // Um painel por cima não leva o resto da frase para a conversa principal.
    await config.click()
    await expect(painel).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(painel).toHaveCount(0)
    await page.keyboard.type('para o trabalho')
    await expect(side).toHaveValue('metade para o trabalho')
    await expect(box).toHaveValue('')
    // De uma ficha para outra com o mouse, o foco vai à que abriu; fechada, volta à caixa.
    const title = await sheet.getByRole('heading', { level: 2 }).textContent()
    await jobs.nth(1).click()
    await expect(sheet.getByRole('heading', { level: 2 })).not.toHaveText(title!)
    await expect.poll(within).toBe(true)
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(box).toBeFocused()

    // Um botão da conversa clicado com o painel aberto não prende o que se digita depois do Esc.
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    const card = page.locator('[data-testid^="proposta-"]')
    await config.click()
    await card.getByTestId('ver-tudo').click()
    await page.keyboard.press('Escape')
    await expect(painel).toHaveCount(0)
    await expect(box).toBeFocused()
    // O cartão em edição, também com a tela inteira das Configurações.
    await card.getByRole('button', { name: 'Editar' }).click()
    const draft = card.getByLabel('texto da proposta')
    await expect(draft).toBeFocused()
    await openSettings(page, 'Voz')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('configuracoes')).toHaveCount(0)
    await expect(draft).toBeFocused()
  } finally {
    await close()
  }
})

test('um nome comprido não passa da borda em nenhuma tela das Configurações, nem com a janela estreita', async () => {
  const { page, close } = await launch()
  try {
    const dialog = await openSettings(page, 'Voz')
    const sections = await dialog.getByRole('navigation').getByRole('button').allTextContents()
    for (const width of [1440, 900]) {
      await page.setViewportSize({ width, height: 800 })
      for (const s of sections) {
        await openSettings(page, s)
        const over = await dialog.locator('.s-body').evaluate((el) => {
          for (const o of Array.from(el.querySelectorAll('option'))) o.textContent = 'Uma voz de nome muito comprido, do sistema, em português do Brasil (pt-BR, natural, conectada)'
          const right = el.getBoundingClientRect().right
          return { scroll: el.scrollWidth - el.clientWidth, out: Array.from(el.querySelectorAll('select, input, button')).filter((x) => x.getBoundingClientRect().right > right).length }
        })
        expect(over, `${s}, ${width}`).toEqual({ scroll: 0, out: 0 })
      }
    }
  } finally {
    await close()
  }
})

test('a Memória fecha com o Esc, e um cartão por salvar não se perde calado', async () => {
  const { page, close } = await launch()
  try {
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    const open = () => memoryButton(page).click()
    await open()
    await expect(dialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()

    await open()
    // um cartão editado e não salvo: o Esc, o X, o Ctrl+M e o botão de outro painel avisam, e ela fica
    const front = await editFront(dialog)
    await front.getByLabel('Cartão de pedidos').fill('texto novo, ainda sem salvar')
    // dois Esc seguidos, sem clique no meio
    await page.keyboard.press('Escape')
    await page.keyboard.press('Escape')
    await expect(dialog).toBeVisible()
    await expect(front.getByLabel('Cartão de pedidos')).toHaveValue('texto novo, ainda sem salvar')
    // buscar também não derruba o cartão
    await dialog.getByLabel('Buscar na memória').fill('x')
    await expect(dialog.getByRole('status')).toContainText('sem salvar')
    await expect(dialog.getByLabel('Buscar na memória')).toHaveValue('')
    for (const leave of [
      () => page.getByRole('button', { name: 'Configurações', exact: true }).click(),
      () => page.keyboard.press('Control+m'),
      () => page.keyboard.press('Escape'),
      () => dialog.getByRole('button', { name: 'Fechar' }).click(),
    ]) {
      await leave()
      await expect(dialog).toBeVisible()
      await expect(dialog.getByRole('status')).toContainText('sem salvar')
    }
    await expect(front.getByLabel('Cartão de pedidos')).toHaveValue('texto novo, ainda sem salvar')
    // cancelada a edição, fecha
    await front.getByRole('button', { name: 'Cancelar' }).click()
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    // aberta com o mouse, o que se digita em seguida vai para a caixa
    await expect(page.getByLabel('mensagem')).toBeFocused()
  } finally {
    await close()
  }
})

test('o aviso de cartão por salvar fica à vista com a tela rolada', async () => {
  const { page, close } = await launch()
  try {
    await memoryButton(page).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    const front = await editFront(dialog)
    await front.getByLabel('Cartão de pedidos').fill('sem salvar\n'.repeat(80))
    await dialog.evaluate((el) => (el.scrollTop = el.scrollHeight))
    expect(await dialog.evaluate((el) => el.scrollTop)).toBeGreaterThan(0)
    await page.keyboard.press('Escape')
    const note = dialog.getByRole('status')
    await expect(note).toBeInViewport({ ratio: 1 })
    // inteiro abaixo do título e da busca, que ficam presos no alto
    const [n, head] = [(await note.boundingBox())!, (await dialog.locator('header').boundingBox())!]
    expect(n.y).toBeGreaterThanOrEqual(head.y + head.height)
  } finally {
    await close()
  }
})

test('Memória: o «Não vale mais» do trecho alinha no fim da linha dele', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await memoryButton(page).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await dialog.getByLabel('Buscar na memória').fill('pr:215')
    const excerpt = dialog.getByTestId('trecho-demo-4')
    await expect(excerpt).toBeVisible()
    await shot(page, 'memoria-trecho.png')
    const box = async (l: Locator) => (await l.boundingBox())!
    const [row, text, button] = [await box(excerpt), await box(excerpt.locator('.fato')), await box(excerpt.getByRole('button', { name: 'Não vale mais' }))]
    // encostado no fim da linha, ao lado do texto e não sobre ele, e no meio da altura dela (a risca de baixo é da linha)
    expect(button.x + button.width).toBeCloseTo(row.x + row.width, 0)
    expect(button.x).toBeGreaterThanOrEqual(text.x + text.width)
    expect(Math.abs(button.y + button.height / 2 - (row.y + row.height / 2))).toBeLessThanOrEqual(1)
  } finally {
    await close()
  }
})
