// O que o leme escreveu na tela não some: texto, ferramentas, texto. A tela é observada o turno
// inteiro, e a conversa recarregada ou reaberta é a mesma que passou.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { empty, step, type Action } from '../src/chat'
import { autoVoiceListener } from '../src/voice'
import type { Out } from '../src/protocol/Out'
import type { Settings } from '../src/protocol/Settings'
import { demoDir, launch } from './app'

const INTRO = 'Vou ver o PR da importação.'
const ANSWER = /^A duplicação voltou pela importação em lote[\s\S]*entrou ontem à noite\.\s*$/
const LAST = 'Guardei isso para a próxima vez.'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

/** Anota, a cada mudança da tela, todo texto do leme visto até ali, e o que sumiu ou mudou de lugar. */
function watch(page: Page) {
  return page.evaluate(() => {
    const w = window as unknown as { lost: string[]; moved: string[] }
    w.lost = []
    w.moved = []
    const seen: string[] = []
    const places: number[] = []
    const flat = (s: string) => s.replace(/\s/g, '')
    new MutationObserver(() => {
      const column = document.querySelector('.column')!
      const blocks = Array.from(column.querySelectorAll<HTMLElement>('.text'))
      const all = flat(blocks.map((b) => b.textContent).join(''))
      for (const old of seen) if (!all.includes(old)) w.lost.push(old)
      blocks.forEach((b, i) => {
        if (b.textContent) seen[i] = flat(b.textContent)
        // O lugar na conversa (não na janela, que rola para seguir o fim). Um bloco só desce quando o
        // texto de cima ainda está sendo revelado; subir é algo que sumiu acima, e o primeiro não se mexe.
        const top = Math.round(b.getBoundingClientRect().top - column.getBoundingClientRect().top)
        const by = places[i] === undefined ? 0 : top - places[i]
        if (by < -1 || (i === 0 && by > 1)) w.moved.push(`${i}: ${places[i]} → ${top} ${b.className} ${b.textContent!.slice(0, 20)} | ${Array.from(column.querySelectorAll<HTMLElement>(':scope > *, .resposta > *')).map((e) => `${e.className || e.tagName}:${e.offsetHeight}`).join(' ')}`)
        places[i] = top
      })
    }).observe(document.body, { childList: true, subtree: true, characterData: true })
  })
}

const gone = (page: Page) =>
  page.evaluate(() => {
    const { lost, moved } = window as unknown as { lost: string[]; moved: string[] }
    return { lost, moved }
  })

test('texto, ferramentas, texto: nada some nem muda de lugar, e a conversa recarregada e reaberta é a mesma', async () => {
  const demo = demoDir()
  const texts = (page: Page) => page.locator('.column .resposta > .text')
  const same = async (page: Page) => {
    await expect(texts(page)).toHaveText([INTRO, ANSWER, LAST])
    // Só a frase de andamento é mais apagada, e só ela não tem «Ouvir».
    await expect(page.locator('.column .resposta > .text.remark')).toHaveText([INTRO])
    await expect(page.getByTestId('ouvir')).toHaveCount(2)
    // A frase não se repete nos passos.
    await page.getByTestId('rodape').last().locator('button[aria-expanded]').first().click()
    const steps = page.getByTestId('passos-da-resposta').last().locator('li')
    await expect(steps.first()).toBeVisible()
    for (const step of await steps.allTextContents()) expect(step).not.toContain(INTRO)
  }
  try {
    let app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await watch(page)
      await say(page, 'me explica passo a passo a duplicação')
      // Os passos entram embaixo do texto de antes deles.
      await expect(page.getByTestId('live')).toBeVisible()
      await expect(texts(page)).toHaveText([INTRO])
      await expect(page.getByTestId('rodape')).toHaveCount(1)
      await same(page)
      expect(await gone(page)).toEqual({ lost: [], moved: [] })
      await page.reload()
      await same(page)
    } finally {
      await app.close()
    }
    app = await launch({ demo })
    try {
      await same(app.page)
    } finally {
      await app.close()
    }
  } finally {
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('interromper no meio deixa na tela o que já tinha passado', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await watch(page)
    await say(page, 'olha a importação até eu parar')
    await expect(page.getByTestId('partial')).toHaveText('A duplicação voltou pela')
    await say(page, '/parar')
    await expect(page.getByTestId('rodape')).toHaveCount(1)
    await expect(page.locator('.column .resposta > .text')).toHaveText([INTRO, 'A duplicação voltou pela'])
    expect((await gone(page)).lost).toEqual([])
  } finally {
    await close()
  }
})

