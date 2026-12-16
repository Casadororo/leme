import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o /fundo roda em segundo plano: a conversa segue, a pesquisa fica pronta com o resumo, e «abrir» leva à conversa dela', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
    // O turno fecha na hora: o cérebro diz que a pesquisa começou.
    await expect(page.locator('.done')).toHaveCount(1)
    await expect(page.locator('.text').last()).toContainText('Comecei a pesquisa em segundo plano')
    const task = page.locator('[data-testid^="tarefa-pesquisa:"]')
    await expect(task.locator('.title')).toHaveText('Por que a importação em lote duplica pedido e o webhook não?')
    await expect(task.locator('.state')).toHaveText('rodando')
    // A linha ao vivo é a narração da pesquisa.
    await expect(task.locator('.progress')).toContainText(/Vou procurar|Agora vou comparar/)

    // Com a pesquisa rodando, outra frente conversa.
    await say(page, '@fretes e a cotação dos correios?')
    await expect(page.locator('.done')).toHaveCount(2)
    await expect(task.locator('.state')).toHaveText('rodando')

    // Pronta: o resumo no painel e a linha na conversa.
    await expect(task.locator('.state')).toHaveText('pronto')
    await expect(task.locator('.summary')).toHaveText(
      'A importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook.',
    )
    const event = page.locator('.event').filter({ hasText: 'pesquisa terminou' })
    await expect(event).toHaveText(/ · pedidos · pesquisa terminou: Por que a importação em lote duplica pedido e o webhook não\? · abrir$/)

    // «abrir» leva à conversa da tarefa: o cartão com a pergunta e o resultado inteiro ocupa a coluna.
    await event.getByRole('button', { name: 'abrir' }).click()
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.locator(':scope > h2')).toHaveText('Por que a importação em lote duplica pedido e o webhook não?')
    // O resultado no tema de leitura: os títulos do markdown viram títulos, não «##».
    const result = opened.getByTestId('resultado')
    await expect(result).toContainText('O webhook confere a chave em src/webhook.rs:22')
    await expect(result.locator('h2')).toHaveText(['Resposta direta', 'O que encontrei'])
    await expect(result).not.toContainText('##')
    await expect(page.getByTestId('front')).toHaveText(/^pesquisa:/)
    await expect(page.locator('.mine')).toHaveCount(0)
    await expect(task.locator('.state')).toHaveText('feito')
    // A pergunta sobre o resultado fica na conversa da tarefa.
    await say(page, 'e o webhook, precisa mudar também?')
    await expect(page.locator('.route').last()).toHaveText(/^→ pesquisa:\w+ · conversa da tarefa$/)
    await expect(page.locator('.mine')).toHaveText(['e o webhook, precisa mudar também?'])
    await expect(page.locator('.done')).toHaveCount(1)

    // De volta: a conversa principal como estava, na frente da última mensagem (fretes).
    await opened.getByRole('button', { name: '← conversa principal' }).click()
    await expect(page.getByTestId('tarefa-aberta')).toHaveCount(0)
    await expect(page.getByTestId('front')).toHaveText('fretes')
    // A principal tem o /abrir que o botão mandou; a pergunta ficou na da tarefa.
    await expect(page.locator('.mine')).toHaveCount(3)
    await expect(page.locator('.mine').last()).toHaveText(/^\/abrir pesquisa:\w+$/)
    await expect(page.locator('.note').last()).toHaveText('→ fretes · de volta à conversa principal')
  } finally {
    await close()
  }
})
