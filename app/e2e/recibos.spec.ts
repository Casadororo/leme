// Várias mensagens sem perder o fio: o recibo diz o que cada uma virou, a resposta fica embaixo da mensagem dela sem mover
// a linha que se lê, e, sem rede, elas esperam e saem sozinhas.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { empty, step, type Chat } from '../src/chat'
import { receipts } from '../src/Receipt'
import { demoDir, is, launch, row, say } from './app'

/** O arquivo que derruba a rede do demo. */
const net = (demo: string) => path.join(demo, 'data', 'cerebro', 'rede-caiu.txt')
const mine = (page: Page, text: string) => page.locator('.column > .minha', { hasText: text })

test('o recibo segue o que nasceu da mensagem: o trabalho anda e termina, o cartão espera e é decidido', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const job = mine(page, 'contar os arquivos').getByTestId('recibo')
    await expect(job).toHaveText('virou trabalho', { timeout: 20_000 })
    // Enquanto anda, a própria mensagem tem o «Parar»; terminado, ele sai.
    const stop = mine(page, 'contar os arquivos').getByRole('button', { name: /^parar o trabalho/ })
    await expect(stop).toBeVisible()
    await is(row(page, 'trabalho'), 'pronto', 30_000)
    await expect(stop).toHaveCount(0)
    await expect(job).toHaveText('pronto')
    await job.click()
    await expect(page.getByTestId('ficha')).toBeVisible()
    await page.keyboard.press('Escape')

    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    const card = mine(page, 'abre um card').getByTestId('recibo')
    await expect(card).toHaveText('espera você', { timeout: 20_000 })
    await page.waitForTimeout(1_300) // o intervalo em que uma tecla ainda não decide
    await page.locator('.cartao').getByRole('button', { name: /^Criar/ }).click()
    await expect(card).toHaveText('card criado', { timeout: 20_000 })
  } finally {
    await close()
  }
})

test('sem rede, a mensagem fica guardada e sai sozinha na volta, com a que veio depois dela', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'cai a rede')
    const strip = page.getByTestId('sem-rede')
    await expect(strip).toHaveText('Sem rede. Pode escrever: as mensagens saem sozinhas na volta.', { timeout: 20_000 })
    await say(page, 'e a cotação dos correios?')
    for (const text of ['cai a rede', 'cotação']) await expect(mine(page, text).getByTestId('fila')).toHaveText('guardada até a rede voltar')
    await expect(page.locator('.column .resposta')).toHaveCount(0)
    await page.evaluate(() => dispatchEvent(new Event('online')))
    await expect(strip).toHaveCount(0)
    await expect(page.getByTestId('fila')).toHaveCount(0, { timeout: 30_000 })
    await expect(page.getByTestId('rodape')).not.toHaveCount(0, { timeout: 30_000 })
    // O resumo do vigia chega quando chega, e não conta.
    await expect(page.locator('.column > :not(.aviso)').last()).toHaveClass(/resposta/)
  } finally {
    await close()
  }
})

