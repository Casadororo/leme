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

test('o cartão em edição não perde o rascunho quando a conversa cresce e larga o que ficou para trás', async () => {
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
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    await page.getByTestId('proposta-1').getByRole('button', { name: /^Editar/ }).click()
    await page.getByLabel('texto da proposta').fill('o texto que eu estava escrevendo')
    await more(151)
    await more(6)
    await expect(page.getByLabel('texto da proposta')).toHaveValue('o texto que eu estava escrevendo')
    // Acabada a edição, ela volta a largar.
    await page.getByLabel('texto da proposta').press('Escape')
    await more(1)
    await expect.poll(drawn).toBeLessThan(120)
  } finally {
    await close()
  }
})
