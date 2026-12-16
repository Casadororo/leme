import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

const jobs = (page: Page) => page.locator('[data-testid^="tarefa-trabalho:"]')

test('começar um trabalho: direto quando o operador pede, cartão quando a ideia é do leme', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // O operador pede: o trabalho começa na hora, a linha chega na conversa e ele entra no painel com
    // a frente, sem nome de programa nem id.
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.title')).toHaveText('listar a raiz')
    await expect(block.locator('.verb')).toHaveText('Trabalhando')
    const job = jobs(page)
    await expect(job.locator('.title')).toHaveText('listar a raiz')
    await expect(job.locator('.state')).toHaveText('rodando')
    await expect(job.locator('.where')).toHaveText('trabalho · loja · geral · agora')
    await expect(page.getByTestId('tarefas-conta')).toHaveText('1 rodando')

    // A ideia é do leme: o cartão traz o briefing exato e só começa com a aprovação.
    await say(page, 'sugira um trabalho para a importação em lote')
    const card = page.getByTestId('proposta-2')
    await expect(card.locator('header strong')).toHaveText('trabalho num repositório')
    await expect(card.locator('.tier')).toHaveText('T1 · interno, desfaz fácil')
    await expect(card.locator('.to')).toHaveText('importação em lote · acme/loja')
    await expect(card.locator('blockquote')).toHaveText('Corrija a importação em lote para conferir a chave antes de gravar, com teste, e abra o PR.')
    await expect(jobs(page)).toHaveCount(1)
    await card.getByRole('button', { name: /^Subir/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ comecei «importação em lote» no acme/loja; ele aparece no painel')
    await expect(jobs(page)).toHaveCount(2)
    await expect(page.getByTestId('tarefas-conta')).toHaveText('2 rodando')
  } finally {
    await close()
  }
})

test('o trabalho que terminou: pronto no painel com o resumo, e uma linha na conversa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    // O demo termina o trabalho em 3 s; o leme lê o fim, o Haiku resume e a tarefa fica pronta.
    const job = jobs(page)
    await expect(job.locator('.title')).toHaveText('contar os arquivos')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await expect(job.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    // Na conversa, o bloco que começou com ele mostra o fim e o resumo, sem outra linha.
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.verb')).toHaveText('Pronto')
    await expect(block.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    await expect(job.getByRole('button', { name: 'abrir' })).toBeVisible()
    await expect(job.getByRole('button', { name: 'parar' })).toHaveCount(0)
    // O clique mostra o modelo no detalhe e a última mensagem inteira.
    await job.locator('.title').click()
    await expect(job.locator('.detail')).toContainText('modelo sonnet')
    await expect(job.locator('blockquote')).toHaveText('Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.')
  } finally {
    await close()
  }
})
