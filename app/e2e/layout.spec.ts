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
  } finally {
    await close()
    await removeDir(demo)
  }
})
