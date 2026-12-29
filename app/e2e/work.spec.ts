import { expect, test } from '@playwright/test'
import { is, launch, openRow, row, say } from './app'

test('a barra: só o que o leme começou, o estado, a ficha, o /tarefas e o «parar»', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const side = page.getByTestId('lateral')
    // Sem nada começado, a barra fica vazia: as sessões que o operador abriu à mão não entram.
    await expect(side.getByTestId('grupo-rodando')).toHaveText('Nenhum trabalho em andamento.')
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const job = row(page, 'trabalho')
    await expect(job.locator('.agora')).toHaveText('Lendo a raiz da loja.', { timeout: 20_000 })
    await is(job, 'rodando')
    // O leme já leu a lista do programa por baixo, com cinco sessões do operador em todos os estados,
    // e só o trabalho dele está na barra.
    await expect(side.locator('.item')).toHaveCount(1)
    await expect(side).not.toContainText('dedup da importação em lote')
    await expect(side.locator('h3')).toHaveText(['Em andamento'])

    // Um clique abre a ficha, com a pasta e o modelo; outro a fecha.
    await openRow(job)
    const sheet = page.getByTestId('ficha')
    await expect(sheet.locator('h2')).toHaveText('listar a raiz')
    await expect(sheet.getByTestId('custo')).toHaveText(/pasta (?:\/|[A-Za-z]:\\)/)
    await expect(sheet.getByTestId('custo')).toContainText('modelo sonnet')
    await openRow(job)
    await expect(sheet).toHaveCount(0)

    // O /tarefas mostra a mesma lista na conversa, como na TUI.
    await say(page, '/tarefas')
    await expect(page.locator('.nota.dim').filter({ hasText: 'tarefas do leme · 1 rodando' })).toBeVisible()
    await expect(page.locator('.nota').filter({ hasText: /^rodando · listar a raiz · loja · agora · trabalho:\w+$/ })).toBeVisible()

    // «Parar» para o trabalho.
    await job.hover()
    await job.getByRole('button', { name: 'parar' }).click()
    await is(job, 'parado')
    await expect(page.locator('.nota').filter({ hasText: 'parei «listar a raiz»' })).toBeVisible()
    // O clique não é uma mensagem: nenhuma bolha com o comando. O digitado (`/tarefas`) continua.
    await expect(page.locator('.mine').filter({ hasText: '/parar' })).toHaveCount(0)
    await expect(page.locator('.mine').filter({ hasText: '/tarefas' })).toHaveCount(1)
    await expect(job.getByRole('button', { name: 'parar' })).toHaveCount(0)
    await expect(side.locator('h3')).toHaveText(['Hoje 1'])

    // Recarregada, a interface recebe do núcleo a última lista, sem esperar a próxima leitura.
    await page.reload()
    await is(row(page, 'trabalho'), 'parado')
    await expect(page.locator('.nota').filter({ hasText: 'parei «listar a raiz»' })).toBeVisible()
    await expect(page.locator('.mine').filter({ hasText: '/parar' })).toHaveCount(0)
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
    const job = row(page, 'trabalho')
    await is(job, 'rodando')
    await say(page, 'para o trabalho de listar a raiz')
    await expect(page.locator('.text').last()).toHaveText('Parei o trabalho de listar a raiz; ele fica na barra, parado.')
    await is(job, 'parado')
    // Larga, a barra diz como cada um terminou.
    await page.keyboard.press('Control+b')
    await expect(job.locator('.agora')).toHaveText('parou a seu pedido')
  } finally {
    await close()
  }
})
