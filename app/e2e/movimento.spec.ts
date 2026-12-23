// O movimento: uma peça que muda de lugar vai da casa antiga à nova, em vez de sumir de uma e aparecer na outra. O que se
// move se conta pelas animações que a tela cria, com a identidade da peça (`data-m`).
import { expect, test, type Page } from '@playwright/test'
import { is, launch, row, say } from './app'

type Move = { m: string; way: 'voa' | 'anda' | 'aparece'; dx: number; dy: number; ms: number }

/** Guarda cada animação das peças, do momento em que se liga em diante. */
const watch = (page: Page) =>
  page.evaluate(() => {
    const seen: unknown[] = Object.assign(window, { moves: [] as unknown[] }).moves
    const animate = Element.prototype.animate
    // Quem voa é um retrato da peça; a de verdade, escondida até ele pousar, diz logo depois de quem ele é.
    let flight: object | null = null
    Element.prototype.animate = function (frames, timing) {
      const el = this as HTMLElement
      const [, x, y] = /translate\((-?[\d.e-]+)px, ?(-?[\d.e-]+)px\)/.exec(String((frames as Keyframe[])[0]?.transform ?? '')) ?? []
      const way = { dx: Number(x), dy: Number(y), ms: Number((timing as KeyframeAnimationOptions).duration) }
      if (el.classList.contains('voo') && x) flight = { way: 'voa', ...way }
      else if (el.dataset.m) {
        seen.push({ m: el.dataset.m, ...(flight ?? { way: x ? 'anda' : 'aparece', ...way }) })
        flight = null
      }
      return animate.call(this, frames, timing)
    }
  })
const moves = (page: Page, m: RegExp, way: Move['way']) => page.evaluate(() => (window as unknown as { moves: Move[] }).moves).then((all) => all.filter((x) => m.test(x.m) && x.way === way))

test('a mensagem sai da caixa, o trabalho nasce dela e vai à barra, o resultado volta à conversa, e nada fica para trás', async () => {
  const { page, close } = await launch({ motion: true })
  try {
    await watch(page)
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    // A mensagem voa de onde foi escrita, embaixo, até o lugar dela.
    await expect.poll(async () => (await moves(page, /^(?!v:|l:)/, 'voa')).length).toBeGreaterThan(0)
    const [sent] = await moves(page, /^(?!v:|l:)/, 'voa')
    expect(sent.dy).toBeGreaterThan(200)
    expect(sent.ms).toBeLessThanOrEqual(460)
    // A linha do trabalho sai da mensagem que o pediu, à direita, e pousa na barra.
    await expect.poll(async () => (await moves(page, /^l:trabalho:/, 'voa')).length).toBe(1)
    const [born] = await moves(page, /^l:trabalho:/, 'voa')
    expect(born.dx).toBeGreaterThan(200)
    expect(born.ms).toBe(460)
    // O rodapé da resposta entra quando ela acaba de aparecer.
    await expect(page.getByTestId('rodape')).toHaveClass(/entra/)
    await is(row(page, 'trabalho'), 'pronto', 40_000)
    // O resultado sai da linha dele na barra, à esquerda.
    await expect.poll(async () => (await moves(page, /^t:trabalho:/, 'voa')).length).toBe(1)
    const [done] = await moves(page, /^t:trabalho:/, 'voa')
    expect(done.dx).toBeLessThan(-200)
    // Parada, a tela não guarda retrato nenhum, e toda peça está inteira.
    await expect(page.locator('.voo')).toHaveCount(0)
    await expect.poll(() => page.locator('[data-m]').evaluateAll((els) => els.filter((el) => getComputedStyle(el).opacity !== '1' && !el.matches(':disabled')).map((el) => el.dataset.m))).toEqual([])
  } finally {
    await close()
  }
})

test('com o movimento reduzido, e ao reabrir a conversa, nada voa', async () => {
  const { page, close } = await launch()
  try {
    await watch(page)
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.getByTestId('rodape')).toHaveCount(1)
    expect(await page.evaluate(() => (window as unknown as { moves: unknown[] }).moves)).toEqual([])
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.addInitScript(() => {
      const animate = Element.prototype.animate
      Object.assign(window, { moves: [] })
      Element.prototype.animate = function (...args) {
        if ((this as HTMLElement).dataset.m) (window as unknown as { moves: unknown[] }).moves.push((this as HTMLElement).dataset.m)
        return animate.apply(this, args)
      }
    })
    await page.reload()
    await expect(page.getByTestId('rodape')).toHaveCount(1)
    await expect(page.getByTestId('rodape')).not.toHaveClass(/entra/)
    expect(await page.evaluate(() => (window as unknown as { moves: unknown[] }).moves)).toEqual([])
  } finally {
    await close()
  }
})
