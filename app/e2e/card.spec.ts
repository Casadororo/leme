import { expect, test } from '@playwright/test'
import { launch } from './app'

test('card novo: o cartão traz o texto e o quadro exatos, e só cria com o Enter', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header')).toHaveText('card novo · T2 · proposta 1')
    await expect(card.locator('.to')).toHaveText('para loja · board acme-loja · column todo')
    await expect(card.locator('blockquote')).toHaveText(
      'Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.',
    )
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ card criado e conferido: card #42')
  } finally {
    await close()
  }
})
