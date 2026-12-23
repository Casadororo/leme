// O ditado no app desktop (headless e mudo): gravação com microfone sintético, cancelar com Esc
// liberando as tracks, transcrição preenchendo a caixa, envio automático (sem nunca confirmar
// cartões T2/T3), o fim da fala ao parar e persistência em `app.toml`.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { startRecording } from '../src/voice'
import { demoDir, killCore, launch, reads, removeDir, row, say } from './app'
import { installVoiceMocks } from './voice-mocks'

/** O botão da lateral, o painel curto, «Todas as configurações» e a seção Voz. */
async function openVoiceSettings(page: Page) {
  const dialog = page.getByTestId('configuracoes')
  if (!(await dialog.isVisible())) {
    const quick = page.getByTestId('painel-config')
    if (!(await quick.isVisible())) await page.getByRole('button', { name: 'Configurações', exact: true }).click()
    await quick.getByRole('button', { name: 'Todas as configurações' }).click()
  }
  await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
  await expect(dialog.getByRole('heading', { name: 'Voz' })).toBeVisible()
  return dialog
}

/** O rodapé de cada resposta que terminou, na conversa. */
const answers = (page: Page) => page.locator('.column').getByTestId('rodape')

const saved = (demo: string) => {
  const f = path.join(demo, 'config', 'app.toml')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
}

// Num quadro que chega antes de a caixa voltar à tela, pedir o cursor não faz nada.
test('depois de transcrever, o cursor volta à caixa por mais que ela demore a reaparecer', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.addInitScript(() => {
      window.requestAnimationFrame = (f) => (f(performance.now()), 0)
    })
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(page.getByLabel('mensagem')).toHaveValue('qual é o estado do PR do frete?')
    await expect(page.getByLabel('mensagem')).toBeFocused()
  } finally {
    await close()
  }
})

for (const where of ['na caixa principal', 'na caixa da ficha']) {
  test(`o ditado ${where}: quem foi editar um cartão durante a transcrição continua nele`, async () => {
    const { page, main, close } = await launch({ inspect: true })
    try {
      await page.addInitScript(installVoiceMocks)
      await page.reload()
      await expect(page.getByTestId('link')).toHaveText('ligado')
      let box = page.getByLabel('mensagem', { exact: true })
      if (where === 'na caixa da ficha') {
        await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
        await row(page, 'trabalho').first().locator('.cobre').click()
        box = page.getByTestId('ficha').getByLabel(/^perguntar sobre /)
      }
      await say(page, 'abre um card no quadro da loja para a dedup em lote')
      const card = page.locator('.cartao')
      await expect(card).toBeVisible()
      // A transcrição só volta quando o teste deixa.
      await main(`(() => {
        const w = require('electron').BrowserWindow.getAllWindows()[0].webContents, send = w.send.bind(w)
        w.send = (c, ...o) => (c === 'leme:out' && o[0].t === 'transcript' ? (global.chega = () => send(c, ...o)) : send(c, ...o))
      })()`)
      const dictate = async () => {
        await main('global.chega = null')
        await box.press('Control+Shift+M')
        await expect(page.getByTestId('gravando')).toBeVisible()
        await page.waitForTimeout(700)
        await page.getByTestId('transcrever').click()
        await expect.poll(() => main('!!global.chega')).toBe(true)
      }
      await dictate()
      await card.getByRole('button', { name: /^Editar/ }).click()
      const draft = card.getByLabel('texto da proposta')
      await draft.fill('')
      await page.keyboard.type('antes ')
      await main('global.chega()')
      await expect(box).toHaveValue('qual é o estado do PR do frete?')
      await page.keyboard.type('e depois')
      await expect(draft).toHaveValue('antes e depois')
      await expect(box).toHaveValue('qual é o estado do PR do frete?')
      await draft.press('Escape')
      // Quem só esperou tem o cursor de volta na caixa em que ditou.
      await box.fill('')
      await dictate()
      await main('global.chega()')
      await expect(box).toHaveValue('qual é o estado do PR do frete?')
      await expect(box).toBeFocused()
    } finally {
      await close()
    }
  })
}

