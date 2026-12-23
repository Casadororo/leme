// O microfone de mentira dos testes de voz: nada de som nem de aparelho físico.

/** Instala um microfone sintético (Web Audio) antes da página carregar, sem tocar som nem depender
 * de microfone físico. */
export function installVoiceMocks() {
  const w = window as unknown as {
    __voice: {
      tracksStopped: number
      /** Quantas vezes o microfone do sistema foi aberto. */
      opened: number
      /** O microfone aberto e calado. */
      mute?: boolean
    }
  }
  w.__voice = { tracksStopped: 0, opened: 0 }

  // Microfone sintético: um oscilador ligado a `MediaStreamAudioDestinationNode`.
  const fakeGetUserMedia = async () => {
    w.__voice.opened++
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
}
