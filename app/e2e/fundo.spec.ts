import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o /fundo roda em segundo plano: a conversa segue, e a pesquisa fica pronta no painel com o resumo', async () => {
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
    await expect(task.locator('.progress')).toContainText('haiku')

    // Com a pesquisa rodando, outra frente conversa.
    await say(page, '@fretes e a cotação dos correios?')
    await expect(page.locator('.done')).toHaveCount(2)
    await expect(task.locator('.state')).toHaveText('rodando')

    // Pronta: o resumo no painel e a linha na conversa.
    await expect(task.locator('.state')).toHaveText('pronto')
    await expect(task.locator('.summary')).toHaveText(
      'A importação em lote duplica porque grava o pedido antes de conferir a chave (src/importacao.rs:40-58). A dedup da acme/loja#12 só cobre o reenvio do webhook.',
    )
    await expect(page.locator('.event').filter({ hasText: 'pesquisa terminou' })).toHaveText(
      / · pedidos · pesquisa terminou: Por que a importação em lote duplica pedido e o webhook não\?$/,
    )
  } finally {
    await close()
  }
})
