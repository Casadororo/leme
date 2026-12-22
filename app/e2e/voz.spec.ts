// Voz no app desktop (STT e TTS, headless e mudo): gravação com microfone sintético, cancelar com
// Esc liberando as tracks, transcrição preenchendo a caixa, envio automático (sem nunca confirmar
// cartões T2/T3), botão «Ouvir»/«Parar» na resposta (sistema e motor local), leitura automática só
// em respostas novas (nunca no histórico ao recarregar) e persistência em `app.toml`.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

/** Instala um microfone sintético (Web Audio) e um espião do `speechSynthesis` + Web Audio antes da
 * página carregar, sem tocar som nem depender de microfone físico. */
function installVoiceMocks() {
  const w = window as unknown as {
    __voice: {
      tracksStopped: number
      spoken: { text: string; rate: number; volume: number; lang: string }[]
      cancels: number
      localBuffersPlayed: number
      activeUtterance: SpeechSynthesisUtterance | null
      /** O microfone aberto e calado. */
      mute?: boolean
    }
  }
  w.__voice = { tracksStopped: 0, spoken: [], cancels: 0, localBuffersPlayed: 0, activeUtterance: null }

  // Microfone sintético: um oscilador ligado a `MediaStreamAudioDestinationNode`.
  const fakeGetUserMedia = async () => {
    const ctx = new AudioContext()
    const osc = ctx.createOscillator()
    osc.frequency.value = 320
    const gain = ctx.createGain()
    // Sílabas, como uma voz: um tom contínuo o núcleo trata como ruído.
    for (let i = 0; i < 200; i++) {
      gain.gain.setValueAtTime(w.__voice.mute ? 0 : 0.1, ctx.currentTime + i * 0.3)
      gain.gain.setValueAtTime(w.__voice.mute ? 0 : 0.25, ctx.currentTime + i * 0.3 + 0.06)
      gain.gain.setValueAtTime(0, ctx.currentTime + i * 0.3 + 0.2)
    }
    await ctx.resume()
    const dst = ctx.createMediaStreamDestination()
    osc.connect(gain).connect(dst)
    osc.start()
    const stream = dst.stream
    for (const track of stream.getTracks()) {
      const origStop = track.stop.bind(track)
      track.stop = () => {
        w.__voice.tracksStopped++
        try {
          osc.stop()
          void ctx.close()
        } catch {
          // já encerrado
        }
        origStop()
      }
    }
    return stream
  }
  Object.defineProperty(navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia: fakeGetUserMedia },
  })

  // Espião de `SpeechSynthesis` (no Chromium `window.speechSynthesis` não é reconfigurável:
  // interceptamos os métodos no protótipo/instância diretamente, como o espião de Web Audio em ajustes.spec.ts).
  const fakeVoices = [
    { name: 'Maria (pt-BR)', lang: 'pt-BR', localService: true, default: true, voiceURI: 'Maria' },
    { name: 'Alex (en-US)', lang: 'en-US', localService: true, default: false, voiceURI: 'Alex' },
    { name: 'Nuvem (pt-BR)', lang: 'pt-BR', localService: false, default: false, voiceURI: 'Nuvem' },
  ] as unknown as SpeechSynthesisVoice[]
  const proto = Object.getPrototypeOf(window.speechSynthesis) as SpeechSynthesis
  proto.getVoices = () => fakeVoices
  proto.speak = function (u: SpeechSynthesisUtterance) {
    w.__voice.spoken.push({ text: u.text, rate: u.rate, volume: u.volume, lang: u.lang })
    w.__voice.activeUtterance = u
  }
  proto.cancel = function () {
    w.__voice.cancels++
    w.__voice.activeUtterance = null
  }

  // Espião do `AudioBufferSourceNode.start` para comprovar reprodução do TTS local (`Out::Speech`).
  const origStart = AudioBufferSourceNode.prototype.start
  AudioBufferSourceNode.prototype.start = function (...args: Parameters<typeof origStart>) {
    w.__voice.localBuffersPlayed++
    return origStart.apply(this, args)
  }
}

