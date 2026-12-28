import { expect, test } from '@playwright/test'
import { demoDir, launch, removeDir } from './app'

/** O que obriga o Chromium a refazer a tela a cada quadro quando se anima. */
const LAYOUT = /^(width|height|min|max|grid|flex|top|left|right|bottom|inset|margin|padding|font|line-?height|border.*width)/i

test('abrir e fechar a barra, uma dobra e um painel não anima nada que refaça a tela', async () => {
  const demo = demoDir()
  const { page, main, close } = await launch({ demo, motion: true, inspect: true })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // Uma resposta com passos: o rodapé dela tem o que dobrar.
    await main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify([
      { t: 'mine', text: 'confere a importação', id: 'a0000000-0000-4000-8000-000000000001', images: [], ws: '' },
      { t: 'text', ws: 'geral', text: 'Conferi.', brief: false },
      { t: 'done', ws: 'geral', tools: ['leu o arquivo da importação'], line: '', work: 'leu 1 arquivo', secs: 1, cost: 0, deep: [], memory: [], interrupted: false, contaminated: false, error: null },
    ])}) w.send('leme:out', o) })()`)
    await expect(page.getByTestId('rodape').last()).toBeVisible()
    // Cada quadro olha o que se anima, do CSS e do `Mover`.
    await page.evaluate(() => {
      const w = window as unknown as { animated: Set<string> }
      w.animated = new Set()
      const look = () => {
        for (const a of document.getAnimations()) {
          const { transitionProperty: p } = a as CSSTransition
          for (const k of p ? [p] : (a.effect as KeyframeEffect).getKeyframes().flatMap((f) => Object.keys(f))) w.animated.add(k)
        }
        requestAnimationFrame(look)
      }
      look()
    })
    const fold = page.getByTestId('rodape').last().getByRole('button').first()
    for (const act of [() => page.keyboard.press('Control+b'), () => page.keyboard.press('Control+b'), () => fold.click(), () => fold.click(), () => page.keyboard.press('Control+m'), () => page.keyboard.press('Escape')]) {
      await act()
      await page.waitForTimeout(500)
    }
    const animated = await page.evaluate(() => [...(window as unknown as { animated: Set<string> }).animated])
    expect(animated).toContain('transform')
    expect(animated.filter((k) => LAYOUT.test(k))).toEqual([])

    // Uma mensagem que chega no meio do deslize não faz a caixa dar um salto.
    // Nesta largura a caixa vai de carona na folha: sem animação própria, é onde o caminho se somava duas vezes.
    await page.setViewportSize({ width: 1050, height: 800 })
    await page.waitForTimeout(500)
    const left = () => page.evaluate(() => document.querySelector('[data-m="pe"]')!.getBoundingClientRect().left)
    const before = await left()
    await page.evaluate(() => {
      const w = window as unknown as { seen: number[] }
      w.seen = []
      const look = () => {
        w.seen.push(document.querySelector('[data-m="pe"]')!.getBoundingClientRect().left)
        if (w.seen.length < 60) requestAnimationFrame(look)
      }
      look()
    })
    await page.keyboard.press('Control+b')
    await page.waitForTimeout(60)
    await main(`require('electron').BrowserWindow.getAllWindows()[0].webContents.send('leme:out', { t: 'mine', text: 'e o webhook?', id: 'a0000000-0000-4000-8000-000000000002', images: [], ws: '' })`)
    await page.waitForTimeout(1000)
    const [seen, after] = [await page.evaluate(() => (window as unknown as { seen: number[] }).seen), await left()]
    expect(Math.abs(after - before)).toBeGreaterThan(20)
    // Sempre em frente: nenhum quadro volta para trás.
    const sign = Math.sign(after - before)
    expect(Math.max(...seen.slice(1).map((x, i) => (seen[i] - x) * sign))).toBeLessThan(2)
  } finally {
    await close()
    await removeDir(demo)
  }
})
