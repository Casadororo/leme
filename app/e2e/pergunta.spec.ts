import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o trabalho que precisa de você: a pergunta no painel, a resposta pela conversa da tarefa, e ele termina', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para conferir a raiz')
    // O demo para o trabalho numa pergunta em 1,5 s: o painel mostra «precisa de você» com ela.
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    await expect(job.locator('.summary')).toHaveText('Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await expect(page.getByTestId('tarefas-conta')).toHaveText('1 precisa de você')
    // Na conversa, a pergunta em âmbar, com as opções que o trabalho deu.
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.locator('header b')).toHaveText('Precisa de você')
    await expect(ask.locator('.q')).toHaveText('Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await expect(ask.getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    await expect(page.getByTestId('contador')).toHaveText('1 precisa de você')

    // «responder» abre a conversa da tarefa, com o pedido e a pergunta.
    await job.getByRole('button', { name: 'responder' }).click()
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.locator('header h2')).toHaveText('conferir a raiz')
    await expect(opened.locator('.state-pill')).toHaveText('precisa de você')
    await expect(opened.getByTestId('resultado')).toHaveText(/^Confiro também as pastas ocultas \(\.git e \.claude\) ou só as visíveis\?/)
    await expect(page.getByTestId('responda')).toBeVisible()
    await expect(page.getByTestId('front')).toHaveText('conferir a raiz')

    // A resposta vai ao trabalho, sem cérebro no meio: ele volta a rodar e termina.
    await say(page, 'Só as visíveis.')
    await expect(page.locator('.note').last()).toHaveText('levei a sua resposta a «conferir a raiz»: ele continua')
    await expect(page.locator('.done')).toHaveCount(0)
    await expect(job.locator('.state')).toHaveText('rodando')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await expect(job.locator('.summary')).toHaveText('Conferiu só as pastas visíveis da raiz (README.md, src/ e docs/), como pedido, sem mudar nada.')
    // A conversa aberta acompanha: o estado e a última mensagem do trabalho.
    await expect(opened.locator('.state-pill')).toHaveText('pronto')
    await expect(opened.getByTestId('resultado')).toHaveText(/^Anotado: Só as visíveis\. Conferi só as pastas visíveis/)
    await expect(page.getByTestId('responda')).toHaveCount(0)
    // A linha do fim vai à conversa principal.
    await opened.getByRole('button', { name: '← conversa principal' }).click()
    // Na principal, a pergunta ficou respondida e o bloco do trabalho mostra o fim.
    await expect(ask.locator('header b')).toHaveText('Você respondeu')
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .verb')).toHaveText('Pronto')

    // Nada na tela fala do programa por baixo nem mostra o id dele.
    const body = await page.locator('body').innerText()
    expect(body).not.toMatch(/d0c0|sessão|Claude Code|claude stop|--resume|background|worktree|agente/i)
  } finally {
    await close()
  }
})