async function openVoiceSettings(page: Page) {
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  if (!(await dialog.isVisible())) await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
  await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
  await expect(dialog.getByRole('heading', { name: 'Voz' })).toBeVisible()
  return dialog
}

const saved = (demo: string) => {
  const f = path.join(demo, 'config', 'app.toml')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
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
    // O giro da transcrição é o mesmo dos outros lugares. A barra some em instantes: anota-se ao aparecer.
    await page.evaluate(() =>
      new MutationObserver((_, o) => {
        const spin = document.querySelector('[data-testid=transcrevendo] .spin')
        if (!spin) return
        const css = getComputedStyle(spin)
        document.body.dataset.giro = `${css.animationName} ${css.animationDuration} ${css.animationTimingFunction}`
        o.disconnect()
      }).observe(document.body, { childList: true, subtree: true }),
    )
    await page.getByTestId('transcrever').click()
    await expect(page.getByLabel('mensagem')).toHaveValue('qual é o estado do PR do frete?')
    await expect(page.locator('body')).toHaveAttribute('data-giro', 'rot 1s steps(30)')
    await expect(page.getByLabel('mensagem')).toBeFocused()
    await expect(page.locator('.mine')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('envio automático após falar envia mensagem normal, mas nunca confirma cartão T2 pendente', async () => {
  const { page, close } = await launch()
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).check()
    await page.keyboard.press('Escape')

    // Sem cartão pendente: transcrever envia direto e recebe resposta do núcleo.
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(page.locator('.mine').last()).toHaveText('qual é o estado do PR do frete?')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })

    // Com um cartão T2 esperando aprovação: transcrever coloca o texto na caixa para revisão e NÃO
    // aprova nem envia automaticamente.
    const box = page.getByLabel('mensagem')
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible({ timeout: 30_000 })

    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(box).toHaveValue('qual é o estado do PR do frete?')
    await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible()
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
    await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).check()
    await page.keyboard.press('Escape')

    await page.evaluate(() => ((window as unknown as { __voice: { mute?: boolean } }).__voice.mute = true))
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(700)
    await page.getByTestId('transcrever').click()
    await expect(page.getByText('não ouvi fala no áudio')).toBeVisible()
    await expect(page.locator('.mine')).toHaveCount(0)
    await expect(page.getByLabel('mensagem')).toHaveValue('')
  } finally {
    await close()
  }
})

