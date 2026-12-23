// O ditado numa caixa: grava, manda transcrever e devolve o texto à caixa em que se falou. Só uma grava por vez.
import { useEffect, useRef, useState, type RefObject } from 'react'
import { Icon } from './icons'
import type { useVoice } from './useVoice'
import { sentence } from './VoiceCard'
import { MAX_RECORD_SECS, startRecording, type Recording } from './voice'

/** Quantas medidas do som a onda mostra, da mais velha à de agora. */
const WAVE = 48

/** O que houve e, se ajuda, o que fazer. */
type Said = [string, string?]

/** O que o atalho chama: a caixa que está ditando ou, sem nenhuma, a que tem o cursor. */
export type Ears = { main?: () => void; side?: () => void; on?: () => void }

/** `got` recebe o que se falou, também se a caixa saiu da tela enquanto se transcrevia; `lost`, quando não deu. */
export function useDictation(slot: 'main' | 'side', ears: RefObject<Ears>, voice: ReturnType<typeof useVoice>, got: (said: string) => void, lost: () => void) {
  const [state, setState] = useState<'idle' | 'recording' | 'transcribing'>('idle')
  const [secs, setSecs] = useState(0)
  const [wave, setWave] = useState<number[]>([])
  const [err, setErr] = useState<Said | null>(null)
  const rec = useRef<Recording | null>(null)
  const gone = useRef(false)
  const now = useRef({ got, lost, voice })
  now.current = { got, lost, voice }

  const idle = (why: Said | null = null) => {
    ears.current.on = undefined
    now.current.voice.listen(false)
    setState('idle')
    setErr(why)
    if (why) now.current.lost()
  }
  const cancel = () => {
    rec.current?.cancel()
    rec.current = null
    idle()
  }
  const finish = async () => {
    const r = rec.current
    if (!r) return
    rec.current = null
    setState('transcribing')
    const { onTranscript, transcribe } = now.current.voice
    onTranscript.current = (spoken, error) => {
      onTranscript.current = null
      const said = spoken.trim()
      idle(error ? [error] : said ? null : ['não consegui ouvir você', 'Fale um pouco mais alto.'])
      if (!error && said) now.current.got(said)
    }
    try {
      transcribe((await r.stop()).wav_b64)
    } catch (e) {
      onTranscript.current = null
      idle([e instanceof Error ? e.message : 'erro ao encerrar gravação'])
    }
  }
  const record = async () => {
    // Dois cliques seguidos não abrem dois microfones.
    if (ears.current.on || gone.current) return
    ears.current.on = () => void finish()
    voice.listen(true)
    try {
      const r = await startRecording((lvl) => setWave((w) => [...w.slice(1 - WAVE), lvl]))
      if (gone.current) {
        r.cancel()
        return idle()
      }
      rec.current = r
      setSecs(0)
      setWave([])
      setState('recording')
    } catch (e) {
      idle([e instanceof Error ? e.message : 'não foi possível abrir o microfone'])
    }
  }
  const toggle = () => {
    if (ears.current.on) return ears.current.on()
    setErr(null)
    voice.clearError()
    voice.withVoice('stt', 'Gravar agora', () => void record())
  }
  ears.current[slot] = toggle

  // Gravando: o relógio, que para sozinho no teto de 8 min, e o Esc, que cancela antes de fechar outra coisa.
  useEffect(() => {
    if (state !== 'recording') return
    const t = window.setInterval(() => setSecs((s) => s + 1), 1000)
    const onEsc = (e: globalThis.KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.preventDefault()
      e.stopPropagation()
      cancel()
    }
    window.addEventListener('keydown', onEsc, true)
    return () => {
      window.clearInterval(t)
      window.removeEventListener('keydown', onEsc, true)
    }
  }, [state]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (state === 'recording' && secs >= MAX_RECORD_SECS) void finish()
  }, [state, secs]) // eslint-disable-line react-hooks/exhaustive-deps

  // A caixa que sai da tela solta o microfone.
  useEffect(() => {
    gone.current = false
    return () => {
      gone.current = true
      ears.current[slot] = undefined
      if (rec.current) cancel()
    }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  return { on: state !== 'idle', state, secs, wave, err, hush: () => setErr(null), toggle, cancel, finish }
}
type Dictation = ReturnType<typeof useDictation>

/** O lugar do texto enquanto se dita: o tempo e a onda, ou que está transcrevendo. */
export const Speaking = ({ d }: { d: Dictation }) =>
  d.state === 'recording' ? (
    <div className="grava entra" data-testid="gravando">
      <span className="tempo">{`${Math.floor(d.secs / 60)}:${String(d.secs % 60).padStart(2, '0')}`}</span>
      <span className="onda" aria-hidden>
        {Array.from({ length: WAVE }, (_, i) => (
          <i key={i} style={{ transform: `scaleY(${Math.max(0.06, d.wave[d.wave.length - WAVE + i] ?? 0)})` }} />
        ))}
      </span>
    </div>
  ) : d.state === 'transcribing' ? (
    <div className="grava entra" data-testid="transcrevendo">
      <span className="dim">Transcrevendo o que você disse</span>
    </div>
  ) : null

/** Os botões de quem dita, no lugar do enviar. */
export const SpeakingButtons = ({ d }: { d: Dictation }) => (
  <>
    <button className="ghost" data-testid="cancelar-gravacao" title="Cancelar (Esc)" disabled={d.state !== 'recording'} onClick={d.cancel}>
      Cancelar
    </button>
    <button className="primary" data-testid="transcrever" disabled={d.state !== 'recording'} onClick={() => void d.finish()}>
      Transcrever
    </button>
  </>
)

/** O que deu errado ao ouvir a pessoa ou ao ler em voz alta, em cima da caixa como o «Sem rede»: fica até ela gravar de
 * novo, escrever ou fechar. */
export const Misheard = ({ said: [what, then], again, close }: { said: Said; again?: () => void; close: () => void }) => (
  <div className="faixa aviso entra" role="status">
    <Icon n="mic" size={15} />
    <span data-testid="erro-voz">
      <b>{sentence(what)}</b> {then}
    </span>
    {again && (
      <button className="link" onClick={again}>
        Gravar de novo
      </button>
    )}
    <button className="icone" aria-label="Fechar o aviso" title="Fechar" onClick={close}>
      <Icon n="x" size={14} />
    </button>
  </div>
)
