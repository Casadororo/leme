import { expect, test } from '@playwright/test'
import { launch } from './app'

test('chips de ligação: a frente atual mostra as ligadas do links.toml, e o chip leva a elas', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('@pedidos a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.getByTestId('front')).toHaveText('pedidos')
    const fretes = page.getByTestId('chip-fretes')
    await expect(fretes).toHaveText('↔ fretes')
    await expect(fretes).toHaveAttribute('title', 'a cotação de frete lê a tabela_pedidos')
    await fretes.click()
    await expect(page.getByTestId('front')).toHaveText('fretes')
    await expect(page.getByTestId('chip-pedidos')).toHaveText('↔ pedidos')
    await expect(fretes).toHaveCount(0)
    // Uma frente sem ligação não mostra chip.
    await box.fill('/frente geral')
    await box.press('Enter')
    await expect(page.getByTestId('front')).toHaveText('geral')
    await expect(page.locator('.chip')).toHaveCount(0)
  } finally {
    await close()
  }
})
