import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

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
    // A consulta diz o mesmo que o pedido.
    const query = (name: string) => page.evaluate((name) => navigator.permissions.query({ name: name as PermissionName }).then((p) => p.state), name)
    expect(await query('microphone')).toBe('granted')
    for (const name of ['camera', 'geolocation', 'notifications', 'clipboard-read']) expect(await query(name), name).toBe('denied')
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

test('o app instalado ignora o LEME_DEMO do ambiente: abre o leme de verdade, e a pasta fica intacta', async () => {
  // O leme de verdade, numa casa vazia, sem rede e sem claude. No Windows, só no CI: o Electron tira o
  // perfil do sistema, e não do ambiente, e este teste usaria o de quem trabalha.
  test.skip(!process.env.LEME_APP || (process.platform === 'win32' && !process.env.CI), 'só no app empacotado')
  const demo = demoDir()
  const home = demoDir()
  const at = (name: string) => path.join(home, name)
  const env = {
    ...{ HOME: home, USERPROFILE: home, APPDATA: at('roaming'), LOCALAPPDATA: at('local') },
    ...{ XDG_CONFIG_HOME: at('config'), XDG_DATA_HOME: at('data'), XDG_CACHE_HOME: at('cache'), XDG_SESSION_TYPE: 'wayland' },
    ...{ LEME_CONFIG: at('leme-config'), LEME_DATA: at('leme-data'), LEME_CLAUDE: at('sem-claude'), LEME_GH: at('sem-gh'), CLAUDE_CONFIG_DIR: at('claude') },
  }
  try {
    const { close } = await launch({ demo, demoFlag: false, env, flags: ['--proxy-server=127.0.0.1:9'] })
    try {
      expect(fs.readdirSync(demo)).toEqual([])
      await expect.poll(() => fs.existsSync(at('leme-data'))).toBe(true)
    } finally {
      await close()
    }
  } finally {
    for (const d of [demo, home]) fs.rmSync(d, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('Ctrl+R recarrega a própria página, e a conversa volta', async () => {
  const { page, close } = await launch()
  try {
    await page.evaluate(() => void document.body.setAttribute('data-antes', ''))
    await page.keyboard.press('Control+r')
    await expect(page.locator('body[data-antes]')).toHaveCount(0)
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.getByText(/^leme · frentes: /)).toBeVisible()
    expect(page.url()).toBe('leme://app/index.html')
  } finally {
    await close()
  }
})