test('microfone: gravar, cancelar com Esc soltando as tracks, e transcrever preenchendo a caixa', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    // Abre gravação pelo botão do microfone e cancela com Esc.
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('gravando')).toBeHidden()
    expect(await page.evaluate(() => (window as unknown as { __voice: { tracksStopped: number } }).__voice.tracksStopped)).toBeGreaterThanOrEqual(1)
    await expect(page.getByLabel('mensagem')).toHaveValue('')

    // Inicia pelo atalho Ctrl+Shift+M e transcreve: com stt_auto_send desligado (padrão), preenche
    // a caixa de mensagem para revisão e foca o cursor, sem enviar sozinho.
    await page.keyboard.press('Control+Shift+M')
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    // Enquanto transcreve, a caixa diz. O aviso some em instantes: anota-se ao aparecer.
    await page.evaluate(() =>
      new MutationObserver((_, o) => {
        const line = document.querySelector('[data-testid=transcrevendo]')
        if (!line) return
        document.body.dataset.transcrevendo = line.textContent ?? ''
        o.disconnect()
      }).observe(document.body, { childList: true, subtree: true }),
    )
    await page.getByTestId('transcrever').click()
    await expect(page.getByLabel('mensagem')).toHaveValue('qual é o estado do PR do frete?')
    await expect(page.locator('body')).toHaveAttribute('data-transcrevendo', 'Transcrevendo o que você disse')
    await expect(page.getByLabel('mensagem')).toBeFocused()
    await expect(page.locator('.mine')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o núcleo caiu com a gravação na mão: a caixa volta, com o que havia nela, e diz para gravar de novo', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('o que já estava aqui')
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    killCore(demo)
    await expect(page.getByTestId('link')).toHaveText('religando')
    await page.getByTestId('transcrever').click()
    await expect(page.getByTestId('link')).toHaveText('ligado', { timeout: 30_000 })
    await expect(page.getByTestId('transcrevendo')).toHaveCount(0)
    await expect(box).toBeVisible()
    await expect(box).toHaveValue('o que já estava aqui')
    await expect(page.getByTestId('erro-voz')).toHaveText('O leme religou e perdeu esta gravação: grave de novo.')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('envio automático após falar: a mensagem vai, também com um cartão esperando, e não o decide', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).click()
    await expect(voz.getByRole('switch', { name: 'Enviar automaticamente após falar' })).toBeChecked()
    await page.keyboard.press('Escape')

    // Sem cartão pendente: transcrever envia direto e recebe resposta do núcleo.
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(page.locator('.mine').last()).toHaveText('qual é o estado do PR do frete?')
    await expect(answers(page)).toHaveCount(1, { timeout: 30_000 })

    // Com um cartão T2 esperando aprovação, o que se fala vai como mensagem, e o cartão continua esperando.
    const box = page.getByLabel('mensagem')
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible({ timeout: 30_000 })

    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(answers(page)).toHaveCount(3, { timeout: 30_000 })
    await expect(box).toHaveValue('')
    await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible()
  } finally {
    await close()
  }
})

test('envio automático após falar: a fala que é uma tecla do cartão fica na caixa', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_TRANSCRIPT: 'x' } })
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).click()
    await page.keyboard.press('Escape')
    const box = page.getByLabel('mensagem')
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    const send = page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })
    await expect(send).toBeVisible({ timeout: 30_000 })
    // Passado o intervalo em que nenhuma tecla vale, só a regra da fala segura o cartão.
    await reads(page)
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(box).toHaveValue('x')
    await expect(send).toBeVisible()
    await expect(page.locator('.mine')).toHaveCount(1)
  } finally {
    await close()
  }
})

