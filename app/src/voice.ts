// Entrada e saída de voz do app desktop (0 pacotes npm extras, .claude/rules/dependencias.md):
// - Captura de microfone pela Web Audio API -> WAV 16 kHz mono 16-bit -> `In::Transcribe`.
// - Leitura das respostas (TTS): imediata pelo sistema (`window.speechSynthesis`, 0 MB) ou pelo
//   motor neural offline do núcleo (`In::Speak` / `Out::Speech` -> Web Audio).
// - Limpeza de markdown (`plainForSpeech`) para a fala soar natural em português.
import { replyId } from './chat'
import type { Out } from './protocol/Out'
import type { Settings } from './protocol/Settings'
import type { Voice } from './protocol/Voice'

type Of<T extends Out['t']> = Extract<Out, { t: T }>

/** Limite de gravação no cliente (~8 min a 16 kHz mono 16-bit ≈ 15 MB). */
export const MAX_RECORD_SECS = 480

/** Transforma a resposta em markdown do leme num texto limpo para leitura em voz alta em português:
 * resume blocos de código, mantém só o texto visível de links, tira marcas de formatação e URLs longas. */
export function plainForSpeech(md: string): string {
  return md
    .replace(/```[\s\S]*?```/g, ' bloco de código. ')
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/https?:\/\/\S+/g, 'link')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^>\s?/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/^\s*\d+\.\s+/gm, '')
    .replace(/^\s*\|?[\s:-]+\|[\s|:-]*$/gm, ' ')
    .replace(/\|/g, ', ')
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/__([^_]+)__/g, '$1')
    .replace(/~~([^~]+)~~/g, '$1')
    .replace(/(^|\s)\*([^*]+)\*(?=\s|[.,;:!?]|$)/g, '$1$2')
    .replace(/<[^>]+>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Converte bytes em base64 sem estourar a pilha em gravações longas. */
export function toBase64(bytes: Uint8Array): string {
  let bin = ''
  const step = 0x8000
  for (let i = 0; i < bytes.length; i += step) {
    bin += String.fromCharCode(...bytes.subarray(i, i + step))
  }
  return btoa(bin)
}

/** Converte base64 em ArrayBuffer. */
export function fromBase64(b64: string): ArrayBuffer {
  const bin = atob(b64)
  const out = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out.buffer
}

/** Reamostra PCM mono `Float32Array` para 16 kHz e gera um WAV PCM 16-bit válido. */
export function encodeWav16k(chunks: Float32Array[], inputRate: number): Uint8Array {
  let total = 0
  for (const c of chunks) total += c.length
  const joined = new Float32Array(total)
  let off = 0
  for (const c of chunks) {
    joined.set(c, off)
    off += c.length
  }
  const targetRate = 16_000
  let pcm: Float32Array
  if (inputRate === targetRate || joined.length === 0) {
    pcm = joined
  } else {
    const ratio = inputRate / targetRate
    const outLen = Math.max(1, Math.round(joined.length / ratio))
    pcm = new Float32Array(outLen)
    for (let i = 0; i < outLen; i++) {
      const pos = i * ratio
      const idx = Math.floor(pos)
      const frac = pos - idx
      const a = joined[idx] ?? 0
      const b = joined[idx + 1] ?? a
      pcm[i] = a + (b - a) * frac
    }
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
  v.setUint32(24, targetRate, true)
  v.setUint32(28, targetRate * 2, true)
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
  const ctx = new AudioContext()
  if (ctx.state === 'suspended') await ctx.resume()
  const source = ctx.createMediaStreamSource(stream)
  const analyser = ctx.createAnalyser()
  analyser.fftSize = 512
  // ScriptProcessor funciona em qualquer Electron sob CSP estrita sem worker externo.
  const proc = ctx.createScriptProcessor(4096, 1, 1)
  const silent = ctx.createGain()
  silent.gain.value = 0

  const chunks: Float32Array[] = []
  const startedAt = Date.now()
  let closed = false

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
      const rate = ctx.sampleRate || 16_000
      const durationMs = Date.now() - startedAt
      cleanup()
      const wav = encodeWav16k(chunks, rate)
      return { wav_b64: toBase64(wav), durationMs }
    },
    cancel() {
      chunks.length = 0
      cleanup()
    },
  }
}

