// A janela sem a barra do sistema: a barra do leme no alto, o que cobre a janela abaixo dela, a tela cheia, o tema nos
// botões e a volta à barra do sistema quando ele não os dá. Os botões em si são do sistema e não aparecem sem tela:
// o último caso só roda num display virtual (`LEME_TELA`, no CI com o `xvfb-run`; nunca o de quem trabalha).
// `LEME_FOTOS=<pasta>`: as fotos das quatro telas nos dois temas; com `LEME_APP_DIR`, as do app de antes.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, picture, removeDir, say } from './app'

const box = (page: Page, selector: string) =>
  page.locator(selector).evaluate((el) => {
    const r = el.getBoundingClientRect()
    return { x: r.x, y: r.y, w: r.width, h: r.height, right: r.right, bottom: r.bottom }
  })
const region = (page: Page, selector: string) => page.locator(selector).first().evaluate((el) => getComputedStyle(el).getPropertyValue('app-region'))
const settings = async (page: Page) => {
  await page.getByRole('button', { name: 'Configurações' }).click()
  await page.getByRole('button', { name: 'Todas as configurações' }).click()
}

test('a barra no alto: arrasta, o que se clica nela não, e a folha começa abaixo dela', async () => {
  const { page, main, close } = await launch({ inspect: true })
  try {
    expect(await box(page, '.barra')).toMatchObject({ x: 0, y: 0, h: 40, w: 1280 })
    expect(await region(page, '.barra')).toBe('drag')
    expect(await region(page, '.barra button')).toBe('no-drag')
    await expect(page.locator('.barra .marca-leme')).toHaveText('leme')
    await expect(page.locator('.lateral header')).toHaveCount(0)
    for (const under of ['.folha', '.lateral']) expect((await box(page, under)).y).toBe(40)

    // Alargar empurra a folha; a barra não sai do lugar.
    const button = page.locator('.barra button.icone')
    const at = await button.boundingBox()
    await button.click()
    await expect(page.locator('.lateral')).toHaveClass(/larga/)
    expect(await button.boundingBox()).toEqual(at)

    // Janela estreita: nada da barra é cortado, e a lateral larga, que passa por cima, começa abaixo dela.
    await main("require('electron').BrowserWindow.getAllWindows()[0].setContentSize(640, 560)")
    await expect.poll(() => page.evaluate(() => innerWidth)).toBe(640)
    await expect(page.locator('.barra .marca-leme > span').last()).toBeVisible()
    expect((await box(page, '.barra button.icone')).right).toBeLessThan(400)
    expect((await box(page, '.lateral')).y).toBe(40)
    expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(560)
  } finally {
    await close()
  }
})

test('o que cobre a janela começa abaixo da barra, também numa janela baixa', async () => {
  const { page, main, close } = await launch({ inspect: true })
  try {
    await main("require('electron').BrowserWindow.getAllWindows()[0].setContentSize(900, 420)")
    await expect.poll(() => page.evaluate(() => innerHeight)).toBe(420)
    const under = async (selector: string) => {
      const r = await box(page, selector)
      expect(r.y).toBeGreaterThanOrEqual(40)
      expect(r.bottom).toBeLessThanOrEqual(420)
      expect(await region(page, selector)).toBe('no-drag')
    }
    await settings(page)
    await under('dialog.settings')
    await page.keyboard.press('Escape')
    await picture(page, 'paste')
    await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(1)
    await page.getByLabel('mensagem', { exact: true }).press('Enter')
    await page.locator('.mine .foto').click()
    await under('dialog.big')
    await under('dialog.big img')
  } finally {
    await close()
  }
})

test('F11 tira a barra, e a folha volta a ter a margem de cima', async () => {
  test.skip(process.platform === 'win32' && !process.env.CI, 'poderia abrir uma janela na tela')
  const { page, close } = await launch()
  try {
    await page.keyboard.press('F11')
    await expect(page.locator('.barra')).toBeHidden()
    await expect.poll(async () => (await box(page, '.folha')).y).toBe(8)
    await page.keyboard.press('F11')
    await expect(page.locator('.barra')).toBeVisible()
    await expect.poll(async () => (await box(page, '.folha')).y).toBe(40)
  } finally {
    await close()
  }
})

