// Três ajustes de tela: as pastas da Leitura em linhas de largura inteira (caminho longo cortado no
// meio, numa linha só), o clique no fundo que fecha as Configurações, o Esc que fecha elas e a Memória (sem perder
// cartão por salvar), e o «Não vale mais» alinhado nas linhas de trecho da Memória. Com
// `LEME_SHOTS=<pasta>`, grava os prints (rode com `LEME_SCHEME=dark` para o escuro).
import { expect, test, type Locator, type Page } from '@playwright/test'
import path from 'node:path'
import { launch } from './app'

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
    // o foco volta ao botão que abriu a tela
    await expect(memoryButton(page)).toBeFocused()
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
