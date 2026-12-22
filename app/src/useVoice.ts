// A voz na janela: ler uma resposta em voz alta, o motor que se baixa (e o modal dele) e a transcrição do que se fala.
// O estado do motor é sempre o do disco na hora do clique, e quem responde é o núcleo.
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react'
import type { Core } from './core'
import type { Out } from './protocol/Out'
import type { Settings } from './protocol/Settings'
import type { Voice } from './protocol/Voice'
import type { VoiceStatus } from './protocol/VoiceStatus'
import { autoVoiceListener, createSpeaker, SAMPLE_TEXT } from './voice'
import { voiceReady, type Need } from './VoiceModal'

export type VoiceAsk = { id: number; need: Need; then: { label: string; go: () => void } | null; unasked?: boolean }

/** Escrevendo num campo ou com o microfone em uso: um modal que abre sozinho roubaria o foco. */
const busy = () => {
  const at = document.activeElement
  if (at?.matches('textarea, input[type=text], input[type=search], input[type=number], input:not([type])') && (at as HTMLInputElement).value) return true
  return !!document.querySelector('[data-testid="gravando"], [data-testid="transcrevendo"]')
}

export function useVoice(core: RefObject<Core | null>, settings: RefObject<Settings | null>) {
  const [status, setStatus] = useState<VoiceStatus | null>(null)
  const [speakingId, setSpeakingId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const onTranscript = useRef<((text: string, error: string | null) => void) | null>(null)
  const speaker = useRef<ReturnType<typeof createSpeaker> | null>(null)
  if (!speaker.current) {
    speaker.current = createSpeaker(
      (id, text, voice, rate) => core.current?.send({ t: 'speak', id, text, voice: voice || undefined, rate }),
      (id, err) => {
        setSpeakingId(id)
        if (err !== null) setError(err)
      },
      () => core.current?.send({ t: 'hush' }),
    )
  }
  // O modal do motor de voz, aberto: do que o clique precisava e o que fazer depois de instalado.
  const [asked, setAsked] = useState<VoiceAsk | null>(null)
  // O pedido cujo modal foi fechado com o download rodando: quando ele acabar, o modal volta, ou, com o operador
  // escrevendo ou gravando, uma linha com o botão.
  const waiting = useRef<VoiceAsk | null>(null)
  const [done, setDone] = useState<VoiceAsk | null>(null)
  const checks = useRef(new Map<number, (s: VoiceStatus) => void>())
  const checkId = useRef(0)
  const check = useCallback((answer: (s: VoiceStatus) => void) => {
    const id = ++checkId.current
    checks.current.set(id, answer)
    core.current?.send({ t: 'voicecheck', id })
  }, [])
  // O único ponto que decide se algo que usa o motor de voz pode seguir. Sem o motor, abre o modal e `go` não roda (o
  // microfone nem é aberto).
  const withVoice = useCallback(
    (need: Need, label: string | null, go: () => void) =>
      check((s) => {
        setDone(null)
        if (!voiceReady(s, need)) return setAsked({ id: checkId.current, need, then: label ? { label, go } : null })
        setAsked(null)
        go()
      }),
    [check],
  )
  const refresh = useCallback(() => check(() => {}), [check])
  const open = useCallback((ask: VoiceAsk, unasked: boolean) => {
    setDone(null)
    setAsked({ ...ask, id: ++checkId.current, unasked })
  }, [])
  useEffect(() => {
    const ask = waiting.current
    // Sem pronto nem falha, o download ainda nem começou no núcleo: continua esperando.
    if (!ask || !status || status.downloading || !(voiceReady(status, ask.need) || status.error)) return
    waiting.current = null
    if (asked) return
    if (busy()) setDone(ask)
    else open(ask, true)
  }, [status, asked, open])
  const install = useCallback(() => {
    // A barra aparece no clique; o núcleo confirma logo em seguida.
    setStatus((s) => s && { ...s, downloading: true, installing: false, done: 0, error: null })
    core.current?.send({ t: 'voicesetup' })
  }, [])
  const closeModal = useCallback(() => {
    // Um pedido sem «o que fazer depois» não apaga o que a pessoa queria ligar.
    waiting.current = status?.downloading ? (asked?.then ? asked : (waiting.current ?? asked)) : null
    setAsked((now) => (now === asked ? null : now))
  }, [status, asked])
  const speak = useCallback(
    (id: string, text: string) => {
      const v = settings.current?.voice
      if (!v) return
      const say = () => speaker.current?.speak(id, text, settings.current?.voice ?? v)
      if (speaker.current?.current() === id) speaker.current.stop()
      else if (v.tts_engine === 'local') withVoice('tts', 'Ouvir', say)
      else say()
    },
    [withVoice],
  )
  const test = useCallback(
    (v: Voice) => {
      const say = () => speaker.current?.speak('teste-voz', SAMPLE_TEXT, v)
      if (v.tts_engine === 'local') withVoice('tts', 'Ouvir', say)
      else say()
    },
    [withVoice],
  )
  const stop = useCallback(() => speaker.current?.stop(), [])
  const transcribe = useCallback((wav_b64: string) => core.current?.send({ t: 'transcribe', wav_b64, lang: settings.current?.voice.stt_lang || 'pt' }), [])
  // A leitura automática sem o motor não abre o modal a cada resposta: avisa uma vez só.
  const told = useRef(false)
  const auto = useMemo(
    () =>
      autoVoiceListener(
        () => settings.current,
        (id, text, v) => {
          if (v.tts_engine !== 'local') return speaker.current?.speak(id, text, v)
          check((s) => {
            if (s.tts_local_ready) return speaker.current?.speak(id, text, v)
            if (!told.current) setError('a leitura automática precisa baixar o motor de voz: clique em «Ouvir» numa resposta')
            told.current = true
          })
        },
      ),
    [check],
  )
  /** O que é só da voz não segue para a conversa. */
  const hear = useCallback((o: Out): boolean => {
    if (o.t === 'voicestatus') {
      setStatus(o.status)
      if (o.asked === undefined) return true
      const answer = checks.current.get(o.asked)
      checks.current.delete(o.asked)
      answer?.(o.status)
    } else if (o.t === 'transcript') onTranscript.current?.(o.text, o.error ?? null)
    else if (o.t === 'speech') speaker.current?.onSpeech(o.id, o.wav_b64, o.error ?? null, o.more)
    else return false
    return true
  }, [])
  return { status, speakingId, error, clearError: useCallback(() => setError(null), []), asked, done, open, closeModal, install, withVoice, refresh, speak, test, stop, transcribe, onTranscript, auto, hear }
}
