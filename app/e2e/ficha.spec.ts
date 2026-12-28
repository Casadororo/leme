// A conversa com um trabalho, na ficha: o que chega depois de aberta entra como na principal (no ritmo de leitura, e a
// mensagem sai da caixa da ficha), e o que já estava lá não se anima.
import { expect, test } from '@playwright/test'
import { launch } from './app'

const at = Date.now() - 60_000
const job = { id: 'trabalho:f1', kind: 'trabalho', title: 'contar os arquivos', ws: 'geral', state: 'pronto', place: 'loja', started_at: at, ended_at: at, done_at: null, since: '', progress: null, summary: 'Feito.', detail: [], text: null, open: '/abrir trabalho:f1', link: null, stop: null, plan: [], wanted: [], sources: [], files: [], prs: [], options: [], cost: null, told: [], agenda: null, from: null, proposal: null }
const side = { t: 'side', id: job.id, note: null, task: { id: job.id, kind: 'trabalho', title: job.title, state: 'pronto', question: '', text: '', back: '', task: null } }
const told = (n: number, from: string | null, text: string) => ({ n, text, at: at + n, sent: at + n, read: at + n, error: null, from })
const long = 'A importação grava um pedido por linha e só confere a chave depois de gravar, então duas linhas iguais passam. '.repeat(8)

test('ao abrir nada se anima; a resposta que chega depois aparece aos poucos, e a mensagem sai da caixa da ficha', async () => {
  const { page, main, close } = await launch({ motion: true, inspect: true })
  const emit = (...outs: unknown[]) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await emit({ t: 'task', task: job })
    await page.getByTestId('tarefa-trabalho:f1').locator('.cobre').click()
    // O núcleo não conhece este trabalho e diz isso: a resposta dele passa, e só então chega a do teste.
    await page.waitForTimeout(1000)
    const old = [told(1, null, 'e o webhook?'), told(2, 'a1', long)]
    // Onde cada voo começa, na horizontal.
    await page.evaluate(() => {
      const animate = Element.prototype.animate
      const starts: number[] = Object.assign(window, { starts: [] as number[] }).starts
      Element.prototype.animate = function (frames, timing) {
        const x = /translate\((-?[\d.e-]+)px/.exec(String((frames as Keyframe[])[0]?.transform ?? ''))
        const el = this as HTMLElement
        if (x && el.classList.contains('voo')) starts.push(el.parentElement!.getBoundingClientRect().left + parseFloat(el.style.left) + Number(x[1]))
        return animate.call(this, frames, timing)
      }
    })
    // A ficha chega antes da conversa dela: nem assim o que já se disse voa.
    await emit(side)
    await emit({ t: 'talk', id: job.id, items: old })
    const ficha = page.getByTestId('ficha')
    await expect(ficha.locator('.resposta')).toHaveCount(1)
    await expect(ficha.locator('.escreve')).toHaveCount(0)
    await page.waitForTimeout(700)
    expect(await page.evaluate(() => (window as unknown as { starts: number[] }).starts)).toEqual([])

    const button = (await page.getByLabel('Enviar sobre isto').boundingBox())!
    const mine = [...old, told(3, null, 'confere de novo')]
    await emit({ t: 'talk', id: job.id, items: mine })
    await expect.poll(() => page.evaluate(() => (window as unknown as { starts: number[] }).starts)).toHaveLength(1)
    const [start] = await page.evaluate(() => (window as unknown as { starts: number[] }).starts)
    expect(Math.abs(start - button.x)).toBeLessThan(4)

    await emit({ t: 'talk', id: job.id, items: [...mine, told(4, 'a2', long)] })
    const written = ficha.locator('.escreve')
    await expect(written).toHaveCount(1)
    expect((await written.innerText()).length).toBeLessThan(long.length)
    await expect(written).toHaveCount(0, { timeout: 10_000 })
    await expect(ficha.locator('.resposta').last()).toContainText(long.trim())

    // Com menos movimento, a que chega aparece inteira.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await emit({ t: 'talk', id: job.id, items: [...mine, told(4, 'a2', long), told(5, 'a3', long)] })
    await expect(ficha.locator('.resposta')).toHaveCount(3)
    await expect(ficha.locator('.escreve')).toHaveCount(0, { timeout: 500 })

    // Fechada e reaberta, o que já se leu volta inteiro.
    await page.keyboard.press('Escape')
    await expect(ficha).toHaveCount(0)
    await page.getByTestId('tarefa-trabalho:f1').locator('.cobre').click()
    await page.waitForTimeout(1000)
    await emit(side)
    await expect(ficha.locator('.resposta')).toHaveCount(3)
    await expect(ficha.locator('.escreve')).toHaveCount(0)
  } finally {
    await close()
  }
})