test('a máquina ficou sem rede: a mensagem nem tenta sair até ela voltar', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // A janela se engana às vezes: quem liga a faixa é a conferência do núcleo.
    await page.context().setOffline(true)
    await page.waitForTimeout(1_500)
    await expect(page.getByTestId('sem-rede')).toHaveCount(0)
    await page.context().setOffline(false)
    fs.writeFileSync(net(demo), '')
    await page.context().setOffline(true)
    await expect(page.getByTestId('sem-rede')).toBeVisible()
    await say(page, 'e a cotação dos correios?')
    await expect(mine(page, 'cotação').getByTestId('fila')).toHaveText('guardada até a rede voltar')
    fs.rmSync(net(demo))
    await page.context().setOffline(false)
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.getByTestId('sem-rede')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('a rede cai no meio da resposta: a que só leu vai de novo sozinha, e a que já agiu espera o «Tentar de novo»', async () => {
  test.setTimeout(90_000)
  for (const text of ['cai no meio: a tabela_pedidos duplicou?', 'cai no meio e guarda o motivo']) {
    const demo = demoDir()
    const { page, close } = await launch({ demo })
    try {
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await say(page, text)
      const said = page.locator('.column .resposta .text')
      await expect(page.getByTestId('partial')).toContainText('A duplicação voltou pela')
      await expect(page.getByTestId('sem-rede')).toBeVisible({ timeout: 8_000 })
      const back = async () => {
        fs.rmSync(net(demo))
        await page.evaluate(() => dispatchEvent(new Event('online')))
        await expect(page.getByTestId('sem-rede')).toHaveCount(0)
      }
      const old = said.filter({ hasText: 'Vou conferir a importação da loja.' })
      if (text.includes('guarda')) {
        const receipt = mine(page, 'cai no meio').getByTestId('recibo')
        await expect(receipt).toHaveText('a rede caiu no meioTentar de novo')
        await back()
        await receipt.getByRole('button', { name: 'Tentar de novo' }).click()
        await expect(receipt).toHaveCount(0)
        await expect(page.getByTestId('rodape')).toHaveCount(2, { timeout: 30_000 })
        await expect(old).toHaveCount(1)
      } else {
        await expect(mine(page, 'cai no meio').getByTestId('fila')).toHaveText('guardada até a rede voltar')
        await expect(old).toHaveCount(1)
        await back()
        await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
        await expect(old).toHaveCount(0)
      }
      await expect(mine(page, 'cai no meio')).toHaveCount(1)
    } finally {
      await close()
    }
  }
})

test('o pedaço que a rede cortou dá lugar à resposta nova, e o que não é dele fica', async () => {
  const at = (n: number) => ({ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' })
  const text = (text: string, ws = 'geral') => ({ t: 'text', ws, text, brief: false })
  const answers = (n: number, again = false) => ({ t: 'answers', ws: 'geral', id: uuid(n), again })
  const read = (...outs: unknown[]) => outs.reduce((c: Chat, o) => step(c, o as never), empty).items.map((it) => (it.k === 'mine' || it.k === 'text' || it.k === 'note' ? it.text : it.k))
  const cut = [at(1), answers(1), text('Pronta.'), done('geral'), at(2), answers(2), text('Vou ver.'), text('De outra.', 'loja'), { t: 'queue', items: [{ ws: 'geral', text: '', id: uuid(2) }] }, { t: 'note', level: 'dim', text: 'chegou depois, sobre «pergunta 1»:', ws: 'geral' }, text('A atrasada.')]
  expect(read(...cut, answers(2, true), text('Inteira.'))).not.toContain('Vou ver.')
  for (const kept of ['Pronta.', 'De outra.', 'A atrasada.', 'Inteira.']) expect(read(...cut, answers(2, true), text('Inteira.'))).toContain(kept)
  // O turno que terminou (o «Tentar de novo», a volta de uma análise) não perde nada.
  expect(read(at(1), answers(1), text('Metade.'), done('geral'), answers(1, true), text('Inteira.'))).toEqual(['pergunta 1', 'Metade.', 'done', 'Inteira.'])
})

const LINE = 'A importação em lote grava um pedido por linha e só confere a chave depois de gravar, então duas linhas passam. '
const uuid = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`
const done = (ws: string) => ({ t: 'done', ws, tools: [], line: '', work: '', secs: 1, cost: 0.01, deep: [], memory: [], interrupted: false, contaminated: false, error: null })

test('duas mensagens lidas de uma vez: a resposta fica embaixo da última, e as duas dizem que foram respondidas', async () => {
  const at = (n: number) => ({ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' })
  const ours = [at(1), { t: 'answers', ws: 'geral', id: uuid(1) }, at(2), { t: 'answers', ws: 'geral', id: uuid(2) }]
  const news = { t: 'event', kind: 'merge', text: '1 PR mergeado', ws: null, task: null }
  const fate = (n: number) => ({ t: 'fate', id: uuid(n), fate: 'respondido', note: '', to: [] })
  const chat = [...ours, news, { t: 'text', ws: 'geral', text: 'As duas.', brief: false }, done('geral'), fate(1), fate(2), at(3)].reduce((c, o) => step(c, o as never), empty)
  expect(chat.items.map((it) => (it.k === 'mine' ? it.text : it.k))).toEqual(['pergunta 1', 'pergunta 2', 'text', 'done', 'event', 'pergunta 3'])
  expect(Array.from(receipts(chat.items, chat), ([id, r]) => [id, r.say])).toEqual([[uuid(1), 'respondida'], [uuid(2), 'respondida']])
})

test('a resposta da análise que chega depois de outra mensagem fica no fim, citando o pedido, e o clique volta a ele', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  const turn = (n: number, text: string) => [{ t: 'answers', ws: 'geral', id: uuid(n) }, { t: 'text', ws: 'geral', text, brief: false }, done('geral')]
  const ask = (n: number, text: string) => [{ t: 'mine', text, id: uuid(n), images: [], ws: '' }]
  const said = () => page.locator('.column').locator('.balao, .cita, .resposta .text').allInnerTexts()
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const first = [...ask(1, 'investiga na loja por que a importação está lenta'), ...turn(1, 'Abri a análise.')]
    await send(first)
    // Sem outra mensagem no meio, a resposta fica no lugar dela, sem citação.
    await send(turn(1, 'Primeira conclusão.'))
    await expect.poll(said).toEqual(['investiga na loja por que a importação está lenta', 'Abri a análise.', 'Primeira conclusão.'])

    await send([...ask(2, 'qual é o prazo do frete para o Acre?'), ...turn(2, LINE.repeat(20)), ...turn(1, 'A importação está lenta porque confere a chave pedido a pedido.')])
    await expect.poll(said).toEqual(['investiga na loja por que a importação está lenta', 'Abri a análise.', 'Primeira conclusão.', 'qual é o prazo do frete para o Acre?', LINE.repeat(20).trim(), 'investiga na loja por que a importação está lenta', 'A importação está lenta porque confere a chave pedido a pedido.'])
    await expect(page.getByText('confere a chave pedido a pedido')).toBeInViewport({ ratio: 1 })
    const asked = mine(page, 'investiga na loja')
    await expect(asked).not.toBeInViewport()
    await page.getByTestId('cita').click()
    await expect(asked).toBeInViewport({ ratio: 1 })
  } finally {
    await close()
  }
})

test('a resposta que chegou tarde e o leme fechou antes de escrever: ao voltar, uma citação só, e a mesma ordem', () => {
  const turn = [{ t: 'answers', ws: 'geral', id: uuid(1) }, { t: 'text', ws: 'geral', text: 'Tarde.', brief: false }, done('geral')]
  const at = (n: number) => [{ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' }, { t: 'answers', ws: 'geral', id: uuid(n) }, done('geral')]
  const card = (id: number) => ({ t: 'proposal', id, ws: 'geral', kind: 'card', done: 'Card criado', to: 'Loja', text: '' })
  const outs = [...at(1), ...at(2), card(7), turn[0], ...turn, card(8), { t: 'event', id: 1, at: 0, ws: 'geral', kind: 'merge', line: 'entrou', items: [], task: null }]
  const chat = outs.reduce((c, o) => step(c, o as never), empty)
  // A resposta não entra no meio do que já está junto, e a novidade que chega depois não a separa do cartão que ela propôs.
  expect(chat.items.map((it) => it.k)).toEqual(['mine', 'done', 'mine', 'event', 'done', 'card', 'cite', 'text', 'done', 'card'])
  // A rede caiu quando ela ia responder, e outra mensagem foi respondida antes da volta: a resposta vai para o fim.
  const later = [...at(1), ...at(2), turn[0], ...at(3), ...turn].reduce((c, o) => step(c, o as never), empty)
  expect(later.items.map((it) => it.k)).toEqual(['mine', 'done', 'mine', 'done', 'mine', 'done', 'cite', 'text', 'done'])
})

test('a mensagem que se junta a uma resposta em andamento é respondida embaixo dela, com outra já respondida ao lado', () => {
  const at = (n: number, ws: string) => [{ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' }, { t: 'answers', ws, id: uuid(n) }]
  const say = (ws: string, text: string) => ({ t: 'text', ws, text, brief: false })
  const back = { t: 'queue', items: [{ ws: 'geral', text: '', id: uuid(2) }] }
  const outs = [...at(1, 'geral'), ...at(2, 'geral#2'), back, ...at(3, 'geral#3'), say('geral#3', 'Três.'), done('geral#3'), { t: 'answers', ws: 'geral', id: uuid(2) }, say('geral', 'Uma e duas.'), done('geral')]
  const read = (outs: unknown[]) => outs.reduce((c: Chat, o) => step(c, o as never), empty).items.map((it) => (it.k === 'mine' || it.k === 'text' ? it.text : it.k))
  const order = ['pergunta 1', 'pergunta 2', 'Uma e duas.', 'done', 'pergunta 3', 'Três.', 'done']
  expect(read(outs)).toEqual(order)
  // Ao reabrir, a conversa volta sem o que é da fila.
  expect(read(outs.filter((o) => o !== back))).toEqual(order)
  // A análise que a primeira abriu termina depois: a resposta vai para o fim, embaixo da citação.
  expect(read([...outs, { t: 'answers', ws: 'geral', id: uuid(1) }, say('geral', 'Achei.'), done('geral')])).toEqual([...order, 'cite', 'Achei.', 'done'])
})

test('«Guardei na memória» fica com a resposta que guardou, com outra mensagem já embaixo', () => {
  const at = (n: number, ws: string) => [{ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' }, { t: 'answers', ws, id: uuid(n) }]
  const kept = (id: number) => ({ t: 'remembered', ws: 'pedidos', id, text: 'um fato' })
  const chat = [...at(1, 'pedidos'), ...at(2, 'fretes'), { t: 'text', ws: 'pedidos', text: 'Guardei.', brief: false }, done('pedidos'), kept(1), kept(2)].reduce((c, o) => step(c, o as never), empty)
  expect(chat.items.map((it) => (it.k === 'mine' ? it.text : it.k === 'kept' ? it.id : it.k))).toEqual(['pergunta 1', 'text', 'done', 1, 2, 'pergunta 2'])
})

test('quem para vê qual mensagem parou no meio e qual nem saiu da fila', () => {
  const at = (n: number) => ({ t: 'mine', text: `pergunta ${n}`, id: uuid(n), images: [], ws: '' })
  const fate = (n: number, note: string) => ({ t: 'fate', id: uuid(n), fate: 'parado', note, to: [] })
  const chat = [at(1), at(2), { t: 'queue', items: [] }, fate(1, ''), fate(2, 'não foi: você parou')].reduce((c, o) => step(c, o as never), empty)
  expect(Array.from(receipts(chat.items, chat), ([id, r]) => [id, r.say])).toEqual([[uuid(1), 'interrompida'], [uuid(2), 'não foi: você parou']])
})

test('o recibo do cartão feito diz o que aconteceu', () => {
  const said = (kind: string, done: string, to: string) => {
    const chat = [
      { t: 'mine', text: 'faz', id: uuid(1), images: [], ws: '' },
      { t: 'proposal', id: 7, ws: 'geral', kind, done, to, text: '' },
      { t: 'decided', id: 7, status: 'feita', line: '' },
      { t: 'fate', id: uuid(1), fate: 'cartao', note: '', to: ['proposta:7'] },
    ].reduce((c, o) => step(c, o as never), empty)
    return receipts(chat.items, chat).get(uuid(1))?.say
  }
  expect(said('envio', 'Enviado', '#loja-suporte · no fio de ontem')).toBe('enviado no #loja-suporte')
  expect(said('envio', 'Enviado', 'Ana Lima')).toBe('enviado para Ana Lima')
  expect(said('card', 'Card criado', 'Loja › Entrada')).toBe('card criado')
  expect(said('trabalho', 'Subiu', 'acme/loja')).toBe('virou trabalho')
})

test('a mensagem que abriu vários trabalhos leva cada um para o seu «Parar»', () => {
  const chat = [
    { t: 'mine', text: 'arruma o frete e o rodapé', id: uuid(1), images: [], ws: '' },
    { t: 'fate', id: uuid(1), fate: 'trabalho', note: '', to: ['trabalho:1', 'trabalho:2'] },
  ].reduce((c, o) => step(c, o as never), empty)
  const task = (id: string) => ({ id, kind: 'trabalho', title: id, state: 'rodando', stop: '/parar', ended_at: null })
  const tasks = { 'trabalho:1': task('trabalho:1'), 'trabalho:2': task('trabalho:2') } as never
  const receipt = receipts(chat.items, { ...chat, tasks }).get(uuid(1))
  expect([receipt?.say, receipt?.jobs?.map((j) => j.id)]).toEqual(['virou 2 trabalhos', ['trabalho:1', 'trabalho:2']])
})

test('a resposta que entra no meio da conversa não move a linha que se lê, acima nem abaixo dela', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await send([
      { t: 'busy', busy: true },
      ...Array.from({ length: 24 }, (_, i) => [
        { t: 'mine', text: `pergunta ${i}.`, id: uuid(i), images: [], ws: '' },
        // A 5 e a 20 ainda esperam a resposta.
        ...(i === 5 || i === 20 ? [] : [{ t: 'answers', ws: 'geral', id: uuid(i) }, { t: 'text', ws: 'geral', text: LINE.repeat(3), brief: false }, done('geral')]),
      ]).flat(),
    ])
    await expect(page.getByText('pergunta 23.')).toBeInViewport()
    const talk = page.locator('.meio .talk')
    await mine(page, 'pergunta 12.').evaluate((el) => el.scrollIntoView({ block: 'center' }))
    await page.waitForTimeout(300)
    // Onde a linha está cada vez que a conversa cresce, depois de a tela se acertar e antes de desenhar. O navegador
    // arredonda a rolagem: um ponto não é a linha andando.
    await mine(page, 'pergunta 12.').evaluate((el) => {
      const w = window as unknown as { grew: number; off: number }
      const at = el.getBoundingClientRect().top
      w.grew = w.off = 0
      new ResizeObserver(() => {
        w.grew++
        w.off = Math.max(w.off, Math.abs(el.getBoundingClientRect().top - at))
      }).observe(el.parentElement!)
    })
    for (const [ws, n] of [['fretes', 5], ['pedidos', 20]] as const) {
      const long = await talk.evaluate((el) => el.scrollHeight)
      await send([{ t: 'answers', ws, id: uuid(n) }])
      for (let i = 0; i < 5; i++) {
        await send([{ t: 'partial', ws, text: LINE.repeat(3) }])
        await page.waitForTimeout(120)
      }
      await send([{ t: 'text', ws, text: LINE.repeat(15), brief: false }, done(ws)])
      await expect.poll(() => talk.evaluate((el) => el.scrollHeight)).toBeGreaterThan(long + 60)
      await page.waitForTimeout(500)
      await expect(mine(page, `pergunta ${n}.`).locator('xpath=following-sibling::*[1]')).toHaveClass(/resposta/)
    }
    const { grew, off } = await page.evaluate(() => {
      const { grew, off } = window as unknown as { grew: number; off: number }
      return { grew, off }
    })
    expect(grew).toBeGreaterThan(5)
    expect(off).toBeLessThanOrEqual(1)
  } finally {
    await close()
  }
})

test('parar no instante em que a rede cai: a resposta seguinte se escreve como sempre', () => {
  const [ask, busy, answers, partial, idle] = [(id: string) => ({ t: 'mine', text: 'e o frete?', id, images: [], ws: '' }), { t: 'busy', busy: true }, (id: string) => ({ t: 'answers', ws: 'geral', id }), { t: 'partial', ws: 'geral', text: 'O prazo ' }, { t: 'busy', busy: false }]
  const run = (...outs: unknown[]) => outs.reduce((c: Chat, o) => step(c, o as never), empty)
  const stopped = [ask(uuid(1)), busy, answers(uuid(1)), { t: 'halt' }]
  expect(run(...stopped).halted).toEqual({ geral: true })
  // Sem rede, o turno acaba sem o fim: a mensagem volta à fila.
  expect(run(...stopped, { t: 'queue', items: [{ id: uuid(1), ws: 'geral', text: 'e o frete?' }] }, idle, ask(uuid(2)), busy, answers(uuid(2)), partial).halted).toEqual({})
})
