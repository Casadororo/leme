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

test('das câmeras e dos microfones, a janela só recebe o microfone', async () => {
  const { page, close } = await launch({ flags: ['--use-fake-device-for-media-stream'] })
  try {
    const ask = (want: MediaStreamConstraints) => page.evaluate((want) => navigator.mediaDevices.getUserMedia(want).then(() => 'liberado', (e: Error) => e.name), want)
    expect(await ask({ audio: true })).toBe('liberado')
    expect(await ask({ video: true })).toBe('NotAllowedError')
    expect(await ask({ audio: true, video: true })).toBe('NotAllowedError')
  } finally {
    await close()
  }
})

test('o app instalado ignora o endereço de desenvolvimento do ambiente', async () => {
  test.skip(!process.env.LEME_APP, 'só no app empacotado: em desenvolvimento, a interface vem dele')
  const { page, close } = await launch({ env: { VITE_DEV_URL: 'data:text/html,outra página' } })
  try {
    await expect(page.getByText(/^leme · frentes: /)).toBeVisible()
  } finally {
    await close()
  }
})