/** Escolhe a voz do sistema: a pedida pelo nome ou uma em `pt-BR`/`pt`, sempre **local**. Uma voz
 * `localService === false` manda o texto para um servidor de fora, e o leme não faz isso sem avisar:
 * sem voz local, devolve `null`. */
export function pickSystemVoice(voices: SpeechSynthesisVoice[], wanted: string): SpeechSynthesisVoice | null {
  const local = voices.filter((v) => v.localService)
  if (wanted) {
    const exact = local.find((v) => v.name === wanted)
    if (exact) return exact
  }
  const lang = (v: SpeechSynthesisVoice) => v.lang.toLowerCase()
  return local.find((v) => lang(v).startsWith('pt-br')) ?? local.find((v) => lang(v).startsWith('pt')) ?? null
}

/** Observa as vozes do sistema (`speechSynthesis.getVoices()`), inclusive quando chegam de forma
 * assíncrona via `voiceschanged`. */
export function observeSystemVoices(onChange: (voices: SpeechSynthesisVoice[]) => void): () => void {
  const synth = typeof window !== 'undefined' ? window.speechSynthesis : undefined
  if (!synth) {
    onChange([])
    return () => {}
  }
  const update = () => onChange(synth.getVoices())
  update()
  synth.addEventListener?.('voiceschanged', update)
  return () => synth.removeEventListener?.('voiceschanged', update)
}

export const SAMPLE_TEXT = 'Olá, o leme está pronto para ler as respostas em voz alta.'

/** Quanto se espera o Chromium carregar a lista de vozes antes de desistir. */
const VOICES_WAIT_MS = 2000

/** Controla a leitura em voz alta (sistema ou motor local do núcleo), garantindo que só uma fala
 * toque por vez e que `stop()` cale imediatamente. O motor local manda o áudio em trechos, que tocam
 * um depois do outro; `sendHush` avisa o núcleo para desistir dos que faltam. */
