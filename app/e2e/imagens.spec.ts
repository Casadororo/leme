// As imagens na mensagem: colar (Ctrl+V), arrastar e soltar, ou o botão de anexar; a miniatura na
// caixa com o «×»; a mensagem com as miniaturas na conversa (nunca «[Imagem #1]»), a imagem grande
// com o clique e o Esc que fecha; o cérebro do demo recebe os blocos de imagem; a imagem grande é
// reduzida antes de ir; e a conversa recarregada, ou o app reaberto, mostra a miniatura de novo.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, picture } from './app'

/** Um PNG de 1×1 de verdade. */
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

/** A largura e a altura de um PNG, pelo cabeçalho. */
const size = (file: string) => {
  const b = fs.readFileSync(file)
  return [b.readUInt32BE(16), b.readUInt32BE(20)]
}

test('a imagem entra colada, arrastada ou anexada, aparece em miniatura, vai ao cérebro reduzida e volta ao reabrir', async () => {
  const demo = demoDir()
  let app = await launch({ demo })
  try {
    const { page } = app
    const box = page.getByLabel('mensagem')
    const inBox = page.getByTestId('na-caixa').locator('img')
    await picture(page, 'paste')
    await expect(inBox).toHaveCount(1)
    await picture(page, 'drop')
    await expect(inBox).toHaveCount(2)
    await page.getByTestId('anexar').setInputFiles({ name: 'ponto.png', mimeType: 'image/png', buffer: Buffer.from(PNG, 'base64') })
    await expect(inBox).toHaveCount(3)
    // O «×» tira só a dela.
    await page.getByRole('button', { name: 'Tirar a imagem 2' }).click()
    await expect(inBox).toHaveCount(2)

    const done = await page.getByTestId('rodape').count()
    await box.fill('@pedidos o que tem nestas imagens?')
    await box.press('Enter')
    await expect(page.getByTestId('na-caixa')).toHaveCount(0)
    const mine = page.locator('.mine').last()
    await expect(mine.getByTestId('miniatura')).toHaveCount(2)
    await expect(mine.locator('img').first()).toHaveAttribute('src', /^data:image\/png;base64,/)
    await expect(mine).toContainText('o que tem nestas imagens?')
    await expect(page.locator('.column')).not.toContainText('[Imagem')
    await expect(page.getByTestId('rodape')).toHaveCount(done + 1, { timeout: 30_000 })
    await expect(page.locator('.column')).toContainText('Recebi 2 imagem(ns)')

    // Guardadas pelo núcleo, a de 2400×1500 reduzida a 1568 no lado maior, e nunca no tela.jsonl.
    const dir = path.join(demo, 'data', 'imagens')
    const files = fs.readdirSync(dir).sort()
    expect(files).toHaveLength(2)
    expect(size(path.join(dir, files[0]))).toEqual([1568, 980])
    expect(size(path.join(dir, files[1]))).toEqual([1, 1])
    if (process.platform !== 'win32') expect(fs.statSync(dir).mode & 0o777).toBe(0o700)
    const screen = fs.readFileSync(path.join(demo, 'data', 'tela.jsonl'), 'utf8')
    expect(screen).toContain(files[0])
    expect(screen).not.toContain('iVBOR')

    // O clique abre grande; o Esc fecha.
    await mine.getByTestId('miniatura').first().click()
    const big = page.getByTestId('imagem-aberta')
    await expect(big).toBeVisible()
    await expect(big.locator('img')).toHaveJSProperty('naturalWidth', 1568)
    await page.keyboard.press('Escape')
    await expect(big).toHaveCount(0)
    await expect(page.getByLabel('mensagem')).toBeFocused()
    // Fechada com o clique fora, o cursor também volta à caixa.
    await mine.getByTestId('miniatura').first().click()
    await expect(big).toBeVisible()
    await page.mouse.click(4, 4)
    await expect(big).toHaveCount(0)
    await expect(page.getByLabel('mensagem')).toBeFocused()

    // Só imagem: vai à frente em que o operador está.
    await picture(page, 'paste')
    await expect(inBox).toHaveCount(1)
    await box.press('Enter')
    await expect(page.getByTestId('rodape')).toHaveCount(done + 2, { timeout: 30_000 })
    await expect(page.getByTestId('front')).toHaveText('pedidos')
    await expect(page.locator('.column .resposta').last()).toHaveAttribute('data-era', 'v:pedidos')
    await expect(page.locator('.mine').last().getByTestId('miniatura')).toHaveCount(1)

    // A conversa recarregada pede a imagem ao núcleo pelo id e mostra a miniatura de novo.
    await page.reload()
    await expect(page.locator('.mine').getByTestId('miniatura')).toHaveCount(3)
    await expect(page.locator('.mine').getByTestId('miniatura').first().locator('img')).toHaveAttribute('src', /^data:image\/png;base64,/)
  } finally {
    await app.close()
  }
  // O app fechado e aberto de novo, sobre a mesma pasta.
  app = await launch({ demo })
  try {
    const thumbs = app.page.locator('.mine').getByTestId('miniatura')
    await expect(thumbs).toHaveCount(3)
    await expect(thumbs.last().locator('img')).toHaveJSProperty('complete', true)
  } finally {
    await app.close()
  }
})
