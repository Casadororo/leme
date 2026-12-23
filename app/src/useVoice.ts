// O ditado na janela: o motor que se baixa (e o cartão dele) e a transcrição do que se fala.
// O estado do motor é sempre o do disco na hora do clique, e quem responde é o núcleo.
import { useCallback, useEffect, useRef, useState, type RefObject } from 'react'
import type { Core } from './core'
import type { Out } from './protocol/Out'
import type { Settings } from './protocol/Settings'
import type { VoiceStatus } from './protocol/VoiceStatus'

export type VoiceAsk = { id: number; then: { label: string; go: () => void } | null }

export function useVoice(core: RefObject<Core | null>, settings: RefObject<Settings | null>) {
  const [status, setStatus] = useState<VoiceStatus | null>(null)
  const onTranscript = useRef<((text: string, error: string | null) => void) | null>(null)
  // O cartão do motor de voz, aberto: o que fazer depois de instalado.
  const [asked, setAsked] = useState<VoiceAsk | null>(null)
  // O pedido cujo cartão foi fechado com o download rodando: quando ele acabar, o cartão volta.
  const waiting = useRef<VoiceAsk | null>(null)
  const checks = useRef(new Map<number, (s: VoiceStatus) => void>())
  const checkId = useRef(0)
  const check = useCallback((answer: (s: VoiceStatus) => void) => {
    const id = ++checkId.current
    checks.current.set(id, answer)
    core.current?.send({ t: 'voicecheck', id })
  }, [])
  // O único ponto que decide se algo que usa o motor de voz pode seguir. Sem o motor, abre o cartão e `go` não roda (o
  // microfone nem é aberto).
  const withVoice = useCallback(
    (label: string | null, go: () => void) =>
      check((s) => {
        if (!s.stt_ready) return setAsked({ id: checkId.current, then: label ? { label, go } : null })
        setAsked(null)
        go()
      }),
    [check],
  )
  const refresh = useCallback(() => check(() => {}), [check])
  useEffect(() => {
    const ask = waiting.current
    // Sem pronto nem falha, o download ainda nem começou no núcleo: continua esperando.
    if (!ask || !status || status.downloading || !(status.stt_ready || status.error)) return
    waiting.current = null
    if (!asked) setAsked(ask)
  }, [status, asked])
  const install = useCallback(() => {
    // A barra aparece no clique; o núcleo confirma logo em seguida.
    setStatus((s) => s && { ...s, downloading: true, installing: false, done: 0, error: null })
    core.current?.send({ t: 'voicesetup' })
  }, [])
  const close = useCallback(() => {
    // Um pedido sem «o que fazer depois» não apaga o que a pessoa queria ligar.
    waiting.current = status?.downloading ? (asked?.then ? asked : (waiting.current ?? asked)) : null
    setAsked((now) => (now === asked ? null : now))
  }, [status, asked])
  /** A gravação começou ou acabou: o motor carrega enquanto se fala. */
  const listen = useCallback((on: boolean) => core.current?.send({ t: 'listen', on }), [])
  const transcribe = useCallback((wav_b64: string) => core.current?.send({ t: 'transcribe', wav_b64, lang: settings.current?.voice.stt_lang || 'pt' }), [])
  /** O que é só da voz não segue para a conversa. */
  const hear = useCallback((o: Out): boolean => {
    if (o.t === 'voicestatus') {
      setStatus(o.status)
      if (o.asked === undefined) return true
      const answer = checks.current.get(o.asked)
      checks.current.delete(o.asked)
      answer?.(o.status)
    } else if (o.t === 'transcript') onTranscript.current?.(o.text, o.error ?? null)
    else return false
    return true
  }, [])
  return { status, asked, close, install, withVoice, refresh, listen, transcribe, onTranscript, hear }
}
