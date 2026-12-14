import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('a conversa: rota antes da resposta, passos dobrados, evento e o cartão decidido', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.locator('.mine').last()).toHaveText('a tabela_pedidos voltou a duplicar?')
    const route = page.locator('.route').last()
    await expect(route).toHaveText('→ pedidos · por tabela:tabela_pedidos')
    await expect(page.getByText(/^Voltou, mas não pelo mesmo motivo/)).toBeVisible()
    await expect(page.getByTestId('front')).toHaveText('pedidos')
    // A rota vem antes da resposta.
    const order = await page.locator('.column > *').evaluateAll((els) => els.map((e) => e.className))
    expect(order.indexOf('route')).toBeLessThan(order.indexOf('text'))

    // Os passos dobram numa linha que abre com um clique.
    const steps = page.locator('.done summary').last()
    await expect(steps).toHaveText(/^entity 1 · recall 2 · \d+,\d s · US\$ 0,031$/)
    await expect(page.locator('.done ol').last()).toBeHidden()
    await steps.click()
    await expect(page.locator('.done ol').last().locator('li')).toHaveText(['entity', 'recall', 'recall'])

    await expect(page.locator('.event').last()).toHaveText(/ · pedidos · merge acme\/loja#31$/)

    // O cartão: editar troca o texto e pede a decisão de novo; Enviar manda pelo enviador.
    await say(page, 'responde no fio do time que voltou por outro motivo')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('.to')).toHaveText('para C0LOJA42 · no fio 1765800000.000100')
    await expect(card.getByText('⚠ turno contaminado: entrou texto de terceiros neste turno')).toBeVisible()
    await expect(page.locator('.done .warn').last()).toHaveText('⚠ turno contaminado: entrou texto de terceiros')
    await card.getByRole('button', { name: /^Editar/ }).click()
    await card.getByLabel('texto da proposta').fill('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: 'Salvar' }).click()
    await expect(card.locator('blockquote')).toHaveText('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: /^Enviar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ enviado e conferido no fio 1765800000.000100 do canal C0LOJA42')
    await expect(card.getByRole('button')).toHaveCount(0)

    // As teclas da TUI valem aqui: `x` recusa o cartão que espera; outra mensagem o faria expirar.
    await say(page, 'responde no fio de novo')
    const second = page.getByTestId('proposta-2')
    await expect(second.getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await say(page, 'x')
    await expect(second.getByTestId('decisao')).toHaveText('proposta 2 recusada')

    // Recarregar a interface traz a conversa de volta do núcleo.
    await page.reload()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText(/^✓ enviado/)
    await expect(page.locator('.route')).toHaveCount(3)
  } finally {
    await close()
  }
})
