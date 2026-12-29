import { expect, test } from '@playwright/test'
import { is, launch, openRow, row, say, tell } from './app'

const TITLE = 'Por que a importação em lote duplica pedido e o webhook não?'

test('o /fundo roda fora da conversa: a conversa segue, a pesquisa fica pronta com o resumo, e a ficha dela responde', async () => {
  // A pesquisa dura o bastante para a outra conversa responder com ela rodando, também numa máquina lenta.
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_DEPOIS: '5' } })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const main = page.locator('.meio')
    const done = main.getByTestId('rodape')
    await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
    // O turno fecha na hora: o cérebro diz que a pesquisa começou.
    await expect(done).toHaveCount(1)
    await expect(main.locator('.resposta .text').last()).toContainText('Comecei a pesquisa; ela aparece na barra ao lado')
    const task = row(page, 'pesquisa')
    await expect(task.locator('b')).toHaveText(TITLE)
    await is(task, 'rodando')
    // A linha ao vivo é a narração da pesquisa, sem nome de modelo.
    await expect(task.locator('.agora')).toContainText(/Vou procurar|Agora vou comparar/)
    await expect(task.locator('.agora')).not.toContainText('sonnet')
    await expect(task.getByRole('button', { name: `parar ${TITLE}` })).toBeAttached()

    // Com a pesquisa rodando, outra frente conversa.
    await say(page, '@fretes e a cotação dos correios?')
    await expect(main.locator('.resposta').nth(1)).toContainText('Voltou, mas')
    await is(task, 'rodando')
    await expect(done).toHaveCount(2)

    // Pronta: o resultado na conversa, no lugar em que ela começou; o fim não ganha outra linha.
    await is(task, 'pronto')
    const block = main.locator('[data-testid^="bloco-pesquisa:"]')
    await expect(block.locator('header b')).toHaveText(TITLE)
    await expect(block.locator('.summary')).toHaveText(
      'A importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook.',
    )
    await expect(page.locator('.event').filter({ hasText: 'pesquisa terminou' })).toHaveCount(0)

    // «Abrir» mostra a ficha dela ao lado, com o resultado inteiro, e a conversa fica onde está.
    await block.getByRole('button', { name: 'Abrir' }).click()
    const side = page.getByTestId('ficha')
    await expect(side.locator('.topo-detalhe h2')).toHaveText(TITLE)
    await expect(main.locator('.mine')).toHaveCount(2)
    // O resultado no tema de leitura: os títulos do markdown viram títulos, não «##».
    const result = side.locator('.detalhe')
    await expect(result).toContainText('O webhook confere a chave em src/webhook.rs:22')
    await expect(result.locator('.md h2')).toHaveText(['Resposta direta', 'O que encontrei'])
    await expect(result).not.toContainText('##')
    await expect(side.getByTestId('fontes').locator('li').first()).toBeVisible()
    await is(task, 'pronto')
    // A pergunta sobre o resultado fica na ficha: a conversa não muda, nem de frente.
    await tell(page, 'e o webhook, precisa mudar também?')
    await expect(side.locator('.mine')).toHaveText(['e o webhook, precisa mudar também?'])
    await expect(side.getByTestId('rodape')).toHaveCount(1)
    await expect(page.locator('.route').filter({ hasText: 'tarefa' })).toHaveCount(0)
    await expect(done).toHaveCount(2)
    await expect(page.getByTestId('front')).toHaveText('fretes')

    // Fechada, a conversa está como estava; aberta de novo, a da ficha também.
    await side.getByRole('button', { name: 'Fechar' }).click()
    await expect(side).toHaveCount(0)
    await expect(main.locator('.mine')).toHaveCount(2)
    await openRow(task)
    await expect(side.locator('.mine')).toHaveText(['e o webhook, precisa mudar também?'])
    await page.keyboard.press('Escape')

    // Outra pesquisa, parada pelo botão: ela devolve o que tinha.
    await say(page, '/fundo e o webhook, duplica também?')
    const stop = page.getByTestId('grupo-rodando').getByRole('button', { name: /^parar / })
    await stop.click()
    await expect(main.locator('.nota').filter({ hasText: /^pedi para a pesquisa «.*» parar: ela devolve o que tinha$/ })).toBeVisible()
    await is(task.first(), 'parado')
    await is(task.last(), 'pronto')
    await expect(main.locator('.mine').filter({ hasText: '/parar' })).toHaveCount(0)
    // Pelo botão «A fundo», a bolha traz a pergunta dele, sem o comando que o botão escreve.
    await page.getByRole('button', { name: 'A fundo' }).click()
    await say(page, 'e o estorno, duplica?')
    await expect(main.locator('.mine').last()).toHaveText('e o estorno, duplica?')
  } finally {
    await close()
  }
})
