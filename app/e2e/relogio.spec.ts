// O sinal de vida de um trabalho: o relógio conta o que já passou desde o último pedido, a linha diz o que ele faz e o
// som só toca com algo na tela. Sem tela nem som de verdade.
import { expect, test } from '@playwright/test'
import { launch, row, sender } from './app'

/** Um trabalho sintético, pedido há `min` minutos. */
const job = (i: number, min: number, more: Record<string, unknown> = {}) => ({
  t: 'task',
  task: { id: `trabalho:${i}`, kind: 'trabalho', title: `trabalho ${i}`, ws: 'geral', state: 'rodando', place: 'loja', started_at: Date.now() - min * 60_000, ended_at: null, done_at: null, since: '', asked_at: null, waiting: false, progress: 'lendo arquivos', summary: null, detail: [], text: null, open: `/abrir trabalho:${i}`, link: null, stop: null, plan: [], wanted: [], sources: [], files: [], prs: [], options: [], cost: null, told: [], agenda: null, from: null, proposal: null, ...more },
})

test('o relógio enche com o tempo desde o pedido, uma volta a cada 15 min, e não estima quanto falta', async () => {
  const { page, main, close } = await launch({ inspect: true, motion: true })
  try {
    const emit = sender(main)
    const done = (state: string) => ({ label: state, state, detail: null })
    const ago = (min: number) => Date.now() - min * 60_000
    await emit(
      { t: 'clear' },
      // O plano quase pronto não enche nada: o que conta é o tempo.
      job(1, 0, { plan: [done('feito'), done('feito'), done('agora')] }),
      job(2, 7),
      job(3, 22),
      job(4, 35),
      job(5, 60),
      // Começado há muito e pedido há pouco: conta do pedido.
      job(6, 300, { asked_at: ago(12), waiting: true, progress: 'esperando algo terminar' }),
    )
    const clock = (i: number) => page.getByTestId('lateral').getByTestId(`tarefa-trabalho:${i}`).getByTestId('relogio')
    for (const [i, lap, full] of [[1, '0', 0], [2, '0', 7 / 15], [3, '1', 7 / 15], [4, '2', 5 / 15], [5, '2', 1], [6, '0', 12 / 15]] as const) {
      await expect(clock(i)).toHaveAttribute('data-volta', lap)
      expect(Math.abs(Number(await clock(i).getAttribute('data-cheio')) - full)).toBeLessThan(0.03)
    }
    // Andando, o brilho gira, só com `transform`; esperando algo de fora, ele para e a borda fica tracejada.
    await expect(clock(2).locator('.brilho')).toHaveCSS('animation-name', 'gira')
    await expect(clock(6).locator('.brilho')).toHaveCount(0)
    await expect(clock(6).locator('.aro')).toHaveCSS('stroke-dasharray', '2.6px, 2.4px')
    await expect(row(page, 'trabalho').filter({ hasText: 'trabalho 6' }).locator('.cobre')).toHaveAttribute('title', /há 12 min neste pedido/)
    // Terminado, o que se diz é quanto a tarefa levou, e não a resposta à última mensagem.
    await emit(job(7, 40, { state: 'pronto', asked_at: ago(0), ended_at: Date.now(), done_at: Date.now(), progress: null }))
    await row(page, 'trabalho').filter({ hasText: 'trabalho 7' }).locator('.cobre').click()
    await expect(page.getByTestId('ficha').locator('header p')).toContainText('levou 40 min')
    // O clique em cima do relógio é da linha.
    const box = (await clock(2).boundingBox())!
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await expect(page.getByTestId('ficha').locator('header')).toContainText('trabalho 2')
    // Com o movimento reduzido, fica a cor e o enchimento.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect(clock(2).locator('.brilho')).toBeHidden()
    await expect(clock(3)).toHaveAttribute('data-volta', '1')
  } finally {
    await close()
  }
})

test('o som só toca quando algo novo aparece na tela', async () => {
  const { page, main, close } = await launch({ inspect: true })
  try {
    const emit = sender(main)
    await page.evaluate(() => {
      const w = window as unknown as { tones: number }
      w.tones = 0
      const start = OscillatorNode.prototype.start
      OscillatorNode.prototype.start = function (...a: Parameters<typeof start>) {
        w.tones++
        return start.apply(this, a)
      }
    })
    const tones = () => page.evaluate(() => (window as unknown as { tones: number }).tones)
    const done = (ws: string) => ({ t: 'done', ws, tools: [], line: '', work: '', secs: 1, cost: 0, deep: [], memory: [], interrupted: false, contaminated: false, error: null })
    const text = (ws: string) => ({ t: 'text', ws, text: 'Não voltou.', brief: false })
    await emit({ t: 'clear' }, job(1, 1))
    // Um turno que não pôs nada na conversa, e a resposta de uma ficha fechada: nada apareceu, nada toca.
    await emit(done('geral'), text('trabalho:1'), done('trabalho:1'))
    await page.waitForTimeout(500)
    expect(await tones()).toBe(0)
    await emit(text('geral'), done('geral'))
    await expect.poll(tones).toBeGreaterThan(0)
  } finally {
    await close()
  }
})
