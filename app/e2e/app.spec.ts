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
    // E o pedido de fato é recusado, não só a consulta.
    const place = () => new Promise<number>((done) => navigator.geolocation.getCurrentPosition(() => done(0), (e) => done(e.code), { timeout: 5000 }))
    expect(await page.evaluate(place), 'localização: 1 é permissão negada').toBe(1)
    expect(await page.evaluate(() => Notification.requestPermission())).toBe('denied')
    expect(await page.evaluate(() => navigator.clipboard.readText().then(() => 'liberado', (e: Error) => e.name))).toBe('NotAllowedError')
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
  // O leme de verdade, numa casa vazia, sem rede e sem claude. No Windows, só no CI: fora do demo ele
  // registra o atalho do sistema, e este teste o tomaria de quem trabalha.
  test.skip(!process.env.LEME_APP || (process.platform === 'win32' && !process.env.CI), 'só no app empacotado')
  const demo = demoDir()
  const home = demoDir()
  const at = (name: string) => path.join(home, name)
  // No Windows, o Electron pede a pasta do perfil ao sistema, que a tira do USERPROFILE e falha se ela não existe.
  const roaming = at('AppData/Roaming')
  for (const d of [roaming, at('AppData/Local')]) fs.mkdirSync(d, { recursive: true })
  const env = {
    ...{ HOME: home, USERPROFILE: home, APPDATA: roaming, LOCALAPPDATA: at('AppData/Local') },
    ...{ XDG_CONFIG_HOME: at('config'), XDG_DATA_HOME: at('data'), XDG_CACHE_HOME: at('cache'), XDG_SESSION_TYPE: 'wayland' },
    ...{ LEME_CONFIG: at('leme-config'), LEME_DATA: at('leme-data'), LEME_CLAUDE: at('sem-claude'), LEME_GH: at('sem-gh'), CLAUDE_CONFIG_DIR: at('claude') },
  }
  try {
    const { close } = await launch({ demo, demoFlag: false, env, flags: ['--proxy-server=127.0.0.1:9'] })
    try {
      expect(fs.readdirSync(demo)).toEqual([])
      // O perfil também é o da casa temporária, e não o de quem trabalha.
      expect(fs.existsSync(path.join(process.platform === 'win32' ? roaming : at('config'), 'leme-app'))).toBe(true)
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

test('F11 põe o leme em tela cheia e tira', async () => {
  // No Windows, só no CI: a tela cheia pode trazer a janela escondida para a tela de quem trabalha.
  test.skip(process.platform === 'win32' && !process.env.CI, 'poderia abrir uma janela na tela')
  const { page, close } = await launch()
  try {
    const full = () => page.evaluate(() => document.fullscreenElement !== null)
    await page.keyboard.press('F11')
    await expect.poll(full).toBe(true)
    await page.keyboard.press('F11')
    await expect.poll(full).toBe(false)
  } finally {
    await close()
  }
})
