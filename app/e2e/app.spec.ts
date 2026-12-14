import { expect, test } from '@playwright/test'
import { launch } from './app'

test('abre, sobe o núcleo e liga a ele', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.getByText(/^leme · frentes: /)).toBeVisible()
  } finally {
    await close()
  }
})
