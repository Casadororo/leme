// O resumo do dia: na primeira abertura depois de o leme ficar fechado desde ontem, um cartão no topo
// da conversa diz o que espera o operador, o que saiu desde a última sessão e o que vem hoje. O núcleo
// do demo (`LEME_DEMO_RESUMO`) roda o vigia de verdade com um gh de mentira: a passada anterior foi
// ontem às 19:07, e desde então dois PRs ficaram vermelhos, um pediu review e dois entraram.
import { expect, test } from '@playwright/test'
import { layout, type Event, type Item } from '../src/chat'
import { launch, openRow, say } from './app'

test('o resumo fica sozinho na linha dele, sem se juntar aos avisos seguintes', () => {
  const ev = (id: number, kind: string): Item => ({ k: 'event', e: { t: 'event', id, at: 0, ws: null, kind, reference: '', line: '', open: null, link: null, task: null, detail: [], items: [], since: null } as Event })
  const rows = layout([ev(1, 'resumo'), ev(2, 'merge'), ev(3, 'github')])
  expect(rows.map((r) => (r.k === 'events' ? r.es.map((e) => e.kind) : r.k))).toEqual([['resumo'], ['merge', 'github']])
})

test('a aprovação e o merge do PR de um trabalho ficam na conversa, cada um na linha dele', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_PRS: 'entrou' } })
  try {
    const line = (text: string) => page.locator('.column .event', { hasText: text })
    await expect(line('ana aprovou acme/loja#61')).toBeVisible({ timeout: 20_000 })
    await expect(line('ana aprovou, e acme/loja#62 entrou')).toBeVisible()
  } finally {
    await close()
  }
})

