// A barra ao lado e o que se abre por cima da conversa: o claro e o escuro guardados, a barra larga e a janela estreita,
// os painéis, o Esc e o foco, e a janela baixa.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, is, launch, removeDir, row, say } from './app'

const box = (page: Page) => page.getByLabel('mensagem', { exact: true })
const side = (page: Page) => page.getByTestId('lateral')
const dark = () => matchMedia('(prefers-color-scheme: dark)').matches
const width = async (page: Page) => (await side(page).boundingBox())!.width

test('claro ou escuro: troca na hora, fica ao reabrir, e quem usava uma tela que já saiu abre nesta', async () => {
  const demo = demoDir()
  try {
    // O `app.toml` de quem tinha escolhido a disposição e as cores de antes.
    fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
    const toml = path.join(demo, 'config', 'app.toml')
    fs.writeFileSync(toml, 'layout = "doca"\npalette = "papel"\n')
    const first = await launch({ demo })
    try {
      const { page } = first
      await expect(side(page)).toBeVisible()
      await page.getByRole('button', { name: 'Configurações' }).click()
      await page.getByRole('button', { name: 'Todas as configurações' }).click()
      await page.getByRole('dialog', { name: 'Configurações' }).getByLabel('Claro ou escuro').selectOption('escuro')
      await expect.poll(() => page.evaluate(dark)).toBe(true)
      await expect.poll(() => fs.readFileSync(toml, 'utf8')).toContain('theme = "escuro"')
      // A última aparência fica no perfil do app, para a janela nascer nela.
      const cache = path.join(demo, 'electron', 'aparencia.json')
      await expect.poll(() => (fs.existsSync(cache) ? JSON.parse(fs.readFileSync(cache, 'utf8')) : {})).toMatchObject({ theme: 'escuro' })
    } finally {
      await first.close()
    }
    const again = await launch({ demo })
    try {
      const { page } = again
      // Reaberto, o primeiro quadro já é escuro.
      await page.addInitScript(() => requestAnimationFrame(() => Object.assign(window, { first: matchMedia('(prefers-color-scheme: dark)').matches })))
      await page.reload()
      await expect.poll(() => page.evaluate(() => (window as unknown as { first?: boolean }).first)).toBe(true)
    } finally {
      await again.close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('a barra: vazia, com um trabalho e parada por ela; larga, diz o que cada um faz', async () => {
  const { page, close } = await launch()
  try {
    await expect(side(page).getByText('Nenhum trabalho em andamento.')).toBeVisible()
    await expect(side(page).locator('.item')).toHaveCount(0)
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const job = row(page, 'trabalho')
    await expect(job).toHaveCount(1)
    await expect(job.locator('b')).toHaveText('listar a raiz')
    await expect(job.locator('.tempo')).toHaveText(/^\d+ s$/)
    // Parar é um ícone com nome, na linha.
    await job.hover()
    await job.getByRole('button', { name: 'parar listar a raiz' }).click()
    await is(job, 'parado')
    await expect(page.getByTestId('grupo-rodando')).toHaveCount(0)
    await expect(page.getByTestId('grupo-terminado').locator('.item')).toHaveCount(1)
    // Larga, a linha diz também o resumo; o Ctrl+B vai e volta, e o rascunho continua na caixa.
    await box(page).fill('um rascunho que ainda não mandei')
    const thin = await width(page)
    await page.keyboard.press('Control+b')
    await expect.poll(() => width(page)).toBeGreaterThan(thin + 100)
    await expect(job.locator('.agora')).toBeVisible()
    await page.getByRole('button', { name: 'estreitar a barra' }).click()
    await expect.poll(() => width(page)).toBe(thin)
    await expect(box(page)).toHaveValue('um rascunho que ainda não mandei')
  } finally {
    await close()
  }
})

test('com 3 e com 6 perguntas entre 12 trabalhos: todas à vista no topo, e a conta é dita a quem não vê', async () => {
  for (const n of [3, 6]) {
    const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio', LEME_DEMO_PEDEM: String(n) } })
    try {
      const needs = page.getByTestId('grupo-precisa').locator('.item')
      await expect(needs).toHaveCount(n)
      for (const x of await needs.all()) await expect(x).toBeInViewport({ ratio: 1 })
      await expect(side(page).locator('section').first()).toHaveAttribute('data-testid', 'grupo-precisa')
      const count = page.getByTestId('aviso-contador')
      await expect(count).toHaveAttribute('role', 'status')
      await expect(count).toHaveText(`${n} precisam de você`)
    } finally {
      await close()
    }
  }
})

test('um Esc, uma coisa: o painel, a ficha, a barra larga e só então o rascunho', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await box(page).fill('um rascunho')
    await page.keyboard.press('Control+b')
    await row(page, 'trabalho').first().locator('.cobre').click()
    await expect(page.getByTestId('ficha')).toBeVisible()
    await page.getByRole('button', { name: 'Configurações' }).click()
    await expect(page.getByTestId('painel-config')).toBeVisible()
    // As configurações e a ficha dividem o mesmo canto: uma dá lugar à outra.
    await box(page).focus()
    await box(page).press('Escape')
    await expect(page.getByTestId('painel-config')).toHaveCount(0)
    await expect(box(page)).toHaveValue('um rascunho')
    while (await page.getByTestId('ficha').count()) await box(page).press('Escape')
    await expect(side(page)).toHaveClass(/larga/)
    await box(page).press('Escape')
    await expect(side(page)).not.toHaveClass(/larga/)
    await expect(box(page)).toHaveValue('um rascunho')
    await box(page).press('Escape')
    await expect(box(page)).toHaveValue('')
  } finally {
    await close()
  }
})

test('o teclado: o painel leva o foco e o devolve, e as linhas da barra se alcançam e se abrem sem o mouse', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    const door = page.getByRole('button', { name: 'Memória' })
    await door.focus()
    await door.press('Enter')
    const panel = page.getByRole('dialog', { name: 'Memória' })
    await expect(panel).toBeVisible()
    expect(await panel.evaluate((el) => el.contains(document.activeElement))).toBe(true)
    await page.keyboard.press('Escape')
    await expect(panel).toHaveCount(0)
    await expect(door).toBeFocused()
    // O nome de cada linha diz o que ela é e em que pé está.
    const line = page.getByRole('button', { name: /, precisa de você|: ir até lá$/ }).first()
    await line.focus()
    await line.press('Enter')
    await expect(page.locator('[data-testid^="pergunta-"]').first()).toBeInViewport()
    const job = side(page).getByRole('button', { name: /, rodando$/ }).first()
    await job.focus()
    await job.press('Enter')
    await expect(page.getByTestId('ficha')).toBeVisible()
    await expect(job).toHaveAttribute('aria-expanded', 'true')
    // A ficha também: o foco entra nela e volta à linha que a abriu; o de quem escreve na caixa fica onde está.
    const sheet = page.getByTestId('ficha')
    expect(await sheet.evaluate((el) => el.contains(document.activeElement))).toBe(true)
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(job).toBeFocused()
    await job.press('Enter')
    await sheet.getByRole('button', { name: 'Fechar' }).focus()
    await page.keyboard.press('Enter')
    await expect(sheet).toHaveCount(0)
    await expect(job).toBeFocused()
    // Quem voltou a escrever na caixa com a ficha aberta continua nela, também ao fechar com o mouse.
    await job.press('Enter')
    await box(page).click()
    await page.keyboard.type('olha a ')
    await sheet.getByRole('button', { name: 'Fechar' }).click()
    await page.keyboard.type('importação em lote')
    await expect(box(page)).toHaveValue('olha a importação em lote')
    await expect(sheet).toHaveCount(0)
  } finally {
    await close()
  }
})

test('a janela estreita: a barra vira ícones, a larga passa por cima, e a baixa não espreme a conversa', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await page.setViewportSize({ width: 900, height: 800 })
    await expect.poll(() => width(page)).toBeLessThan(60)
    const talk = async () => (await page.locator('.talk').boundingBox())!
    const { x } = await talk()
    // A larga cobre, e a conversa não muda de lugar.
    await page.keyboard.press('Control+b')
    await expect.poll(() => width(page)).toBeGreaterThan(300)
    expect((await talk()).x).toBe(x)
    // Abrir uma ficha pela larga a fecha: a ficha cobre a conversa.
    await row(page, 'trabalho').first().locator('.cobre').click()
    await expect(page.getByTestId('ficha')).toBeVisible()
    await expect(side(page)).not.toHaveClass(/larga/)
    await page.keyboard.press('Escape')
    await page.setViewportSize({ width: 1100, height: 480 })
    await expect.poll(async () => (await talk()).height).toBeGreaterThan(480 * 0.6)
    await expect(page.getByTestId('porta-prs')).toBeInViewport()
  } finally {
    await close()
  }
})
