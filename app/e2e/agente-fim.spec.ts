import { expect, test } from '@playwright/test'
import { launch } from './app'

test('o agente que terminou: pronto no painel com o resumo, e uma linha na conversa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('sobe um agente na loja para contar os arquivos da raiz')
    await box.press('Enter')
    await expect(page.locator('.event').filter({ hasText: 'subiu o agente' })).toContainText('«contar os arquivos»')
    // O demo termina o agente em 3 s; o leme lê o fim, o Haiku resume e a tarefa fica pronta.
    const agent = page.getByTestId('tarefa-agente:d0c0b001')
    await expect(agent.locator('.title')).toHaveText('leme · contar os arquivos')
    await expect(agent.locator('.state')).toHaveText('pronto', { timeout: 15_000 })
    await expect(agent.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    await expect(page.locator('.event').filter({ hasText: 'agente terminou' })).toHaveText(/ · geral · agente terminou: leme · contar os arquivos · abrir$/)
    await expect(agent.locator('button.open')).toHaveText('abrir')
    // A sessão do agente não aparece uma segunda vez no painel.
    await expect(page.getByTestId('tarefa-sessao:d0c0b001-0000-4000-8000-00000000b001')).toHaveCount(0)
    // O clique mostra a última mensagem inteira.
    await agent.locator('.title').click()
    await expect(agent.locator('blockquote')).toHaveText('Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.')
  } finally {
    await close()
  }
})
