import { expect, test, type Locator } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { asks, demoDir, is, launch, openRow, removeDir, row, say, tell } from './app'
import { ASKED, seedLongAsk, SHOWN } from './longo'

/** Nada do texto fica escondido à direita. */
const fits = (l: Locator) => l.evaluate((el) => el.scrollWidth <= el.clientWidth)

test('o trabalho parado depois de responder: o resultado diz o motivo, e não a resposta de antes', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a conferência do fechamento')
    const result = page.locator('section[data-testid^="bloco-trabalho:"]')
    await expect(result).toContainText('Revisei o export', { timeout: 45_000 })
    await result.getByRole('button', { name: 'Pedir o que falta' }).click()
    const going = row(page, 'trabalho')
    await openRow(going)
    await page.getByTestId('ficha').getByRole('button', { name: /^parar/i }).click()
    // O resultado parado vira uma linha, que o clique abre.
    await page.locator('button[data-testid^="bloco-trabalho:"]').click({ timeout: 20_000 })
    await expect(result.locator('.summary')).toHaveText(/parou/)
    await expect(result).not.toContainText('Revisei o export')
  } finally {
    await close()
  }
})

test('o trabalho que precisa de você: a pergunta na barra e na conversa, a resposta pela ficha dele, e ele termina', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para conferir a raiz')
    // O demo para o trabalho numa pergunta em 1,5 s: a barra o põe no alto, em «Precisa de você».
    const waits = asks(page)
    await expect(waits.locator('b')).toHaveText('conferir a raiz', { timeout: 20_000 })
    await expect(waits.locator('.agora')).toHaveText('pergunta')
    await expect(row(page, 'trabalho')).toHaveCount(0)
    await expect(page.getByTestId('aviso-contador')).toHaveText('1 precisa de você')
    // Na conversa, a pergunta em âmbar, com as opções que o trabalho deu.
    const open = page.locator('.meio section[data-testid^="pergunta-"]')
    const past = page.locator('.meio .respondida[data-testid^="pergunta-"]')
    await expect(open.locator('header')).toContainText('conferir a raizprecisa de você')
    await expect(open.locator('.q')).toHaveText('Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await expect(open.locator('.acoes').getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    // A linha da barra leva até ela.
    await waits.locator('.cobre').click()
    await expect(open).toHaveAttribute('data-achei', '')

    // «Abrir» mostra a ficha dele ao lado, com a pergunta, e a conversa continua à vista.
    await open.getByRole('button', { name: 'Abrir' }).click()
    const side = page.getByTestId('ficha')
    await expect(side.locator('h2')).toHaveText('conferir a raiz')
    const texts = side.locator('.resposta .text')
    await expect(texts.last()).toHaveText(/^Confiro também as pastas ocultas \(\.git e \.claude\) ou só as visíveis\?/)
    await expect(side.getByTestId('responda').locator('.acoes').getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    await expect(open).toBeVisible()

    // Uma pergunta no meio: ele responde, e continua esperando a decisão.
    await tell(page, 'qual modelo foi usado?')
    await expect(texts.last()).toHaveText(/^Estou no Sonnet 5\.6, com esforço alto\./, { timeout: 20_000 })
    await expect(waits).toHaveCount(1, { timeout: 20_000 })
    await expect(side.getByTestId('responda').locator('.acoes').getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])

    // Na conversa, a pergunta de antes está respondida, e a de agora espera, com o texto dela.
    await expect(past).toHaveCount(1)
    // Respondida, ela é uma linha só, que abre a pergunta inteira e recolhe de novo.
    const line = past.getByRole('button')
    await expect(line).toHaveAttribute('aria-expanded', 'false')
    expect((await past.locator('.balao').boundingBox())!.height).toBeLessThan(50)
    await line.click()
    await expect(past.locator('.cita.md')).toHaveText('Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')
    await line.click()
    await expect(past.locator('.cita.md')).toHaveCount(0)
    await expect(open).toHaveCount(1)
    await expect(open.locator('.q')).toHaveText('Voltando à pergunta: confiro também as pastas ocultas (.git e .claude) ou só as visíveis?')

    // A resposta vai a ele, sem cérebro nem nota no meio: ele volta a rodar e termina.
    await tell(page, 'Só as visíveis.')
    await expect(side.locator('.mine').last()).toHaveText('Só as visíveis.')
    await expect(side.locator('.nota')).toHaveCount(0)
    await expect(side.getByTestId('rodape')).toHaveCount(0)
    await is(row(page, 'trabalho'), 'rodando')
    await is(row(page, 'trabalho'), 'pronto', 30_000)
    // A ficha aberta acompanha: a última mensagem do trabalho, e nada mais a responder.
    await expect(side.locator('.topo-detalhe .dim')).toContainText('levou ')
    await expect(texts.last()).toHaveText(/^Anotado: Só as visíveis\. Conferi só as pastas visíveis/)
    await expect(side.getByTestId('responda')).toHaveCount(0)
    await side.getByRole('button', { name: 'Fechar' }).click()
    // Na conversa, as duas perguntas ficaram respondidas, e o resultado dele chegou.
    await expect(open).toHaveCount(0)
    await expect(past).toHaveCount(2)
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .summary')).toHaveText(/^Anotado: Só as visíveis\. Conferi só as pastas visíveis/)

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
    await expect(asks(page)).toHaveCount(1, { timeout: 20_000 })
    const q = page.locator('[data-testid^="pergunta-"] .q')
    await expect(q).toHaveText(SHOWN)
    await expect(q.locator('strong')).toHaveText('primeiro')
    for (const width of [1280, 700]) {
      await page.setViewportSize({ width, height: 800 })
      expect(await fits(q)).toBe(true)
    }
    await page.setViewportSize({ width: 1280, height: 800 })
    await page.locator('[data-testid^="pergunta-"]').getByRole('button', { name: 'Abrir' }).click()
    const side = page.getByTestId('ficha')
    // A mensagem inteira, com a pergunta logo acima das opções: ela não se repete.
    await expect(side.locator('.resposta .text').first()).toContainText(SHOWN)
    await expect(side.locator('.resposta .text').first()).toContainText('P.S. O teste do frete também falha')
    await expect(side.getByTestId('responda').locator('.q')).toHaveCount(0)
    await expect(side.getByTestId('responda').locator('.acoes').getByRole('button')).toHaveText(['Criar o índice já', 'Limpar antes'])
    // Ele só leu: nenhum arquivo.
    await expect(side.getByTestId('arquivos')).toHaveCount(0)
    // Respondida, a linha recolhida mostra o texto sem as marcas do markdown.
    await side.getByRole('button', { name: 'Fechar' }).click()
    await page.locator('[data-testid^="pergunta-"]').getByRole('button', { name: 'Criar o índice já' }).click()
    const line = page.locator('.respondida button.cita')
    await expect(line).toContainText('eu faço primeiro: criar o índice único em tabela_pedidos já')
    await expect(line).not.toContainText(/[*`]/)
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
    await expect(asks(page)).toHaveCount(1, { timeout: 20_000 })
    // Ele leu a mensagem do operador, e a conta bateu no limite antes da resposta.
    const at = Date.now()
    const text = 'crie o índice já'
    fs.writeFileSync(path.join(demo, 'data', 'tarefas', 'trabalho_longa.dizer.json'), JSON.stringify([{ n: 1, text, at, sent: at, read: at, error: null, from: null }]))
    const notice = JSON.parse(line('assistant', 'l1', at + 10, "You've hit your 5-hour limit · resets 3:20pm"))
    notice.message.model = '<synthetic>'
    notice.quotaLimits = { status: 'rejected', resetsAt: Math.round(at / 1000) + 3_600 }
    fs.appendFileSync(transcript, line('user', 'u1', at, `O operador diz: ${text}`) + JSON.stringify(notice) + '\n')
    await is(row(page, 'trabalho'), 'rodando')
    await openRow(row(page, 'trabalho'))
    await expect(page.getByTestId('ficha').locator('.mine')).toHaveText([text])
    await expect(page.getByTestId('escrevendo')).toHaveText(/^parou no limite de uso da conta; o limite volta .*, e continuo sozinho$/)
    // Parado, nada gira.
    await expect(page.getByTestId('escrevendo').locator('.timao')).not.toHaveClass(/gira/)
    await expect(page.locator('.column').getByText('hit your 5-hour limit')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('a linha do que ele faz é o passo, com o mesmo timão nas duas conversas, e nunca a resposta', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_PENSAR: '7' } })
  try {
    const { transcript } = seedLongAsk(demo)
    await expect(asks(page)).toHaveCount(1, { timeout: 20_000 })
    const step = (id: string, description: string) =>
      JSON.stringify({ type: 'assistant', uuid: id, sessionId: 's', cwd: '/src/loja', timestamp: new Date().toISOString(), message: { role: 'assistant', stop_reason: 'tool_use', content: [{ type: 'tool_use', id, name: 'Bash', input: { command: 'x', description } }] } }) + '\n'
    const done = (id: string) =>
      JSON.stringify({ type: 'user', timestamp: new Date().toISOString(), message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content: 'ok' }] } }) + '\n'
    const first = 'Confere o que sobrou no lote de pedidos'
    fs.appendFileSync(transcript, step('p1', first))
    fs.rmSync(path.join(demo, 'bg', 'd0c0b101.pergunta'))
    const job = row(page, 'trabalho')
    await is(job, 'rodando')
    await expect(job.locator('.agora')).toHaveText(first, { timeout: 15_000 })
    await openRow(job)
    // Sem nenhuma mensagem sua, a conversa com ele já tem o timão da principal: girando, com o passo e a palavra.
    const live = page.getByTestId('escrevendo')
    await expect(page.getByTestId('ficha').locator('.mine')).toHaveCount(0)
    await expect(live.getByTestId('passo-de-agora')).toHaveText(first)
    await expect(live.locator('.timao')).toHaveClass(/gira/)
    await expect(live.getByTestId('palavra')).toBeVisible()
    fs.appendFileSync(transcript, done('p1') + step('p2', 'Cria o índice na tabela de pedidos'))
    await expect(live.getByTestId('passo-de-agora')).toHaveText('Cria o índice na tabela de pedidos', { timeout: 15_000 })
    // Respondeu e nada roda: a resposta entra na conversa, e a linha some em vez de repeti-la.
    const reply = 'Criei o índice na tabela de pedidos.'
    fs.appendFileSync(transcript, done('p2') + JSON.stringify({ type: 'assistant', uuid: 'a9', sessionId: 's', cwd: '/src/loja', timestamp: new Date().toISOString(), message: { role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: reply }] } }) + '\n')
    await expect(live).toHaveCount(0, { timeout: 15_000 })
    await expect(job.locator('.agora')).toHaveCount(0)
    await page.getByTestId('ficha').getByRole('button', { name: 'Fechar' }).click()
    // Na conversa principal, o mesmo timão enquanto o leme responde.
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.getByTestId('live').locator('.timao')).toHaveClass(/gira/)
  } finally {
    await close()
    await removeDir(demo)
  }
})
