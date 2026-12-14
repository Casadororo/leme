// `LEME_PICTURES=<pasta> npm --prefix app run pictures`: um PNG por tela do app de verdade, headless,
// com o núcleo do demo e escala 2 (.claude/rules/prints.md). Sem LEME_PICTURES, não roda.
import { expect, test } from '@playwright/test'
import path from 'node:path'
import { launch } from './app'

const dir = process.env.LEME_PICTURES

test.skip(!dir, 'LEME_PICTURES sem valor')

test('o chat com a resposta, os passos abertos, o evento e o cartão esperando', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await page.locator('.done summary').click()
    await expect(page.locator('.event')).toBeVisible()
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await box.fill('e manda também no canal geral?')
    await page.screenshot({ path: path.join(dir!, 'app.png') })
  } finally {
    await close()
  }
})
