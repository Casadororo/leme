import { expect, test } from '@playwright/test'
import { launch } from './app'

// O turno difícil: o leme pensa a fundo no meio do turno e responde ele mesmo. Na tela, só o passo
// «pensou a fundo» na linha do pensamento: nenhum outro agente, nenhum nome de modelo. A mensagem
// seguinte, simples, não pensa a fundo.
test('o turno difícil mostra «pensou a fundo» e a resposta é do leme', async () => {
  const { page, close } = await launch()
  try {
    // O demo grava o resumo do acme/loja#31 1,5 s depois de subir. Chegando no meio dos dois turnos, ele
    // entra no pedido do «valeu», e a resposta vira outra: o teste espera ele chegar antes de começar.
    await expect(page.getByText('1 PR mergeado (acme/loja#31)')).toBeVisible()
    const box = page.getByLabel('mensagem')
    await box.fill('me dá a consulta genérica dos pedidos repetidos por chave')
    await box.press('Enter')
    const done = page.locator('.done')
    await expect(done).toHaveCount(1, { timeout: 30_000 })
    await expect(done.first()).toContainText('pensou a fundo 1 vez')
    await done.first().locator('summary').click()
    await expect(done.first().locator('li').first()).toHaveText('pensou a fundo')
    await expect(page.locator('.column > .text:not(.partial):not(.note)').last()).toContainText('-- consulta genérica: pedidos repetidos por chave')
    await box.fill('valeu')
    await box.press('Enter')
    await expect(done).toHaveCount(2, { timeout: 30_000 })
    await expect(done.nth(1)).not.toContainText('pensou a fundo')
    await expect(page.locator('.app')).not.toContainText(/opus|sonnet|modelo forte/i)
  } finally {
    await close()
  }
})
