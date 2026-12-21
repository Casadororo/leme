import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o painel: só o que o leme começou, o cabeçalho, o detalhe, o /tarefas e o «parar»', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const panel = page.getByTestId('tarefas')
    // Sem nada começado, o painel fica vazio: as sessões que o operador abriu à mão não entram.
    await expect(panel.getByTestId('tarefas-conta')).toHaveText('nada rodando')
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const job = panel.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.progress')).toHaveText('Lendo a raiz da loja.', { timeout: 20_000 })
    // O leme já leu a lista do programa por baixo, com cinco sessões do operador em todos os estados,
    // e só o trabalho dele está no painel.
    await expect(panel.locator('.task')).toHaveCount(1)
    await expect(panel).not.toContainText('dedup da importação em lote')
    await expect(panel.getByTestId('tarefas-conta')).toHaveText('1 rodando')

    // Um clique mostra a pasta e o modelo; outro fecha.
    await job.locator('.title').click()
    await expect(job.locator('.detail p').first()).toHaveText(/^pasta (?:\/|[A-Za-z]:\\)/)
    await expect(job.locator('.detail')).toContainText('modelo sonnet')
    await job.locator('.title').click()
    await expect(job.locator('.detail')).toHaveCount(0)

    // O /tarefas mostra a mesma lista na conversa, como na TUI.
    await say(page, '/tarefas')
    await expect(page.locator('.note.dim').filter({ hasText: 'tarefas do leme · 1 rodando' })).toBeVisible()
    await expect(page.locator('.note').filter({ hasText: /^rodando · listar a raiz · loja · agora · trabalho:\w+$/ })).toBeVisible()

    // «parar» para o trabalho.
    await job.getByRole('button', { name: 'parar' }).click()
    await expect(job.locator('.state')).toHaveText('parado')
    await expect(page.locator('.note').filter({ hasText: 'parei «listar a raiz»' })).toBeVisible()
    await expect(job.getByRole('button', { name: 'parar' })).toHaveCount(0)
    await expect(panel.getByTestId('tarefas-conta')).toHaveText('nada rodando')

    // Recarregada, a interface recebe do núcleo a última lista, sem esperar a próxima leitura.
    await page.reload()
    await expect(page.locator('.task .state')).toHaveText(['parado'])
    const body = await page.locator('body').innerText()
    expect(body).not.toMatch(/d0c0|sessão|Claude Code|claude stop|background|worktree|agente/i)
  } finally {
    await close()
  }
})

test('parar pela conversa: o cérebro acha o trabalho e o para com as palavras do operador', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('rodando')
    await say(page, 'para o trabalho de listar a raiz')
    await expect(page.locator('.text').last()).toHaveText('Parei o trabalho de listar a raiz; ele fica parado no painel.')
    await expect(job.locator('.state')).toHaveText('parado')
    await expect(job.locator('.summary')).toHaveText('parou a seu pedido')
  } finally {
    await close()
  }
})