/** Parado, o que faltava aparece de uma vez, em menos de 0,3 s aqui; escrevendo no ritmo, levaria perto de 6 s. */
const SOON = 1500

test('parar é na hora: o texto congela no clique, e o que já tinha chegado aparece de uma vez com o «Interrompida.»', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const emit = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  const long = (n: number) => `Resposta ${n}. ${'A importação grava o pedido antes de conferir a chave. '.repeat(60)}`.trim()
  const id = (n: number) => `a0000000-0000-4000-8000-00000000000${n}`
  const begin = (n: number) => emit([{ t: 'busy', busy: true }, { t: 'mine', text: `pergunta ${n}`, id: id(n), images: [], ws: '' }, { t: 'answers', ws: 'geral', id: id(n) }, { t: 'partial', ws: 'geral', text: long(n) }])
  const end = (n: number, how: object) => emit([{ t: 'text', ws: 'geral', text: long(n), brief: false }, { t: 'done', ws: 'geral', tools: [], line: '', work: '', secs: 1, cost: 0, deep: [], memory: [], interrupted: false, contaminated: false, error: null, ...how }, { t: 'busy', busy: false }])
  const size = async () => (await page.locator('.resposta .text').last().textContent())!.length
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await begin(1)
    await expect.poll(size).toBeGreaterThan(100)
    await page.getByRole('button', { name: 'Parar', exact: true }).click()
    const [was] = [await size(), await page.waitForTimeout(500)]
    expect(await size()).toBe(was)
    expect(was).toBeLessThan(long(1).length)
    await end(1, { interrupted: true })
    await expect(page.getByText('Interrompida.')).toBeVisible({ timeout: SOON })
    expect(await size()).toBeGreaterThanOrEqual(long(1).length)

    // A resposta seguinte se escreve como sempre; a rede que cai no meio dela também mostra de uma vez o que chegou.
    await begin(2)
    await expect.poll(size).toBeGreaterThan(100)
    expect(await size()).toBeLessThan(long(2).length)
    await end(2, { error: 'sem rede' })
    await expect.poll(size, { timeout: SOON }).toBeGreaterThanOrEqual(long(2).length)
  } finally {
    await close()
  }
})

test('a resposta de uma análise se escreve embaixo da linha dela, onde vai ficar', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const emit = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  const id = 'b0000000-0000-4000-8000-000000000001'
  const [answers, text, done] = [{ t: 'answers', ws: 'geral', id }, (s: string) => ({ t: 'text', ws: 'geral', text: s, brief: false }), { t: 'done', ws: 'geral', tools: [], line: '', work: '', secs: 1, cost: 0, deep: [], memory: [], interrupted: false, contaminated: false, error: null }]
  const task = { id: 'analise:a', kind: 'analise', title: 'importação lenta', ws: 'geral', state: 'pronto', place: 'loja', started_at: 1, ended_at: 2, done_at: 2, since: '', progress: null, summary: null, detail: [], text: null, open: null, link: null, stop: null, plan: [], wanted: [], sources: [], files: [], prs: [], options: [], cost: null, told: [], agenda: null, from: id, proposal: null }
  const begun = { t: 'event', id: 1, at: 0, ws: 'geral', kind: 'analise', reference: '', line: '', open: null, link: null, task: task.id, detail: [], items: [] }
  /** Se a conclusão está embaixo da linha da análise. */
  const under = () => page.evaluate(() => !!(document.querySelector('.nota.analise')!.compareDocumentPosition(Array.from(document.querySelectorAll('.resposta .text')).at(-1)!) & Node.DOCUMENT_POSITION_FOLLOWING))
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await emit([{ t: 'busy', busy: true }, { t: 'mine', text: 'investiga', id, images: [], ws: '' }, answers, text('Abri uma análise.'), done, { t: 'task', task }, begun, answers, { t: 'partial', ws: 'geral', text: 'A importação está lenta porque confere a chave pedido a pedido. '.repeat(4) }])
    await expect(page.locator('.resposta .text').last()).toContainText('A importação')
    expect(await under()).toBe(true)
    await emit([text('A importação está lenta porque confere a chave pedido a pedido. '.repeat(4).trim()), done, { t: 'busy', busy: false }])
    await expect(page.locator('.resposta')).toHaveCount(2)
    expect(await under()).toBe(true)
  } finally {
    await close()
  }
})