test('trocar o tema troca na hora a cor dos símbolos dos botões, a mesma do texto', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    const asked = () => (fs.existsSync(path.join(demo, 'botoes.txt')) ? fs.readFileSync(path.join(demo, 'botoes.txt'), 'utf8').trim().split('\n').at(-1) : undefined)
    const text = () =>
      page.evaluate(() => {
        const [r, g, b] = getComputedStyle(document.body).color.match(/\d+/g)!.map(Number)
        return `#${[r, g, b].map((n) => n.toString(16).padStart(2, '0')).join('')}`
      })
    await settings(page)
    for (const name of ['Escuro', 'Claro']) {
      await page.getByLabel('Claro ou escuro').selectOption({ label: name })
      await expect.poll(async () => asked() === (await text())).toBe(true)
    }
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('sem os botões do sistema, a janela volta à barra dele, e a conversa continua', async () => {
  test.skip(process.platform === 'win32', 'sem tela no Windows a janela não se mostra')
  const demo = demoDir()
  fs.writeFileSync(path.join(demo, 'sem-botoes'), '')
  const { page, close } = await launch({ demo })
  try {
    const context = page.context()
    await expect.poll(() => fs.readFileSync(path.join(demo, 'janela.txt'), 'utf8')).toContain('"framed":true')
    await expect.poll(() => context.pages().length).toBe(1)
    const now = context.pages()[0]
    await expect(now.getByTestId('link')).toHaveText('ligado')
    await say(now, 'a tabela_pedidos voltou a duplicar linha?')
    await expect(now.locator('.column').getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
  } finally {
    await close()
    await removeDir(demo)
  }
})

const photos = process.env.LEME_FOTOS
const screen = process.env.LEME_TELA

test('os botões do sistema num display virtual', async () => {
  test.skip(!screen, 'LEME_TELA sem valor')
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    expect(await page.evaluate(() => (navigator as Navigator & { windowControlsOverlay: { visible: boolean } }).windowControlsOverlay.visible)).toBe(true)
    // O lugar dos botões fica à direita da barra, e a barra não o usa.
    const [free, width] = await page.evaluate(() => [parseFloat(getComputedStyle(document.querySelector('.barra')!).paddingRight), innerWidth])
    expect(free).toBeGreaterThan(60)
    expect(free).toBeLessThan(width / 3)
    expect(JSON.parse(fs.readFileSync(path.join(demo, 'janela.txt'), 'utf8')).framed).toBe(false)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('fotos da janela', async () => {
  test.skip(!photos, 'LEME_FOTOS sem valor')
  test.setTimeout(180_000)
  const demo = demoDir()
  const { page, main, close } = await launch({ demo, inspect: true, ...(screen ? {} : { scale: 2 }) })
  try {
    const win = "require('electron').BrowserWindow.getAllWindows()[0]"
    const take = async (name: string) => {
      for (const [theme, tail] of [['light', ''], ['dark', '-escuro']]) {
        // O tema do sistema, e não o da página: é ele que troca a cor dos botões.
        await main(`require('electron').nativeTheme.themeSource = '${theme}'`)
        await page.emulateMedia({ colorScheme: null })
        await page.waitForTimeout(600)
        const file = path.join(photos!, `${name}${tail}.png`)
        // No display virtual, a foto é da tela: a da página não tem os botões.
        if (!screen) await page.screenshot({ path: file })
        else {
          await main(`(() => {
            const { desktopCapturer, screen } = require('electron')
            const win = ${win}
            globalThis.foto = ''
            desktopCapturer.getSources({ types: ['screen'], thumbnailSize: screen.getPrimaryDisplay().size })
              .then(([s]) => (globalThis.foto = s.thumbnail.crop(win.getContentBounds()).toPNG().toString('base64')))
              .catch((e) => (globalThis.foto = 'erro: ' + e.message))
          })()`)
          await expect.poll(() => main('globalThis.foto')).not.toBe('')
          const shot = (await main('globalThis.foto')) as string
          expect(shot).not.toMatch(/^erro/)
          fs.writeFileSync(file, Buffer.from(shot, 'base64'))
        }
      }
    }
    await say(page, 'a tabela_pedidos voltou a duplicar linha?')
    await expect(page.locator('.column').getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await page.waitForTimeout(3000) // a resposta aparece no ritmo de leitura
    await take('conversa')
    await main(`${win}.setContentSize(900, 800)`)
    await take('lateral-recolhida')
    await main(`${win}.setContentSize(1280, 800)`)
    await page.getByRole('button', { name: 'Memória' }).click()
    await expect(page.getByTestId('memoria')).toBeVisible()
    await take('painel-aberto')
    await page.keyboard.press('Escape')
    await settings(page)
    await take('configuracoes')
  } finally {
    await close()
    await removeDir(demo)
  }
})