test('leitura das respostas: botão Ouvir/Parar (sistema e motor local) e leitura automática só em respostas novas', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.addInitScript(installVoiceMocks)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })

    // Botão «Ouvir» na resposta fala com markdown limpo e alterna para «Parar».
    const listen = page.getByTestId('ouvir').last()
    await expect(listen).toHaveText('Ouvir')
    await listen.click()
    await expect(listen).toHaveText('Parar')
    const spoken1 = await page.evaluate(() => (window as unknown as { __voice: { spoken: { text: string; lang: string }[] } }).__voice.spoken)
    expect(spoken1).toHaveLength(1)
    expect(spoken1[0].lang).toBe('pt-BR')
    expect(spoken1[0].text).not.toContain('**')
    expect(spoken1[0].text).not.toContain('```')

    // Clicar em «Parar» chama speechSynthesis.cancel() e volta para «Ouvir».
    await listen.click()
    await expect(listen).toHaveText('Ouvir')
    expect(await page.evaluate(() => (window as unknown as { __voice: { cancels: number } }).__voice.cancels)).toBeGreaterThanOrEqual(1)

    // Liga `tts_auto`: recarregar a página traz a resposta antiga de volta e NÃO pode lê-la.
    const voz = await openVoiceSettings(page)
    await voz.getByRole('switch', { name: 'Ler respostas automaticamente' }).check()
    await page.keyboard.press('Escape')
    await expect.poll(() => saved(demo)).toContain('tts_auto = true')

    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('.done')).toHaveCount(1)
    await page.waitForTimeout(400)
    expect(await page.evaluate(() => (window as unknown as { __voice: { spoken: unknown[] } }).__voice.spoken.length)).toBe(0)

    // Uma resposta nova depois de `live`: lê automaticamente!
    await box.fill('e a importação em lote?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 30_000 })
    await expect.poll(() => page.evaluate(() => (window as unknown as { __voice: { spoken: unknown[] } }).__voice.spoken.length)).toBe(1)

    // A leitura automática e o botão da resposta têm o mesmo id: o botão dela diz «Parar» e para.
    const tocando = page.getByTestId('ouvir').last()
    await expect(tocando).toHaveText('Parar')
    await tocando.click()
    await expect(tocando).toHaveText('Ouvir')
    expect(await page.evaluate(() => (window as unknown as { __voice: { spoken: unknown[] } }).__voice.spoken.length)).toBe(1)

    // Troca para motor local (`In::Speak` -> `Out::Speech` -> Web Audio): «Ouvir» toca o buffer WAV.
    const voz2 = await openVoiceSettings(page)
    await voz2.getByLabel('Motor de voz').selectOption('local')
    await page.keyboard.press('Escape')
    await page.getByTestId('ouvir').last().click()
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { __voice: { localBuffersPlayed: number } }).__voice.localBuffersPlayed))
      .toBeGreaterThanOrEqual(1)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('Configurações › Voz persistem todas as opções em app.toml ao reabrir', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const page = first.page
      await page.addInitScript(installVoiceMocks)
      await page.reload()
      await expect(page.getByTestId('link')).toHaveText('ligado')

      const voz = await openVoiceSettings(page)
      await expect(voz.getByTestId('voz-estado')).toContainText('Whisper base (demo)')
      // A lista do sistema não oferece a voz que manda o texto para fora.
      await expect(voz.getByLabel('Voz', { exact: true }).locator('option')).toHaveText(['Automática (pt-BR)', 'Maria (pt-BR) (pt-BR)', 'Alex (en-US) (en-US)'])
      await voz.getByRole('switch', { name: 'Ler respostas automaticamente' }).check()
      await voz.getByLabel('Motor de voz').selectOption('local')
      await voz.getByLabel('Voz', { exact: true }).selectOption('2')
      await voz.getByLabel('Velocidade da voz').focus()
      await page.keyboard.press('ArrowRight')
      await page.keyboard.press('ArrowRight')
      await voz.getByLabel('Volume da voz').focus()
      await page.keyboard.press('ArrowLeft')
      await page.keyboard.press('ArrowLeft')
      await voz.getByLabel('Idioma da transcrição').selectOption('en')
      await voz.getByRole('switch', { name: 'Enviar automaticamente após falar' }).check()

      await expect.poll(() => saved(demo)).toContain('stt_auto_send = true')
      const toml = saved(demo)
      for (const line of ['tts_auto = true', 'tts_engine = "local"', 'tts_voice = "2"', 'stt_lang = "en"', 'stt_auto_send = true']) {
        expect(toml).toContain(line)
      }
    } finally {
      await first.close()
    }

    const again = await launch({ demo })
    try {
      const page = again.page
      await page.addInitScript(installVoiceMocks)
      await page.reload()
      await expect(page.getByTestId('link')).toHaveText('ligado')

      const voz = await openVoiceSettings(page)
      await expect(voz.getByRole('switch', { name: 'Ler respostas automaticamente' })).toBeChecked()
      await expect(voz.getByLabel('Motor de voz')).toHaveValue('local')
      await expect(voz.getByLabel('Voz', { exact: true })).toHaveValue('2')
      await expect(voz.getByLabel('Velocidade da voz')).toHaveValue('1.1')
      await expect(voz.getByLabel('Volume da voz')).toHaveValue('0.9')
      await expect(voz.getByLabel('Idioma da transcrição')).toHaveValue('en')
      await expect(voz.getByRole('switch', { name: 'Enviar automaticamente após falar' })).toBeChecked()
    } finally {
      await again.close()
    }
  } finally {
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})