test('envio automático na conversa de um trabalho: a fala vai a ele, ainda que «A fundo» tenha ficado ligado', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).click()
    await page.keyboard.press('Escape')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    const ask = page.locator('.column [data-testid^="pergunta-"]')
    await expect(ask).toHaveCount(1, { timeout: 20_000 })
    await page.getByRole('button', { name: 'A fundo' }).click()
    await ask.getByRole('button', { name: 'Abrir' }).click()
    const sheet = page.getByTestId('ficha')
    // Com o cursor na caixa do trabalho, o atalho dita para ele.
    await sheet.getByLabel(/^perguntar sobre /).click()
    await page.keyboard.press('Control+Shift+M')
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(sheet.locator('.mine').last()).toHaveText('qual é o estado do PR do frete?')
    await expect(box).toHaveValue('')
    await expect(page.locator('[data-testid^="tarefa-pesquisa:"]')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('ditado sem fala, com o envio automático ligado: não envia nada e diz que não ouviu', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).click()
    await expect(voz.getByRole('switch', { name: 'Enviar automaticamente após falar' })).toBeChecked()
    await page.keyboard.press('Escape')

    await page.evaluate(() => ((window as unknown as { __voice: { mute?: boolean } }).__voice.mute = true))
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    const said = page.getByTestId('erro-voz')
    const box = page.getByLabel('mensagem')
    await expect(said).toHaveText('Não consegui ouvir você. Fale um pouco mais alto.')
    await expect(page.locator('.mine')).toHaveCount(0)
    await expect(box).toHaveValue('')
    // O aviso fica em cima da caixa, e sai ao gravar de novo, ao escrever ou no fechar.
    expect((await said.boundingBox())!.y).toBeLessThan((await box.boundingBox())!.y)
    await page.getByRole('button', { name: 'Gravar de novo' }).click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await expect(said).toHaveCount(0)
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(said).toBeVisible()
    // O cursor voltou à caixa: escreve sem clicar nela.
    await expect(box).toBeFocused()
    await page.keyboard.type('escrevo então')
    await expect(box).toHaveValue('escrevo então')
    await expect(said).toHaveCount(0)
  } finally {
    await close()
  }
})

// O som chega em blocos: o que ainda enche na hora de parar é o fim da fala. Sem abrir o app: o Web Audio é de mentira.
test('ao parar, espera o bloco com o fim da fala; um atrasado na fila não conta', async () => {
  const g = globalThis as unknown as Record<string, unknown>
  type Block = { playbackTime: number; inputBuffer: { getChannelData: () => Float32Array } }
  const proc = { onaudioprocess: null as ((e: Block) => void) | null, connect() {}, disconnect() {} }
  const node = { connect() {}, disconnect() {}, gain: { value: 0 } }
  let size = 0
  let stopped = false
  const had = Object.getOwnPropertyDescriptor(globalThis, 'navigator')!
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { mediaDevices: { getUserMedia: async () => ({ getTracks: () => [{ stop: () => (stopped = true) }] }) } } })
  g.AudioContext = class {
    currentTime = 1
    createMediaStreamSource = () => node
    createAnalyser = () => node
    createGain = () => node
    createScriptProcessor = (n: number) => ((size = n), proc)
    close = async () => {}
  }
  try {
    const rec = await startRecording(() => {})
    const block = (ends: number) => proc.onaudioprocess?.({ playbackTime: ends + size / 16_000, inputBuffer: { getChannelData: () => new Float32Array(size) } })
    let wav = ''
    const stopping = rec.stop().then((r) => (wav = r.wav_b64))
    block(0.9) // acabou antes de parar: estava na fila
    await new Promise((r) => setTimeout(r, 20))
    expect([wav, stopped]).toEqual(['', false])
    block(1.03)
    await stopping
    expect(size).toBe(2048)
    expect(Buffer.from(wav, 'base64').length).toBe(44 + 2 * 2 * size)
    expect(stopped).toBe(true)
  } finally {
    Object.defineProperty(globalThis, 'navigator', had)
    delete g.AudioContext
  }
})

test('Configurações › Voz persistem em app.toml ao reabrir', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const voz = await openVoiceSettings(first.page)
      await expect(voz.getByTestId('voz-estado')).toContainText('instalado')
      await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).click()
      await expect.poll(() => saved(demo)).toContain('stt_auto_send = true')
    } finally {
      await first.close()
    }

    const again = await launch({ demo })
    try {
      const voz = await openVoiceSettings(again.page)
      await expect(voz.getByRole('switch', { name: 'Enviar automaticamente após falar' })).toBeChecked()
    } finally {
      await again.close()
    }
  } finally {
    await removeDir(demo)
  }
})
