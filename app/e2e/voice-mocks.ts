// O microfone e a voz de mentira dos testes de voz: nada de som nem de aparelho físico.

/** Instala um microfone sintético (Web Audio) e um espião do `speechSynthesis` + Web Audio antes da
 * página carregar, sem tocar som nem depender de microfone físico. */
export function installVoiceMocks() {
  const w = window as unknown as {
    __voice: {
      tracksStopped: number
      /** Quantas vezes o microfone do sistema foi aberto. */
      opened: number
      spoken: { text: string; rate: number; volume: number; lang: string }[]
      cancels: number
      localBuffersPlayed: number
      activeUtterance: SpeechSynthesisUtterance | null
      /** O microfone aberto e calado. */
      mute?: boolean
    }
  }
  w.__voice = { tracksStopped: 0, opened: 0, spoken: [], cancels: 0, localBuffersPlayed: 0, activeUtterance: null }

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
