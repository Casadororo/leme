// Três ajustes de tela: as pastas da Leitura em linhas de largura inteira (caminho longo cortado no
// meio, numa linha só), o clique no fundo que fecha as Configurações e a Memória (e o Esc, sem perder
// cartão por salvar), e o «Não vale mais» alinhado nas linhas de trecho da Memória. Com
// `LEME_SHOTS=<pasta>`, grava os prints (rode com `LEME_SCHEME=dark` para o escuro).
import { expect, test, type Locator, type Page } from '@playwright/test'
import path from 'node:path'
import { launch } from './app'

const shots = process.env.LEME_SHOTS
const shot = (page: Page, name: string) => (shots ? page.screenshot({ path: path.join(shots, name) }) : undefined)

const LONG = '~/.claude/plugins/data/um-plugin-com-nome-comprido/uma-pasta/outra-pasta-mais-funda/base'

async function openSettings(page: Page, section: string) {
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  if (!(await dialog.isVisible())) await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
  await dialog.getByRole('navigation').getByRole('button', { name: section, exact: true }).click()
  return dialog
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

test('a Memória fecha com o clique no fundo e com o Esc, e um cartão por salvar não se perde calado', async () => {
  const { page, close } = await launch()
  try {
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    const open = () => page.getByRole('button', { name: 'Memória (Ctrl+M)' }).click()
    await open()
    await expect(dialog).toBeVisible()
    await backdrop(page)
    await expect(dialog).toBeHidden()

    await open()
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()

    await open()
    const b = (await dialog.locator('.s-body h2').first().boundingBox())!
    await page.mouse.move(b.x + 4, b.y + 4)
    await page.mouse.down()
    await page.mouse.move(8, 8, { steps: 6 })
    await page.mouse.up()
    await expect(dialog).toBeVisible()

    // um cartão editado e não salvo: o fundo, o Esc e o X avisam e ficam
    const front = dialog.getByTestId('frente-pedidos')
    await front.locator('summary').click()
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    await front.getByLabel('Cartão de pedidos').fill('texto novo, ainda sem salvar')
    // dois Esc seguidos, sem clique no meio: o Chrome só segura o primeiro `cancel`
    await page.keyboard.press('Escape')
    await page.keyboard.press('Escape')
    await expect(dialog).toBeVisible()
    await expect(front.getByLabel('Cartão de pedidos')).toHaveValue('texto novo, ainda sem salvar')
    // trocar de seção ou buscar também não derruba o cartão
    await dialog.getByRole('navigation').getByRole('button', { name: 'Fatos', exact: true }).click()
    await expect(dialog.getByRole('status')).toContainText('sem salvar')
    await expect(dialog.getByTestId('memoria-Frentes')).toBeVisible()
    await dialog.getByLabel('Buscar na memória').fill('x')
    await expect(dialog.getByLabel('Buscar na memória')).toHaveValue('')
    for (const leave of [() => backdrop(page), () => page.keyboard.press('Escape'), () => dialog.getByRole('button', { name: 'Fechar' }).click()]) {
      await leave()
      await expect(dialog).toBeVisible()
      await expect(dialog.getByRole('status')).toContainText('sem salvar')
    }
    await expect(front.getByLabel('Cartão de pedidos')).toHaveValue('texto novo, ainda sem salvar')
    // cancelada a edição, fecha
    await front.getByRole('button', { name: 'Cancelar' }).click()
    await backdrop(page)
    await expect(dialog).toBeHidden()
    // o foco volta ao botão que abriu a tela
    await expect(page.getByRole('button', { name: 'Memória (Ctrl+M)' })).toBeFocused()
  } finally {
    await close()
  }
})

test('o aviso de cartão por salvar fica à vista com a tela rolada', async () => {
  const { page, close } = await launch()
  try {
    await page.getByRole('button', { name: 'Memória (Ctrl+M)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    const front = dialog.getByTestId('frente-pedidos')
    await front.locator('summary').click()
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    await front.getByLabel('Cartão de pedidos').fill('sem salvar\n'.repeat(80))
    await dialog.locator('.s-body').evaluate((el) => (el.scrollTop = el.scrollHeight))
    await backdrop(page)
    const note = dialog.getByRole('status')
    await expect(note).toBeInViewport({ ratio: 1 })
    const [n, body] = [(await note.boundingBox())!, (await dialog.locator('.s-body').boundingBox())!]
    expect(n.y).toBeGreaterThanOrEqual(body.y)
  } finally {
    await close()
  }
})

test('Memória: o «Não vale mais» do trecho alinha com o texto dele', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await page.getByRole('button', { name: 'Memória (Ctrl+M)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await dialog.getByLabel('Buscar na memória').fill('pr:215')
    const excerpt = dialog.getByTestId('trecho-demo-4')
    await expect(excerpt).toBeVisible()
    await shot(page, 'memoria-trecho.png')
    // sem selo antes, o botão recua 8px (o seu preenchimento), e o texto dele começa onde o do trecho começa
    const x = async (l: Locator) => (await l.boundingBox())!.x
    expect(await x(excerpt.getByRole('button', { name: 'Não vale mais' }))).toBeCloseTo((await x(excerpt.locator('.m-text'))) - 8, 0)
  } finally {
    await close()
  }
})