// Os relógios do texto andam juntos, como numa máquina ocupada: as duas respostas se redesenham no mesmo instante.
const together = `(() => {
  const real = window.setInterval.bind(window), stop = window.clearInterval.bind(window)
  const fns = new Map(); let id = 1e6
  real(() => { for (const f of [...fns.values()]) f() }, 30)
  window.setInterval = (f, ms, ...a) => (ms === 30 ? (fns.set(++id, f), id) : real(f, ms, ...a))
  window.clearInterval = (i) => { fns.delete(i) || stop(i) }
})()`

test('três respostas que começam igual, escritas ao mesmo tempo: cada uma termina com o rodapé dela', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await page.evaluate(together)
    await say(page, '@pedidos a tabela_pedidos voltou a duplicar?')
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await say(page, '@fretes e a cotação dos correios?')
    await page.waitForTimeout(100)
    await say(page, '@pedidos e a importação em lote?')
    await expect(page.getByTestId('rodape')).toHaveCount(3, { timeout: 20_000 })
  } finally {
    await close()
  }
})

test('dez leituras com uma frase antes de cada: um parágrafo de andamento só, e nada some', async () => {
  const { page, close } = await launch()
  const all = Array.from({ length: 10 }, (_, i) => `Vou ver o ponto ${i + 1}.`).join(' ')
  const check = async () => {
    // Um aviso que chega no meio do turno separa o parágrafo; fora isso, é um só.
    const remarks = page.locator('.column .resposta > .text.remark')
    expect((await remarks.allTextContents()).map((t) => t.trim()).join(' ')).toBe(all)
    expect(await remarks.count()).toBeLessThanOrEqual(2)
    await expect(page.locator('.column .resposta > .text').last()).toHaveText('Li os dez pontos: a duplicação está na importação em lote.')
    await expect(page.getByTestId('ouvir')).toHaveCount(1)
  }
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await watch(page)
    await say(page, 'faz as dez leituras')
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 15_000 })
    await check()
    expect((await gone(page)).lost).toEqual([])
    await page.reload()
    await check()
  } finally {
    await close()
  }
})

test('um bloco só de quebras de linha não tapa os passos', () => {
  const blank = step(empty, { t: 'partial', ws: 'geral', text: '\n\n' } as Action)
  expect(step(blank, { t: 'steps', ws: 'geral', tools: ['leu'], line: 'leu' } as Action).partial).toEqual({})
})

test('a leitura automática lê tudo o que ficou na tela, a frase de andamento também', () => {
  const read: string[] = []
  const ear = autoVoiceListener(
    () => ({ voice: { tts_auto: true } }) as unknown as Settings,
    (_, text) => read.push(text),
  )
  const text = (text: string, brief: boolean): Out => ({ t: 'text', ws: 'geral', text, brief })
  const done = { t: 'done', ws: 'geral', interrupted: false } as unknown as Out
  ear.live()
  for (const o of [text('Vou ver.', true), text('Achei.', false), text('Guardei.', false), done, text('Vou ver.', true), done]) ear.hear(o)
  expect(read).toEqual(['Vou ver.\n\nAchei.\n\nGuardei.', 'Vou ver.'])
})