test('na abertura do dia, o cartão diz o que espera você, o que saiu e o que vem hoje', async () => {
  // Ao meio-dia do núcleo, para o lembrete de daqui a uma hora cair hoje a qualquer hora em que o teste rode.
  const { page, close } = await launch({ env: { LEME_DEMO_RESUMO: '1', LEME_DEMO_FUSO: String(12 - new Date().getUTCHours()) } })
  try {
    const day = page.getByTestId('dia')
    await expect(day.getByRole('heading', { level: 2 })).toHaveText('Desde ontem às 19:07')
    const lines = (name: string) => day.locator('div', { has: page.getByRole('heading', { name, exact: true }) }).getByRole('listitem')
    // Os PRs parados por causa do operador, com o que fazer e o link; os que entraram, pelo título.
    await expect(lines('Espera você')).toHaveText([/^Dedup da importação em loteacme\/loja#31 CI vermelho/, /^Prazo de entrega por CEPacme\/loja#33 CI vermelho/, /^Frete grátis por regiãoacme\/loja#40 /])
    await expect(lines('Espera você').getByRole('link').first()).toHaveAttribute('href', 'https://github.com/acme/loja/pull/31')
    await expect(lines('Saiu')).toHaveText([/^Tira a rota antiga de cuponsacme\/loja#28 entrou às \d\d:\d\d$/, /^Log do lote por pedidoacme\/loja#29 entrou às \d\d:\d\d$/])
    await expect(day.getByRole('heading', { name: 'Vem hoje' })).toHaveCount(0)
    // Os avisos que ele cobre (o dos PRs abertos e os dois merges) não aparecem de novo.
    await expect(page.locator('.column .event')).toHaveCount(0)
    // O que a tela fica sabendo depois entra nele: um lembrete para hoje, e o cartão que espera a decisão, que sai decidido.
    await say(page, 'me lembra de conferir a versão no ar daqui a uma hora')
    await expect(lines('Vem hoje')).toHaveText([/^conferir a versão no arhoje às \d\d:\d\d$/])
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    const card = page.locator('[data-testid^="proposta-"]')
    await expect(card).toBeVisible()
    await expect(lines('Espera você').first()).toHaveText('Criar cardacme-loja')
    await day.getByRole('button', { name: 'Criar card' }).click()
    await expect(card).toBeInViewport()
    await card.getByRole('button', { name: 'Recusar' }).click()
    await expect(lines('Espera você')).toHaveCount(3)
    // O /hoje continua.
    await say(page, '/hoje')
    await expect(page.locator('.nota', { hasText: /^\s*eventos: .*resumo 1/ })).toHaveCount(1)
  } finally {
    await close()
  }
})

test('o que muda com o cartão do dia aberto: o PR mergeado, o trabalho que falhou e a linha que se lê', async () => {
  const { page, main, close } = await launch({ inspect: true, env: { LEME_DEMO_RESUMO: '1' } })
  try {
    await expect(page.getByTestId('dia')).toBeVisible()
    // Daqui em diante, só o que o teste manda no lugar do núcleo.
    const emit = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
    const at = Date.now()
    const pr = { name: 'acme/loja#50', title: 'Cupom', url: 'https://github.com/acme/loja/pull/50' }
    const wait = { ...pr, what: 'pronto para o merge', kind: 'pronta' }
    const day = page.getByTestId('dia')
    await emit([{ t: 'clear' }, { t: 'waiting', items: [wait] }, { t: 'event', id: 9001, at, ws: null, kind: 'resumo', reference: '', line: '08:00 · desde ontem às 19:07: 1 PR aprovado', open: null, link: null, task: null, detail: [], since: at - 13 * 3_600_000, items: [{ ...pr, what: ['aprovado'], at: null }] }])
    await expect(day.getByRole('listitem')).toHaveText(['Cupomacme/loja#50 pronto para o merge'])
    // O título que não cabe se corta com reticências numa linha só, e o que fazer fica à vista embaixo.
    await emit([{ t: 'waiting', items: [{ ...wait, title: 'Cupom que vale para o frete e para o pedido inteiro, '.repeat(6) }] }])
    const elo = day.getByRole('listitem').getByRole('link')
    await expect.poll(() => elo.evaluate((e) => e.scrollWidth > e.clientWidth && e.clientHeight < 30 && getComputedStyle(e).textOverflow)).toBe('ellipsis')
    await expect(day.getByRole('listitem')).toContainText('acme/loja#50 pronto para o merge')
    await emit([{ t: 'waiting', items: [] }, { t: 'prs', items: [{ ...pr, state: 'entrou', what: '', task: null, at }], at }])
    await expect(day.getByRole('listitem')).toHaveText([/^Cupomacme\/loja#50 entrou às \d\d:\d\d$/])

    // O que falhou ou parou sozinho espera a pessoa, e sai quando volta a andar; o que ela mesma parou, não.
    const job = (id: string, state: string, summary: string) => ({ t: 'task', task: { id: `trabalho:${id}`, kind: 'trabalho', title: id, ws: 'geral', state, place: 'loja', started_at: at - 9 * 3_600_000, ended_at: at + 60_000, done_at: null, since: '', progress: null, summary, detail: [], text: null, open: `/abrir trabalho:${id}`, link: null, stop: null, plan: [], wanted: [], sources: [], files: [], prs: [], options: [], cost: null, told: [], agenda: null, from: null, proposal: null } })
    // O que acabou com o leme fechado saiu, ainda que o núcleo só o tenha visto ao abrir, e ainda que a última mensagem dele
    // seja de antes da última passada.
    const before = (hours: number, j: ReturnType<typeof job>) => ({ ...j, task: { ...j.task, done_at: at - hours * 3_600_000 } })
    await emit([before(8, job('lote', 'pronto', 'Dedup por tenant.')), before(14, job('prazo', 'pronto', 'Prazo certo.')), job('hoje', 'pronto', 'Acabou depois de abrir.')])
    await expect(day.getByRole('listitem')).toHaveText([/^Cupom/, 'prazoPrazo certo.', 'loteDedup por tenant.'])
    // Começou há 9 h e acabou há 8, com o leme fechado: durou 1 h, e não até o leme abrir e ver.
    await emit([{ t: 'event', id: 9002, at, ws: 'geral', kind: 'tarefa', reference: 'trabalho:lote', line: '', open: null, link: null, task: 'trabalho:lote', detail: [], since: null, items: [] }])
    await expect(page.getByTestId('bloco-trabalho:lote').locator('header .dim')).toHaveText('em 1 h 00')
    await openRow(page.getByTestId('tarefa-trabalho:lote'))
    await expect(page.getByTestId('ficha').locator('header p')).toContainText('levou 1 h 00')
    await page.keyboard.press('Escape')
    const espera = day.locator('.espera').getByRole('listitem')
    await emit([job('dedup', 'falhou', 'não achei a tabela'), job('frete', 'parado', 'parou sem terminar; escreva a ele para continuar'), job('cupom', 'parado', 'parou a seu pedido')])
    await expect(espera).toHaveText(['dedupfalhou: não achei a tabela', 'freteparou sem terminar; escreva a ele para continuar'])
    await emit([job('dedup', 'rodando', ''), job('frete', 'rodando', '')])
    await expect(espera).toHaveCount(0)

    await emit(Array.from({ length: 30 }, (_, i) => ({ t: 'text', ws: 'geral', text: `linha ${i} da conversa`, brief: false })))
    await expect(page.getByText('linha 29 da conversa')).toBeInViewport()
    await page.mouse.move(700, 300)
    await page.mouse.wheel(0, -500)
    await page.waitForTimeout(500)
    const top = () => page.getByText('linha 15 da conversa').evaluate((e) => Math.round(e.getBoundingClientRect().top))
    const [was, tall] = [await top(), (await day.boundingBox())!.height]
    await emit([{ t: 'waiting', items: [wait, { ...wait, url: `${pr.url}1`, name: 'acme/loja#501' }] }])
    await expect.poll(async () => (await day.boundingBox())!.height).toBeGreaterThan(tall)
    expect(await top()).toBe(was)

    // Com a lista inteira aberta, o que chega depois também não move a leitura.
    const many = Array.from({ length: 20 }, (_, i) => ({ ...wait, url: `${pr.url}0${i}`, name: `acme/loja#6${i}` }))
    await emit([{ t: 'waiting', items: many }])
    await day.getByRole('button', { name: 'Mostrar as 20' }).click()
    await expect(espera).toHaveCount(20)
    await page.getByText('linha 15 da conversa').evaluate((e) => e.scrollIntoView({ block: 'center' }))
    await page.waitForTimeout(500)
    const open = await top()
    await emit([{ t: 'waiting', items: [...many] }])
    await page.waitForTimeout(300)
    expect(await top()).toBe(open)

    // Perto do fim, o cartão encolhe mais do que falta para ele, e a linha que se lê também fica.
    const last = () => page.getByText('linha 27 da conversa').evaluate((e) => Math.round(e.getBoundingClientRect().top))
    await page.locator('.meio .talk').evaluate((e) => e.scrollTo(0, e.scrollHeight))
    await page.waitForTimeout(500)
    await page.mouse.wheel(0, -60)
    await page.waitForTimeout(500)
    const close60 = await last()
    await emit([{ t: 'waiting', items: many.slice(0, 1) }])
    await expect(espera).toHaveCount(1)
    // Um pixel é o arredondamento da posição da peça.
    expect(Math.abs((await last()) - close60)).toBeLessThanOrEqual(1)

    // No fim da conversa, o cartão que encolhe não a faz parar de seguir o que chega.
    await emit([{ t: 'waiting', items: many }])
    await expect(espera).toHaveCount(20)
    await page.locator('.meio .talk').evaluate((e) => e.scrollTo(0, e.scrollHeight))
    await page.waitForTimeout(500)
    await emit([{ t: 'waiting', items: [wait] }])
    await expect(espera).toHaveCount(1)
    await emit(Array.from({ length: 10 }, (_, i) => ({ t: 'text', ws: 'geral', text: `linha ${30 + i} da conversa`, brief: false })))
    await expect(page.getByText('linha 39 da conversa')).toBeInViewport({ ratio: 1 })
  } finally {
    await close()
  }
})

test('à meia-noite, o cartão do dia vira a linha do resumo sem nada chegar', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_RESUMO: '1' } })
  try {
    await page.clock.install({ time: new Date() })
    await page.reload()
    await expect(page.getByTestId('dia')).toBeVisible()
    await page.clock.fastForward('24:00:00')
    await expect(page.getByTestId('dia')).toHaveCount(0)
    await expect(page.locator('.column .event', { hasText: 'desde ontem' })).toBeVisible()
  } finally {
    await close()
  }
})
