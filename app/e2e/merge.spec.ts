import { expect, test } from '@playwright/test'
import { launch, reads } from './app'

test('T3: o merge só aprova com o nome do PR digitado', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('mergeia o acme/loja#32 que o CI ficou verde')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header')).toContainText('Fazer merge')
    await expect(card.getByTestId('texto-do-cartao')).toHaveText('Dedup na importação em lote')
    await expect(card.locator('.tier')).toHaveText('difícil de desfazer')
    await expect(card.locator('.to b')).toHaveText('acme/loja#32')
    await expect(card.locator('.to .dim')).toHaveText('head 5e1f0c2')
    // O que o núcleo conferiu no PR, à vista antes de digitar o nome.
    await expect(card.locator('.checks li').first()).toHaveText('CI verde')
    // O nome a digitar, dito no cartão; e nenhum botão dele promete o Enter.
    await expect(card.getByText('Digite acme/loja#32 para liberar')).toBeVisible()
    await expect(card.locator('kbd')).toHaveCount(0)
    await expect(card.getByRole('button', { name: /^Editar/ })).toHaveCount(0)
    const merge = card.getByRole('button', { name: /^Fazer merge/ })
    await expect(merge).toBeDisabled()
    // Enter na caixa de mensagem, sem o nome, não aprova: o núcleo avisa o que digitar.
    await reads(page)
    await box.press('Enter')
    await expect(page.locator('.nota.warn').last()).toHaveText('para aprovar, digite o nome do alvo: acme/loja#32')
    const name = card.getByLabel('nome do alvo')
    await name.fill('acme/loja#23')
    await expect(merge).toBeDisabled()
    await expect(card.locator('kbd')).toHaveCount(0)
    await name.fill('acme/loja#32')
    await expect(merge).toBeEnabled()
    // Só com o nome certo o botão promete o Enter.
    await expect(merge.locator('kbd')).toHaveText('Enter')
    await name.press('Enter')
    await expect(card.getByTestId('decisao')).toContainText('acme/loja#32')
    await expect(card.getByTestId('decisao')).toContainText('entrou')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no github.com')
    await expect(card.getByTestId('abrir-link')).toHaveAttribute('href', 'https://github.com/acme/loja/pull/32')
    await expect(card.getByTestId('conferencia')).toHaveText('conferido: o PR entrou')
  } finally {
    await close()
  }
})
