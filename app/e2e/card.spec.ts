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
    // O nome do card é a primeira linha do texto exato; o cabeçalho diz o verbo.
    await expect(card.getByTestId('texto-do-cartao').locator('p').first()).toHaveText('Dedup na importação em lote')
    await expect(card.locator('header')).toContainText('Criar card')
    await expect(card.locator('.to b')).toHaveText('acme-loja')
    await expect(card.locator('.to .dim')).toHaveText('coluna de entrada')
    // O leme leu mensagens de outras pessoas para escrever isto: o cartão diz antes do botão.
    await expect(card.locator('.aviso')).toHaveText('Este texto usa mensagens de outras pessoas. Confira antes de criar card.')
    // O texto exato e por que o leme escolheu o quadro já estão à vista; a outra opção fica no «Ver tudo».
    await expect(card.getByTestId('texto-do-cartao')).toHaveText(
      'Dedup na importação em lote\n\nConferir a chave antes de gravar na tabela_pedidos, com teste do lote de exemplo.',
      { useInnerText: false },
    )
    await expect(card.locator('.why')).toHaveText(/^Escolhi porque .*a alternativa era acme-dados/)
    await expect(card.locator('.alt')).toHaveCount(0)
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('.alt')).toHaveText('Outra opção: acme-dados')
    await expect(card.locator('.tier')).toHaveText('visível a outras pessoas')
    // Trocar o quadro antes do Enter: o cartão volta com o destino novo.
    await card.getByRole('button', { name: /^Trocar quadro/ }).click()
    await card.getByLabel('slug do quadro').fill('acme-fretes')
    await card.getByLabel('slug do quadro').press('Enter')
    await expect(card.locator('.to b')).toHaveText('acme-fretes')
    await expect(card.locator('.to .dim')).toHaveText('coluna de entrada')
    await expect(card.locator('.alt')).toHaveText('Outra opção: acme-loja')
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('Card criado')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no quadro')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
  } finally {
    await close()
  }
})
