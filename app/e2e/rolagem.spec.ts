// A conversa longa: a tela desenha só o fim e traz as mensagens de antes ao subir. A linha que se lê fica no lugar, subindo
// ou quando chega algo, e nada fica fora de alcance.
import { expect, test, type Page } from '@playwright/test'
import { is, launch, row, say } from './app'

const LINE = 'A importação em lote grava um pedido por linha e só confere a chave depois de gravar, então duas linhas passam. '

/** Uma conversa de `n` trocas, com respostas de uma linha a uma lista de catorze, como o núcleo a mandaria. */
function past(n: number) {
  return Array.from({ length: n }, (_, i) => {
    const text = i % 5 === 4 ? `${Array.from({ length: 14 }, (_, k) => `${k + 1}. ${LINE}`).join('\n')}\n\n\`\`\`sql\nSELECT chave FROM tabela_pedidos;\n\`\`\`` : `Resposta ${i}. ${LINE.repeat(1 + (i % 4))}`
    return [
      { t: 'mine', text: `pergunta ${i}`, id: null, images: [], ws: '' },
      { t: 'text', ws: 'geral', text, brief: false },
      { t: 'done', ws: 'geral', tools: ['leu 1 arquivo'], line: '', work: 'leu 1 arquivo', secs: 2, cost: 0.03, deep: [], memory: [], interrupted: false, contaminated: false, error: null },
    ]
  }).flat()
}

/** Onde está a linha que se lê: a do meio da vista, ou a de antes (`keep`). */
const line = (page: Page, keep: boolean) =>
  page.evaluate((keep) => {
    const w = window as unknown as { line: Element }
    const box = document.querySelector('.talk')!.getBoundingClientRect()
    if (!keep) w.line = Array.from(document.querySelector('.column')!.children).find((el) => el.getBoundingClientRect().bottom > box.top + box.height / 2)!
    return w.line.isConnected ? Math.round(w.line.getBoundingClientRect().top) : NaN
  }, keep)