export function createSpeaker(
  sendSpeak: (req: number, text: string, voice: string, rate: number) => void,
  onChange: (speakingId: string | null, error: string | null) => void,
  sendHush: () => void,
) {
  let activeId: string | null = null
  let pendingVolume = 1.0
  let playCtx: AudioContext | null = null
  let playSource: AudioBufferSourceNode | null = null
  let seq = 0
  // O pedido de leitura ao núcleo que vale: o áudio de outro (mais velho) é ignorado. Começa num
  // número qualquer: recomeçando em 0, um áudio pedido antes de a janela recarregar passaria.
  let req = Math.floor(Math.random() * 1e9)
  let queue: AudioBuffer[] = []
  let decoding: Promise<void> = Promise.resolve()
  /** O núcleo ainda sintetiza o pedido atual. */
  let synthesizing = false
  /** O último trecho do pedido atual já está na fila (ou tocou). */
  let complete = false

  const stopAudio = () => {
    try {
      window.speechSynthesis?.cancel()
    } catch {
      // sem speechSynthesis
    }
    queue = []
    if (playSource) {
      try {
        playSource.onended = null
        playSource.stop()
        playSource.disconnect()
      } catch {
        // já parou
      }
      playSource = null
    }
  }

  const hush = () => {
    if (synthesizing) sendHush()
    synthesizing = false
  }

  const finish = (error: string | null) => {
    activeId = null
    onChange(null, error)
  }

  const fail = (error: string) => {
    seq++
    hush()
    stopAudio()
    finish(error)
  }

  const stop = () => {
    seq++
    req++
    hush()
    stopAudio()
    finish(null)
  }

  const playNext = (mySeq: number) => {
    const buf = queue.shift()
    if (!buf || !playCtx) {
      if (complete) finish(null)
      return
    }
    const src = playCtx.createBufferSource()
    const gain = playCtx.createGain()
    gain.gain.value = pendingVolume
    src.buffer = buf
    src.connect(gain).connect(playCtx.destination)
    playSource = src
    src.onended = () => {
      if (seq !== mySeq) return
      playSource = null
      playNext(mySeq)
    }
    src.start()
  }

  const sayWithSystem = (synth: SpeechSynthesis, text: string, v: Voice, mySeq: number) => {
    const voice = pickSystemVoice(synth.getVoices(), v.tts_voice)
    if (!voice) {
      finish('o sistema não tem uma voz em português que rode neste computador; instale uma voz ou use o motor local')
      return
    }
    const u = new SpeechSynthesisUtterance(text)
    u.lang = 'pt-BR'
    u.rate = Math.max(0.75, Math.min(1.75, v.tts_rate))
    u.volume = pendingVolume
    try {
      u.voice = voice
    } catch {
      // voz removida pelo sistema: segue na voz padrão do idioma
    }
    u.onend = u.onerror = () => {
      if (seq === mySeq) finish(null)
    }
    synth.speak(u)
  }

  const speak = (id: string, md: string, v: Voice) => {
    const clean = plainForSpeech(md)
    if (!clean) return
    hush()
    stopAudio()
    const mySeq = ++seq
    const myReq = ++req
    activeId = id
    complete = false
    pendingVolume = Math.max(0, Math.min(1, v.tts_volume))
    onChange(id, null)

    if (v.tts_engine === 'local') {
      synthesizing = true
      sendSpeak(myReq, clean, v.tts_voice, v.tts_rate)
      return
    }

    const synth = window.speechSynthesis
    if (!synth || typeof SpeechSynthesisUtterance === 'undefined') {
      finish('leitura do sistema indisponível neste ambiente')
      return
    }
    if (synth.getVoices().length) return sayWithSystem(synth, clean, v, mySeq)
    // O Chromium carrega a lista depois: falar agora usaria a voz padrão, sem o filtro de voz local.
    const ready = () => {
      synth.removeEventListener('voiceschanged', ready)
      clearTimeout(timer)
      if (seq === mySeq) sayWithSystem(synth, clean, v, mySeq)
    }
    synth.addEventListener('voiceschanged', ready)
    const timer = setTimeout(ready, VOICES_WAIT_MS)
  }

  /** Um trecho do áudio do núcleo; `more` diz que vêm outros. */
  const onSpeech = (id: number, wavB64: string, error: string | null, more: boolean) => {
    if (!activeId || id !== req) return
    synthesizing = more
    if (error || !wavB64) return fail(error ?? 'não foi possível gerar o áudio')
    const mySeq = seq
    // Decodifica em fila, para os trechos tocarem na ordem em que chegaram.
    decoding = decoding.then(async () => {
      if (seq !== mySeq) return
      try {
        playCtx ??= new AudioContext()
        if (playCtx.state === 'suspended') await playCtx.resume()
        const buf = await playCtx.decodeAudioData(fromBase64(wavB64))
        if (seq !== mySeq) return
        queue.push(buf)
        complete = !more
        if (!playSource) playNext(mySeq)
      } catch {
        if (seq === mySeq) fail('não foi possível reproduzir o áudio')
      }
    })
  }

  return {
    speak,
    stop,
    onSpeech,
    current: () => activeId,
  }
}

/** Ouve respostas novas do núcleo depois de `live()` (nunca no histórico ao abrir ou recarregar,
 * como `sound.ts`) e dispara a leitura automática quando `voice.tts_auto` estiver ligado. */
export function autoVoiceListener(
  settings: () => Settings | null,
  onReply: (id: string, text: string, v: Voice) => void,
) {
  let quiet = true
  const texts = new Map<string, Of<'text'>[]>()
  return {
    fresh() {
      quiet = true
      texts.clear()
    },
    live() {
      quiet = false
      texts.clear()
    },
    hear(o: Out) {
      if (quiet) return
      if (o.t === 'text') {
        const ws = o.ws || ''
        const arr = texts.get(ws) ?? []
        arr.push(o)
        texts.set(ws, arr)
      } else if (o.t === 'done') {
        const ws = o.ws || ''
        const parts = texts.get(ws)
        texts.delete(ws)
        if (o.interrupted || !parts?.length) return
        const v = settings()?.voice
        if (!v?.tts_auto) return
        // A frase de andamento não se lê junto da resposta; sozinha, ela é a resposta.
        const answer = parts.filter((p) => !p.brief)
        const read = answer.length ? answer : parts
        // O botão que fica à vista no fim da resposta é o do último bloco dela.
        onReply(replyId(read[read.length - 1]), read.map((p) => p.text).join('\n\n'), v)
      }
    },
  }
}
