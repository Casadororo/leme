import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('subir um agente: direto quando o operador pede, cartão quando a ideia é do leme', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // O operador pede: o agente sobe na hora, a linha de evento chega na conversa e ele entra no
    // painel como agente, com a frente.
    await say(page, 'sobe um agente na loja para listar os arquivos da raiz')
    await expect(page.locator('.event').filter({ hasText: 'subiu o agente' })).toHaveText(/ · geral · subiu o agente «listar a raiz» em acme\/loja \(sonnet, d0c0b001\)$/)
    const agent = page.getByTestId('tarefa-sessao:d0c0b001-0000-4000-8000-00000000b001')
    await expect(agent.locator('.title')).toHaveText('leme · listar a raiz')
    await expect(agent.locator('.state')).toHaveText('rodando')
    await expect(agent.locator('.where')).toHaveText('loja · geral · agora')
    await expect(page.getByTestId('trabalho-conta')).toHaveText('3 rodando · 1 atenção')

    // A ideia é do leme: o cartão traz o briefing exato e só sobe com a aprovação.
    await say(page, 'sugira um agente para a importação em lote')
    const card = page.getByTestId('proposta-2')
    await expect(card.locator('header')).toHaveText('agente em background · T1 · proposta 2')
    await expect(card.locator('.to')).toHaveText('para importação em lote · acme/loja · sonnet high')
    await expect(card.locator('blockquote')).toHaveText('Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.')
    await expect(page.getByTestId('tarefa-sessao:d0c0b002-0000-4000-8000-00000000b002')).toHaveCount(0)
    await card.getByRole('button', { name: /^Subir/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ subiu o agente «importação em lote» em acme/loja (sonnet, d0c0b002); para parar: claude stop d0c0b002')
    await expect(page.getByTestId('tarefa-sessao:d0c0b002-0000-4000-8000-00000000b002').locator('.state')).toHaveText('rodando')
  } finally {
    await close()
  }
})
