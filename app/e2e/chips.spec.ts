import { expect, test } from '@playwright/test'
import { launch } from './app'

test('chips de ligação: a frente atual mostra as ligadas do links.toml, e o chip leva a elas', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('@pedidos a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    const front = page.getByTestId('front')
    await expect(front).toHaveText('pedidos')
    // As ligadas ficam na lista da frente, que o clique nela abre.
    await front.click()
    const fretes = page.getByTestId('chip-fretes')
    await expect(fretes).toBeVisible()
    await expect(fretes.locator('b')).toHaveText('fretes')
    await expect(fretes).toContainText('a cotação de frete lê a tabela_pedidos')
    await fretes.click()
    await expect(front).toHaveText('fretes')
    await front.click()
    await expect(page.getByTestId('chip-pedidos').locator('b')).toHaveText('pedidos')
    await expect(page.getByTestId('chip-pedidos')).toBeVisible()
    await expect(fretes).toHaveCount(0)
    await page.keyboard.press('Escape')
    // Na geral, sem ligação, a lateral não diz a frente nem mostra ligada nenhuma.
    await box.fill('/frente geral')
    await box.press('Enter')
    await expect(front).toHaveCount(0)
    await expect(page.locator('[data-testid^="chip-"]')).toHaveCount(0)
  } finally {
    await close()
  }
})
