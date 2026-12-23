// O ditado do app desktop (0 pacotes npm extras, .claude/rules/dependencias.md): captura do microfone pela
// Web Audio API -> WAV 16 kHz mono 16-bit -> `In::Transcribe`.

/** A taxa em que se grava. */
const RATE = 16_000

/** Amostras por bloco (128 ms): um bloco menor se perde quando a tela trava por um instante. */
const BLOCK = 2048

/** Limite de gravação no cliente (~8 min a 16 kHz mono 16-bit ≈ 15 MB). */
export const MAX_RECORD_SECS = 480

/** Converte bytes em base64 sem estourar a pilha em gravações longas. */
export function toBase64(bytes: Uint8Array): string {
  let bin = ''
  const step = 0x8000
  for (let i = 0; i < bytes.length; i += step) {
    bin += String.fromCharCode(...bytes.subarray(i, i + step))
  }
  return btoa(bin)
}

/** Junta o que se gravou (mono, a 16 kHz) num WAV PCM 16-bit. */
export function encodeWav16k(chunks: Float32Array[]): Uint8Array {
  let pcm = new Float32Array(chunks.reduce((n, c) => n + c.length, 0))
  let off = 0
  for (const c of chunks) {
    pcm.set(c, off)
    off += c.length
  }
  // Garante pelo menos 4 amostras para WAV válido mesmo em gravações instantâneas nos testes.
  if (pcm.length < 4) pcm = new Float32Array(4)
  const dataBytes = pcm.length * 2
  const buf = new ArrayBuffer(44 + dataBytes)
  const v = new DataView(buf)
  const str = (at: number, s: string) => {
    for (let i = 0; i < s.length; i++) v.setUint8(at + i, s.charCodeAt(i))
  }
  str(0, 'RIFF')
  v.setUint32(4, 36 + dataBytes, true)
  str(8, 'WAVE')
  str(12, 'fmt ')
  v.setUint32(16, 16, true)
  v.setUint16(20, 1, true) // PCM
  v.setUint16(22, 1, true) // mono
  v.setUint32(24, RATE, true)
  v.setUint32(28, RATE * 2, true)
  v.setUint16(32, 2, true)
  v.setUint16(34, 16, true)
  str(36, 'data')
  v.setUint32(40, dataBytes, true)
  let p = 44
  for (let i = 0; i < pcm.length; i++) {
    const clamped = Math.max(-1, Math.min(1, pcm[i]))
    v.setInt16(p, Math.round(clamped * 32767), true)
    p += 2
  }
  return new Uint8Array(buf)
}

export type Recording = {
  /** Encerra a gravação, solta o microfone e devolve o WAV em base64. */
  stop(): Promise<{ wav_b64: string; durationMs: number }>
  /** Cancela a gravação e solta o microfone na hora, descartando o áudio. */
  cancel(): void
}

/** Abre o microfone pela Web Audio API e grava PCM mono em memória, medindo o nível (0..1) a cada
 * bloco. Ao parar ou cancelar, encerra todas as tracks do microfone imediatamente. */
export async function startRecording(onLevel: (level: number) => void): Promise<Recording> {
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error('este ambiente não oferece acesso ao microfone')
  }
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
  // A 16 kHz, a taxa do motor: quem converte o som do aparelho é o Chromium, sem deixar chiado na faixa da voz.
  const ctx = new AudioContext({ sampleRate: RATE })
  if (ctx.state === 'suspended') await ctx.resume()
  const source = ctx.createMediaStreamSource(stream)
  const analyser = ctx.createAnalyser()
  analyser.fftSize = 512
  // ScriptProcessor funciona em qualquer Electron sob CSP estrita sem worker externo.
  const proc = ctx.createScriptProcessor(BLOCK, 1, 1)
  const silent = ctx.createGain()
  silent.gain.value = 0

  const chunks: Float32Array[] = []
  const startedAt = Date.now()
  let closed = false
  // Parando: a hora em que se parou e quem avisar quando o bloco com o fim da fala chegar.
  let last: { at: number; done: () => void } | null = null

  proc.onaudioprocess = (e) => {
    if (closed) return
    const data = e.inputBuffer.getChannelData(0)
    const copy = new Float32Array(data.length)
    copy.set(data)
    chunks.push(copy)
    let sum = 0
    for (let i = 0; i < data.length; i++) sum += data[i] * data[i]
    const rms = Math.sqrt(sum / Math.max(1, data.length))
    onLevel(Math.min(1, rms * 4))
    // `playbackTime` é o fim do que o bloco gravou mais um bloco: um atrasado na fila não conta.
    if (last && e.playbackTime - BLOCK / RATE >= last.at) last.done()
  }

  source.connect(analyser)
  analyser.connect(proc)
  proc.connect(silent)
  silent.connect(ctx.destination)

  const cleanup = () => {
    if (closed) return
    closed = true
    proc.onaudioprocess = null
    try {
      source.disconnect()
      analyser.disconnect()
      proc.disconnect()
      silent.disconnect()
    } catch {
      // nós já soltos
    }
    for (const track of stream.getTracks()) track.stop()
    void ctx.close()
  }

  return {
    async stop() {
      const durationMs = Date.now() - startedAt
      // O bloco em que se parou ainda está enchendo. Se o som parou de chegar, não se espera para sempre.
      await new Promise<void>((done) => {
        last = { at: ctx.currentTime, done }
        setTimeout(done, 1000)
      })
      cleanup()
      const wav = encodeWav16k(chunks)
      return { wav_b64: toBase64(wav), durationMs }
    },
    cancel() {
      chunks.length = 0
      cleanup()
    },
  }
}
