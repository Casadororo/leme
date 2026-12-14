// `LEME_PICTURES=<pasta> npm --prefix app run pictures`: um PNG por tela do app de verdade, headless,
// com o núcleo do demo e escala 2 (.claude/rules/prints.md). Sem LEME_PICTURES, não roda.
import { expect, test } from '@playwright/test'
import path from 'node:path'
import { launch } from './app'

const dir = process.env.LEME_PICTURES

test.skip(!dir, 'LEME_PICTURES sem valor')

test('a janela ligada ao núcleo', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByText(/^leme · frentes: /)).toBeVisible()
    await page.screenshot({ path: path.join(dir!, 'app.png') })
  } finally {
    await close()
  }
})
