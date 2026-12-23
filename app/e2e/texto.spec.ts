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
    // A linha nova reserva 24px até ser desenhada (`content-visibility`): medida aqui, antes da pintura,
    // ela daria um lugar que ninguém vê.
    const sheet = new CSSStyleSheet()
    sheet.replaceSync('.column > * { content-visibility: visible !important }')
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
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
