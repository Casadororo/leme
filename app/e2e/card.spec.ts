import { expect, test } from '@playwright/test'
import { launch } from './app'

test('card novo: o cartão traz o texto, o quadro e o raciocínio, troca de quadro e só cria com o Enter', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header strong')).toHaveText('card novo')
    await expect(card.locator('.tier')).toHaveText('T2 · visível a outras pessoas')
    await expect(card.locator('.to')).toHaveText('acme-loja · coluna de entrada')
    await expect(card.locator('.alt')).toHaveText('acme-dados')
    await expect(card.locator('blockquote')).toHaveText(
      'Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.',
    )
    await expect(card.locator('.why')).toContainText('a alternativa era acme-dados')
    // Trocar o quadro antes do Enter: o cartão volta com o destino novo.
    await card.getByRole('button', { name: /^Trocar quadro/ }).click()
    await card.getByLabel('quadro novo').fill('acme-fretes')
    await card.getByLabel('quadro novo').press('Enter')
    await expect(card.locator('.to')).toHaveText('acme-fretes · coluna de entrada')
    await expect(card.locator('.alt')).toHaveText('acme-loja')
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ card criado e conferido: card #42')
  } finally {
    await close()
  }
})
