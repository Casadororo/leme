import { expect, test, type Locator, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'
import { ASKED, seedLongAsk } from './longo'

/** Nada do texto fica escondido à direita. */
const fits = (l: Locator) => l.evaluate((el) => el.scrollWidth <= el.clientWidth)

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
    const texts = page.locator('.column > .text')
    await expect(texts.last()).toHaveText(/^Confiro também as pastas ocultas \(\.git e \.claude\) ou só as visíveis\?/)
    await expect(page.getByTestId('responda').getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    await expect(page.getByTestId('front')).toHaveText('conferir a raiz')

    // Uma pergunta no meio: ele responde, e continua esperando a decisão.
    await say(page, 'qual modelo foi usado?')
    await expect(texts.last()).toHaveText(/^Estou no Sonnet 5\.6, com esforço alto\./, { timeout: 20_000 })
    await expect(opened.locator('.state-pill')).toHaveText('precisa de você', { timeout: 20_000 })
    await expect(page.getByTestId('responda').getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])

    // Na principal, a pergunta de antes está respondida, e a de agora espera, com o texto dela.
    await opened.getByRole('button', { name: '← conversa principal' }).click()
    await expect(ask.locator('header b')).toHaveText(['Você respondeu', 'Precisa de você'])
    await expect(ask.last().locator('.q')).toHaveText('Voltando à pergunta: confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await expect(ask.first().getByRole('button')).toHaveCount(0)
    await job.getByRole('button', { name: 'responder' }).click()

    // A resposta vai a ele, sem cérebro nem nota no meio: ele volta a rodar e termina.
    await say(page, 'Só as visíveis.')
    await expect(page.locator('.column > .mine').last()).toHaveText('Só as visíveis.')
    await expect(page.locator('.done, .note')).toHaveCount(0)
    await expect(job.locator('.state')).toHaveText('rodando')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await expect(job.locator('.summary')).toHaveText('Conferiu só as pastas visíveis da raiz (README.md, src/ e docs/), como pedido, sem mudar nada.')
    // A conversa aberta acompanha: o estado e a última mensagem do trabalho.
    await expect(opened.locator('.state-pill')).toHaveText('pronto')
    await expect(texts.last()).toHaveText(/^Anotado: Só as visíveis\. Conferi só as pastas visíveis/)
    await expect(page.getByTestId('responda')).toHaveCount(0)
    // A linha do fim vai à conversa principal.
    await opened.getByRole('button', { name: '← conversa principal' }).click()
    // Na principal, a pergunta ficou respondida e o bloco do trabalho mostra o fim.
    await expect(ask.locator('header b')).toHaveText(['Você respondeu', 'Você respondeu'])
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .verb')).toHaveText('Pronto')

    // Nada na tela fala do programa por baixo nem mostra o id dele.
    const body = await page.locator('body').innerText()
    expect(body).not.toMatch(/d0c0|sessão|Claude Code|claude stop|--resume|background|worktree|agente/i)
  } finally {
    await close()
  }
})

test('a pergunta no fim de uma mensagem longa aparece inteira, e o que a branch já trazia não conta', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    seedLongAsk(demo)
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    await expect(job.locator('.summary')).toHaveText(ASKED)
    const q = page.locator('[data-testid^="pergunta-"] .q')
    await expect(q).toHaveText(ASKED)
    await expect(q.locator('strong')).toHaveText('primeiro')
    for (const width of [1280, 700]) {
      await page.setViewportSize({ width, height: 800 })
      expect(await fits(q)).toBe(true)
      if (await job.isVisible()) expect(await fits(job.locator('.summary'))).toBe(true)
    }
    await page.setViewportSize({ width: 1280, height: 800 })
    await job.getByRole('button', { name: 'responder' }).click()
    // A mensagem inteira, com a pergunta logo acima das opções: ela não se repete.
    await expect(page.locator('.column > .text').first()).toContainText(ASKED)
    await expect(page.locator('.column > .text').first()).toContainText('P.S. O teste do frete também falha')
    await expect(page.getByTestId('responda').locator('.q')).toHaveCount(0)
    await expect(page.getByTestId('responda').getByRole('button')).toHaveText(['Criar o índice já', 'Limpar antes'])
    // Ele só leu: nenhum arquivo. O plano é uma linha.
    await expect(page.getByTestId('arquivos')).toHaveCount(0)
    await expect(page.getByTestId('plano').locator('summary')).toHaveText('plano · 3 de 4 passos feitos')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o trabalho que bate no limite da conta antes de responder diz por que espera, e não que escreve', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    const { transcript, line } = seedLongAsk(demo)
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    // Ele leu a mensagem do operador, e a conta bateu no limite antes da resposta.
    const at = Date.now()
    const text = 'crie o índice já'
    fs.writeFileSync(path.join(demo, 'data', 'tarefas', 'trabalho_longa.dizer.json'), JSON.stringify([{ n: 1, text, at, sent: at, read: at, error: null, from: null }]))
    const notice = JSON.parse(line('assistant', 'l1', at + 10, "You've hit your 5-hour limit · resets 3:20pm"))
    notice.message.model = '<synthetic>'
    notice.quotaLimits = { status: 'rejected', resetsAt: Math.round(at / 1000) + 3_600 }
    fs.appendFileSync(transcript, line('user', 'u1', at, `O operador diz: ${text}`) + JSON.stringify(notice) + '\n')
    await expect(job.locator('.state')).toHaveText('rodando', { timeout: 20_000 })
    await job.getByRole('button', { name: 'abrir' }).click()
    await expect(page.locator('.column > .mine')).toHaveText([text])
    await expect(page.getByTestId('escrevendo')).toHaveText(/^parou no limite de uso da conta; o limite volta .*, e continuo sozinho$/)
    await expect(page.locator('.column').getByText('hit your 5-hour limit')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})
