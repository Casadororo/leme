import { expect, test } from '@playwright/test'
import { launch } from './app'

test('card que já existe: o cartão diz de onde para onde, a resposta se edita, e uma linha diz o que foi', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('dispensa isso e move o card lá')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header')).toContainText('Card 12 · Rodada extra do modelo novo')
    await expect(card.locator('.to')).toHaveText('Em revisão → Pronto para merge')
    await expect(card.getByTestId('texto-do-cartao')).toHaveText('Pode dispensar a rodada extra e seguir.')
    await expect(card.getByRole('button', { name: /^Editar/ })).toBeVisible()
    await card.getByRole('button', { name: /^Confirmar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('Card 12 respondido e foi para Pronto para merge')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no quadro')
    // Sem resposta, o cartão é só o destino: nada a editar e nenhum quadro de texto vazio.
    await box.fill('move o card lá')
    await box.press('Enter')
    const move = page.getByTestId('proposta-2')
    await expect(move.getByRole('button', { name: /^Confirmar/ })).toBeVisible()
    await expect(move.getByTestId('texto-do-cartao')).toHaveCount(0)
    await expect(move.getByRole('button', { name: /^Editar/ })).toHaveCount(0)
  } finally {
    await close()
  }
})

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
    await expect(card.locator('.why')).toHaveText(/^Por quê: .*a alternativa era acme-dados/)
    await expect(card.locator('.alt')).toHaveCount(0)
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('.alt')).toHaveText('Outra opção: acme-dados')
    await expect(card.locator('.tier')).toHaveText('visível a outras pessoas')
    await card.getByTestId('ver-tudo').click()
    // Trocar o quadro antes do Enter: os que o leme oferece, a um clique. O cartão volta com o destino novo.
    const swap = card.getByRole('button', { name: /^Trocar quadro/ })
    const boards = card.getByRole('group', { name: 'quadro' }).getByRole('button')
    await swap.click()
    await expect(boards).toHaveText(['acme-loja', 'acme-dados', 'acme-site', 'acme-fretes', 'Outro…'])
    await expect(boards.first()).toHaveAttribute('aria-pressed', 'true')
    await boards.getByText('acme-dados').click()
    await expect(card.locator('.to b')).toHaveText('acme-dados')
    await expect(boards).toHaveCount(0)
    // O de agora só fecha a lista, e o que não está nela se escreve.
    await swap.click()
    await expect(boards).toHaveText(['acme-dados', 'acme-loja', 'acme-site', 'acme-fretes', 'Outro…'])
    await boards.first().click()
    await expect(boards).toHaveCount(0)
    await swap.click()
    await boards.getByText('Outro…').click()
    await card.getByLabel('slug do quadro').fill('acme-estoque')
    await card.getByLabel('slug do quadro').press('Enter')
    await expect(card.locator('.to b')).toHaveText('acme-estoque')
    await expect(card.locator('.to .dim')).toHaveText('coluna de entrada')
    await expect(boards).toHaveCount(0)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('Card criado')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no quadro')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
  } finally {
    await close()
  }
})