test('a conversa de mil mensagens: subir não faz a linha lida saltar, o que chega não a move, e a primeira se alcança', async () => {
  test.setTimeout(120_000)
  const { page, main, close } = await launch({ inspect: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    await is(row(page, 'trabalho'), 'pronto', 60_000)
    await send(past(501))
    await expect(page.getByText('pergunta 500', { exact: true })).toBeInViewport()
    // Só o fim está desenhado.
    expect(await page.locator('main .mine').count()).toBeLessThan(120)

    await page.mouse.move(800, 400)
    const steps: number[] = []
    for (let i = 0; i < 60; i++) {
      const before = await line(page, false)
      await page.mouse.wheel(0, -240)
      await page.waitForTimeout(60)
      steps.push((await line(page, true)) - before)
    }
    // A linha anda o que a roda rolou, com uma folga para o passo que o quadro seguinte ainda acaba.
    expect(steps.filter((by) => !(by >= 0 && by <= 480))).toEqual([])
    expect(steps.reduce((a, b) => a + b)).toBeGreaterThan(200 * 60)

    // Lendo acima, chega coisa nova: ela não sai do lugar.
    await page.waitForTimeout(300)
    const read = await line(page, false)
    await send(past(3))
    await expect(page.getByTestId('novas')).toBeVisible()
    await page.waitForTimeout(400)
    expect(Math.abs((await line(page, true)) - read)).toBeLessThanOrEqual(1)

    // A primeira mensagem de todas se alcança rolando.
    await expect
      .poll(async () => {
        await page.evaluate(() => document.querySelector('.talk')!.scrollTo({ top: 0 }))
        await page.waitForTimeout(50)
        return page.getByText('começa um trabalho na loja para contar os arquivos da raiz').first().isVisible()
      }, { timeout: 60_000 })
      .toBe(true)

    // De volta ao fim, a conversa larga o que ficou para trás quando chega mais.
    await page.getByTestId('novas').click()
    await send(past(1))
    await expect.poll(() => page.locator('main .mine').count()).toBeLessThan(120)
  } finally {
    await close()
  }
})

test('o cartão que ficou acima do que a tela desenha: a barra e a tecla levam até ele', async () => {
  test.setTimeout(120_000)
  const { page, main, close } = await launch({ inspect: true })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    const card = page.locator('.column').getByTestId('proposta-1')
    await expect(card).toBeVisible()
    await main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(past(301))}) w.send('leme:out', o) })()`)
    await expect(page.getByText('pergunta 300', { exact: true })).toBeInViewport()
    await expect(card).toHaveCount(0)
    // A tecla não decide o que não se vê: ela leva até ele e diz por quê.
    const box = page.getByLabel('mensagem', { exact: true })
    await box.press('Enter')
    await expect(page.getByTestId('tecla')).toContainText('tecle de novo')
    await expect(card).toBeInViewport()
    await expect(card.getByRole('button', { name: /^Criar/ })).toBeEnabled()
    // De novo longe dele, a linha da barra leva ao mesmo lugar.
    await page.evaluate(() => document.querySelector('.talk')!.scrollTo({ top: 1e9 }))
    await expect(card).not.toBeInViewport()
    await page.getByTestId('grupo-precisa').locator('.cobre').first().click()
    await expect(card).toBeInViewport()
  } finally {
    await close()
  }
})

for (const [what, ask, open, field] of [
  ['o cartão em edição', 'abre um card no quadro da loja para a dedup em lote', /^Editar/, 'texto da proposta'],
  ['a resposta com as próprias palavras', 'começa um trabalho na loja para conferir a raiz', null, 'resposta'],
] as const) {
  test(`${what} não perde o rascunho quando a conversa cresce e larga o que ficou para trás`, async () => {
    test.setTimeout(60_000)
    const { page, main, close } = await launch({ inspect: true })
    const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
    const drawn = () => page.locator('main .mine').count()
    /** Chega mais conversa, com o operador no fim dela. */
    const more = async (n: number) => {
      await send(past(n))
      const last = page.getByText(`pergunta ${n - 1}`, { exact: true }).last()
      await expect(async () => {
        await page.locator('.meio .talk').evaluate((el) => el.scrollTo({ top: el.scrollHeight }))
        await expect(last).toBeInViewport({ timeout: 300 })
      }).toPass()
    }
    try {
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await say(page, ask)
      if (open) await page.locator('.column').getByRole('button', { name: open }).click()
      const draft = page.locator('.column').getByLabel(field, { exact: true })
      await draft.fill('o texto que eu estava escrevendo')
      await more(151)
      await more(6)
      await expect(draft).toHaveValue('o texto que eu estava escrevendo')
      // Acabada a edição, ela volta a largar.
      if (open) await draft.press('Escape')
      else await draft.fill('')
      await more(1)
      await expect.poll(drawn).toBeLessThan(120)
    } finally {
      await close()
    }
  })
}

test('a conversa que larga as linhas de cima continua no fim, mesmo com uma peça crescendo no mesmo quadro', async () => {
  const { page, main, close } = await launch({ inspect: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const short = (from: number, n: number) => Array.from({ length: n }, (_, i) => ({ t: 'mine', text: `curta ${from + i}`, id: `c${from + i}`, images: [], ws: '' }))
    await send(past(60))
    await expect(page.getByText('pergunta 59', { exact: true })).toBeAttached()
    await page.waitForTimeout(300)
    // As de cima saem, o navegador puxa a rolagem para o fim novo, e algo cresce antes de o aviso dela chegar.
    await page.evaluate(() => {
      const col = document.querySelector<HTMLElement>('.meio .column')!
      let left = 0
      new MutationObserver((ms) => {
        left += ms.reduce((n, m) => n + m.removedNodes.length, 0)
        if (left < 50 || col.style.paddingBottom) return
        void col.parentElement!.scrollTop
        col.style.paddingBottom = '90px'
      }).observe(col, { childList: true })
    })
    for (let i = 0; i < 40; i += 10) {
      await send(short(i, 10))
      await expect(page.getByText(`curta ${i + 9}`, { exact: true })).toBeInViewport()
    }
    await expect(page.locator('.meio .column')).toHaveCSS('padding-bottom', '90px')
  } finally {
    await close()
  }
})

test('a conversa que encolhe e cresce no mesmo quadro continua no fim, e a roda para cima solta na hora', async () => {
  // Com o movimento ligado: é ao medir as peças que o navegador corta a rolagem entre uma mudança e outra.
  const { page, main, close } = await launch({ inspect: true, motion: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  const left = () => page.locator('.meio .talk').evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)
  const mine = (id: string) => ({ t: 'mine', text: `curta ${id}`, id, images: [], ws: '' })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await send(past(20))
    await expect(page.getByText('pergunta 19', { exact: true })).toBeAttached()
    // A mensagem `a` encolhe a conversa, como o resultado aberto que vira linha, e algo a faz crescer antes do quadro
    // seguinte: o navegador corta a rolagem na primeira mudança, e o aviso do corte só chega depois da segunda.
    await page.evaluate(() => {
      const sheet = new CSSStyleSheet()
      sheet.replaceSync('.meio .column { padding-bottom: 400px } .meio .column:has([data-m="a"]) { padding-bottom: 0 }')
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
      const col = document.querySelector<HTMLElement>('.meio .column')!
      new MutationObserver(() => {
        if (col.querySelector('[data-m="a"]')) col.style.paddingBottom = '300px'
      }).observe(col, { childList: true })
    })
    await expect.poll(left).toBeLessThanOrEqual(1)
    await send([mine('a')])
    await expect(page.locator('.meio .column')).toHaveCSS('padding-bottom', '300px')
    await page.waitForTimeout(700)
    expect(await left()).toBeLessThanOrEqual(1)
    await expect(page.getByTestId('novas')).toHaveCount(0)

    // Quem sobe com a roda fica onde parou, chegue o que chegar.
    await page.mouse.move(800, 400)
    await page.mouse.wheel(0, -120)
    await send([mine('c')])
    await page.waitForTimeout(400)
    expect(await left()).toBeGreaterThan(100)
    await send([mine('d')])
    await expect(page.getByTestId('novas')).toBeVisible()
  } finally {
    await close()
  }
})

test('quem lê em cima fica onde está quando a primeira linha desenhada sai da conversa, e Home vai ao começo de uma vez', async () => {
  test.setTimeout(60_000)
  const { page, main, close } = await launch({ inspect: true })
  const send = (outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  let n = 0
  const event = (kind: string, task: string) => ({ t: 'event', id: 9000 + ++n, at: 0, ws: 'geral', kind, reference: task, line: task, detail: [], link: null, open: null, task })
  const jobs = Array.from({ length: 180 }, (_, i) => `trabalho-${i}`)
  const talk = page.locator('.meio .talk')
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // Cada troca vem depois do começo de um trabalho, que ainda anda. Aos poucos, para a conversa largar as de cima.
    for (let i = 0; i < jobs.length; i += 20) {
      await send(jobs.slice(i, i + 20).flatMap((id, k) => [event('trabalho', id), { t: 'mine', text: `pergunta ${i + k}`, id: `p${i + k}`, images: [], ws: '' }]))
      await expect(page.getByText(`pergunta ${i + 19}`, { exact: true })).toBeInViewport()
    }
    const drawn = () => page.locator('main .mine').count()
    const few = await drawn()
    expect(few).toBeLessThan(jobs.length)
    // Sobe até as linhas de antes entrarem.
    await expect(async () => {
      await talk.evaluate((el) => el.scrollTo({ top: 0 }))
      await page.waitForTimeout(100)
      expect(await drawn()).toBeGreaterThan(few)
    }).toPass({ timeout: 15_000 })
    await page.waitForTimeout(300)
    const many = await drawn()
    const read = await line(page, false)
    // Terminam os que começaram acima da vista: o começo de cada um sai da conversa, e um deles é a primeira linha desenhada.
    const seen = await talk.evaluate((el) => {
      const top = el.getBoundingClientRect().top
      return Array.from(el.querySelectorAll('.mine')).findIndex((m) => m.getBoundingClientRect().top > top)
    })
    expect(seen).toBeGreaterThan(5)
    for (const id of jobs.slice(0, jobs.length - many + seen - 1)) await send([event('tarefa', id)])
    await page.waitForTimeout(300)
    expect(await drawn()).toBeGreaterThanOrEqual(many)
    expect(Math.abs((await line(page, true)) - read)).toBeLessThanOrEqual(1)

    await talk.focus()
    await page.keyboard.press('End')
    await page.keyboard.press('Home')
    await expect(page.getByText('pergunta 0', { exact: true })).toBeInViewport()
  } finally {
    await close()
  }
})
