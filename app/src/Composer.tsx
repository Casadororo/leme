// A caixa de mensagem: texto, imagens, microfone e «A fundo»; em cima dela, o que se precisa saber antes de escrever, e
// embaixo, por que a tecla não valeu. A da ficha fala com a tarefa aberta, só com texto.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type RefObject } from 'react'
import { keyFor, nextCard, type Chat } from './chat'
import { Icon } from './icons'
import { pick, type Picked } from './pictures'
import { ended, toldState } from './pieces'
import type { Pasted } from './protocol/Pasted'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import type { Need } from './VoiceModal'
import { MAX_RECORD_SECS, startRecording, type Recording } from './voice'

/** A caixa cresce com o texto, até o teto do CSS. */
function useGrow(text: string, on: unknown = null) {
  const ref = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    el.style.height = '0'
    el.style.height = `${el.scrollHeight}px`
  }, [text, on])
  return ref
}

/** Quantas medidas do som a onda mostra, da mais velha à de agora. */
const WAVE = 48

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela, que aparece acima da caixa); vazia, decide o cartão que espera, como na TUI.
 * Shift+Enter quebra a linha. «A fundo» manda a mensagem como pesquisa (`/fundo`). */
export default function Composer({
  chat,
  strip,
  send,
  why,
  stop,
  clear,
  transcribe,
  onTranscriptRef,
  micToggleTick,
  voiceError,
  voiceDone,
  clearVoiceError,
  withVoice,
}: {
  chat: Chat
  /** O núcleo abrindo ou religando, em palavras. */
  strip: string | null
  send: (t: string, images?: Pasted[]) => boolean
  /** Por que a tecla não decidiu o cartão. */
  why: string | null
  stop: () => void
  /** O Esc chegou à caixa: apaga o que se escreve. `false`: não havia nada. */
  clear: RefObject<(() => boolean) | null>
  transcribe: (wav_b64: string) => void
  onTranscriptRef: { current: ((text: string, error: string | null) => void) | null }
  micToggleTick: number
  voiceError: string | null
  voiceDone: { text: string; open: () => void } | null
  clearVoiceError: () => void
  withVoice: (need: Need, label: string | null, go: () => void) => void
}) {
  const [text, setText] = useState('')
  const [deep, setDeep] = useState(false)
  const [pics, setPics] = useState<Picked[]>([])
  const [recState, setRecState] = useState<'idle' | 'recording' | 'transcribing'>('idle')
  const [recSecs, setRecSecs] = useState(0)
  const [wave, setWave] = useState<number[]>([])
  const [micErr, setMicErr] = useState<string | null>(null)
  const recRef = useRef<Recording | null>(null)
  const inputRef = useGrow(text, recState)
  const file = useRef<HTMLInputElement>(null)
  const textRef = useRef(text)
  textRef.current = text
  const chatRef = useRef(chat)
  chatRef.current = chat

  const go = () => {
    // Enter na caixa vazia também vai: é o Enter que aprova o cartão que espera.
    if (!send(deep && !text.startsWith('/') ? `/fundo ${text}`.trimEnd() : text, pics.map(({ media_type, data }) => ({ media_type, data })))) return
    setText('')
    setPics([])
    setDeep(false)
  }
  clear.current = () => {
    setText('')
    return !!text
  }

  const cancelRec = useCallback(() => {
    recRef.current?.cancel()
    recRef.current = null
    setRecState('idle')
    setRecSecs(0)
    setWave([])
  }, [])

  const finishRec = useCallback(async () => {
    const r = recRef.current
    if (!r) return
    recRef.current = null
    setRecState('transcribing')
    setWave([])
    try {
      const { wav_b64 } = await r.stop()
      transcribe(wav_b64)
    } catch (e) {
      setRecState('idle')
      setMicErr(e instanceof Error ? e.message : 'erro ao encerrar gravação')
    }
  }, [transcribe])

  const opening = useRef(false)
  const record = useCallback(async () => {
    // Dois cliques seguidos não abrem dois microfones.
    if (recRef.current || opening.current) return
    opening.current = true
    try {
      const r = await startRecording((lvl) => setWave((w) => [...w.slice(1 - WAVE), lvl]))
      recRef.current = r
      setRecSecs(0)
      setRecState('recording')
    } catch (e) {
      setMicErr(e instanceof Error ? e.message : 'não foi possível abrir o microfone')
    } finally {
      opening.current = false
    }
  }, [])
  const beginRec = useCallback(() => {
    setMicErr(null)
    clearVoiceError()
    withVoice('stt', 'Gravar agora', () => void record())
  }, [clearVoiceError, withVoice, record])

  // Atalho Ctrl+Shift+M alterna gravação.
  const firstTick = useRef(true)
  useEffect(() => {
    if (firstTick.current) {
      firstTick.current = false
      return
    }
    if (recState === 'idle') beginRec()
    else if (recState === 'recording') void finishRec()
  }, [micToggleTick]) // eslint-disable-line react-hooks/exhaustive-deps

  // Cronômetro enquanto grava (para sozinho no teto de 8 min) e Esc global cancela gravação.
  useEffect(() => {
    if (recState !== 'recording') return
    const t = window.setInterval(() => {
      setRecSecs((s) => {
        if (s + 1 >= MAX_RECORD_SECS) {
          void finishRec()
          return s
        }
        return s + 1
      })
    }, 1000)
    const onEsc = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        cancelRec()
      }
    }
    window.addEventListener('keydown', onEsc, true)
    return () => {
      window.clearInterval(t)
      window.removeEventListener('keydown', onEsc, true)
    }
  }, [recState, cancelRec, finishRec])

  // Libera o microfone se o componente desmontar.
  useEffect(() => () => recRef.current?.cancel(), [])

  // Recebe a transcrição do núcleo: coloca na caixa para revisão, ou envia direto se `stt_auto_send`
  // estiver ligado. A fala que é uma tecla do cartão que espera nunca o decide sozinha: fica na caixa.
  useEffect(() => {
    onTranscriptRef.current = (spoken, err) => {
      setRecState('idle')
      if (err) {
        setMicErr(err)
        return
      }
      const clean = spoken.trim()
      if (!clean) {
        setMicErr('não ouvi fala no áudio')
        return
      }
      setMicErr(null)
      const c = chatRef.current
      const card = nextCard(c)
      const autoSend = c.settings?.voice.stt_auto_send === true && !(card && keyFor(card, clean)) && !textRef.current.trim()
      if (autoSend && send(deep && !clean.startsWith('/') ? `/fundo ${clean}` : clean)) {
        setDeep(false)
      } else {
        setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${clean}` : clean))
        requestAnimationFrame(() => inputRef.current?.focus())
      }
    }
    return () => {
      onTranscriptRef.current = null
    }
  }, [onTranscriptRef, send, deep, inputRef])

  // Ctrl+V, arrastar e soltar, ou o botão: cada imagem entra reduzida, na ordem em que veio.
  const add = async (files: ArrayLike<File>) => {
    const got = (await Promise.all(Array.from(files).map(pick))).filter((p): p is Picked => p !== null)
    if (got.length) setPics((ps) => [...ps, ...got].slice(0, 8))
  }
  const paste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(e.clipboardData.files).filter((f) => f.type.startsWith('image/'))
    if (!files.length) return
    e.preventDefault()
    void add(files)
  }
  const drop = (e: DragEvent<HTMLDivElement>) => {
    const files = Array.from(e.dataTransfer.files).filter((f) => f.type.startsWith('image/'))
    if (!files.length) return
    e.preventDefault()
    void add(files)
  }
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey && !e.nativeEvent.isComposing) {
      e.preventDefault()
      // A tecla presa não decide: o primeiro Enter pode ter só levado até o cartão.
      if (e.repeat) return
      go()
    }
  }
  const q = chat.queue
  const rec = recState !== 'idle'
  const empty = !text.trim() && !pics.length
  const err = micErr ?? voiceError
  return (
    <footer className="caixa composer">
      {strip && (
        <p className="faixa entra" role="status">
          <Icon n={strip.startsWith('Religando') ? 'ligar' : 'relogio'} size={15} />
          {strip}
        </p>
      )}
      {q.length > 0 && (
        <p className="faixa" data-testid="fila">
          <Icon n="relogio" size={15} />
          <span>
            {q.length} na fila · «{q[0].text}» vai na próxima pausa da resposta, ou logo que ela terminar
          </span>
        </p>
      )}
      <div className={`caixa-dentro ${rec ? 'gravando' : ''}`} onDragOver={(e) => e.preventDefault()} onDrop={drop}>
        {pics.length > 0 && (
          <div className="anexos" data-testid="na-caixa">
            {pics.map((p, i) => (
              <span key={p.url.slice(-40) + i} className="entra">
                <img src={p.url} alt="" />
                <button className="tira" aria-label={`Tirar a imagem ${i + 1}`} onClick={() => setPics((ps) => ps.filter((_, j) => j !== i))}>
                  <Icon n="x" size={11} />
                </button>
              </span>
            ))}
          </div>
        )}
        {recState === 'recording' && (
          <div className="grava entra" data-testid="gravando">
            <span className="tempo">{`${Math.floor(recSecs / 60)}:${String(recSecs % 60).padStart(2, '0')}`}</span>
            <span className="onda" aria-hidden>
              {Array.from({ length: WAVE }, (_, i) => (
                <i key={i} style={{ transform: `scaleY(${Math.max(0.06, wave[wave.length - WAVE + i] ?? 0)})` }} />
              ))}
            </span>
          </div>
        )}
        {recState === 'transcribing' && (
          <div className="grava entra" data-testid="transcrevendo">
            <span className="dim">Transcrevendo o que você disse</span>
          </div>
        )}
        {/* Gravando, o que já se escreveu fica guardado e volta com a transcrição. */}
        <textarea ref={inputRef} hidden={rec} aria-label="mensagem" placeholder="Peça, pergunte, corrija" value={text} rows={1} onChange={(e) => setText(e.target.value)} onKeyDown={key} onPaste={paste} autoFocus />
        <div className="botoes">
          {!rec && (
            <>
              <button className="icone" aria-label="Anexar imagem" title="Anexar imagem (ou cole com Ctrl+V, ou arraste)" onClick={() => file.current?.click()}>
                <Icon n="imagem" size={18} />
              </button>
              <button className="icone" data-testid="mic" aria-label="Falar pelo microfone" title="Falar pelo microfone (Ctrl+Shift+M)" onClick={beginRec}>
                <Icon n="mic" size={18} />
              </button>
              <button className={`fundo-b ${deep ? 'on' : ''}`} aria-pressed={deep} title="Pesquisa antes de responder" onClick={() => setDeep(!deep)}>
                <Icon n="pesquisa" size={15} />A fundo
              </button>
            </>
          )}
          <input
            ref={file}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            multiple
            hidden
            data-testid="anexar"
            onChange={(e) => {
              void add(e.target.files ?? [])
              e.target.value = ''
            }}
          />
          <span className="cresce" />
          {rec ? (
            <>
              <button className="ghost" data-testid="cancelar-gravacao" title="Cancelar (Esc)" disabled={recState !== 'recording'} onClick={cancelRec}>
                Cancelar
              </button>
              <button className="primary" data-testid="transcrever" disabled={recState !== 'recording'} onClick={() => void finishRec()}>
                Transcrever
              </button>
            </>
          ) : chat.busy && empty ? (
            // Com texto na caixa, ele vira o enviar: a mensagem entra na fila sem parar a resposta.
            <button className="manda" aria-label="Parar" title="Parar a resposta (Esc)" onClick={stop}>
              <Icon n="parar" size={14} />
            </button>
          ) : (
            <button className="manda" aria-label="Enviar" title="Enviar (Enter)" onClick={go} disabled={empty}>
              <Icon n="subir" size={17} />
            </button>
          )}
        </div>
      </div>
      {voiceDone && (
        <p className="sob" data-testid="voz-acabou">
          {voiceDone.text}
          <button className="link" onClick={voiceDone.open}>
            Abrir
          </button>
        </p>
      )}
      {err && (
        <p className="sob mal" data-testid="erro-voz">
          {err}
        </p>
      )}
      {/* O lugar da frase é fixo, no respiro sob a caixa: ela aparecer não empurra a conversa. */}
      <p className="sob tecla" role="status" data-testid="tecla">
        {why && <span className="entra">{why}</span>}
      </p>
    </footer>
  )
}

/** A caixa da ficha: fala com a tarefa aberta. O rascunho é de cada tarefa, e fechar a ficha não o perde. */
export function SideBox({
  t,
  off,
  why,
  drafts,
  send,
  retell,
}: {
  t: Task
  /** Só leitura: a ficha diz por quê. */
  off: boolean
  why: string | null
  drafts: Record<string, string>
  send: (text: string) => boolean
  retell: (id: string, n: number, text?: string) => boolean
}) {
  const [text, setText] = useState(drafts[t.id] ?? '')
  drafts[t.id] = text
  const ref = useGrow(text)
  const go = () => send(text) && setText('')
  return (
    <footer className="caixa do-lado">
      {t.kind !== 'trabalho' && <ToldQueue t={t} retell={retell} />}
      <div className="caixa-dentro">
        <textarea
          ref={ref}
          aria-label={`mensagem sobre ${t.title}`}
          placeholder="Pergunte sobre isto"
          disabled={off}
          value={text}
          rows={1}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || e.shiftKey || e.altKey || e.nativeEvent.isComposing) return
            e.preventDefault()
            if (!e.repeat) go()
          }}
        />
        <div className="botoes">
          <span className="cresce" />
          <button className="manda" aria-label="Enviar sobre isto" title="Enviar (Enter)" onClick={go} disabled={off || !text.trim()}>
            <Icon n="subir" size={17} />
          </button>
        </div>
      </div>
      <p className="sob tecla" role="status" data-testid="tecla-ficha">
        {why && <span className="entra">{why}</span>}
      </p>
    </footer>
  )
}

/** Até quantas mensagens à tarefa a fila mostra; o resto vira «+N». */
const TOLD_SHOWN = 4

/** O que o operador disse à tarefa e ela ainda não leu, acima da caixa: cada mensagem com o pé em que
 * está e, enquanto não foi entregue, «editar» e «tirar». Lida, ela sai daqui. */
function ToldQueue({ t, retell }: { t: Task; retell: (id: string, n: number, text?: string) => boolean }) {
  const unread = t.told.filter((m) => m.read === null)
  if (!unread.length) return null
  const shown = unread.slice(-TOLD_SHOWN)
  return (
    <ul className="told" data-testid="dizer-fila">
      {unread.length > shown.length && <li className="t-more">+{unread.length - shown.length} antes</li>}
      {shown.map((m) => (
        <ToldRow key={m.n} m={m} over={ended(t)} save={(text) => retell(t.id, m.n, text)} />
      ))}
    </ul>
  )
}

function ToldRow({ m, over, save }: { m: Told; over: boolean; save: (text?: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  const [cls, say] = toldState(m, over)
  const open = !over && (m.sent === null || m.error !== null)
  if (draft !== null) {
    const done = (keep: boolean) => {
      if (keep && draft.trim()) save(draft)
      setDraft(null)
    }
    return (
      <li className="told-row editing">
        <input
          aria-label="editar a mensagem"
          value={draft}
          autoFocus
          onChange={(e) => setDraft(e.target.value)}
          className="campo"
          onKeyDown={(e) => {
            if (e.key !== 'Enter' && e.key !== 'Escape') return
            e.preventDefault()
            done(e.key === 'Enter')
          }}
        />
        <button className="primary" onClick={() => done(true)}>
          salvar
        </button>
        <button className="ghost" onClick={() => done(false)}>
          cancelar
        </button>
      </li>
    )
  }
  return (
    <li className={`told-row ${cls}`} data-testid={`dito-${m.n}`}>
      <Icon n="relogio" size={13} />
      <span className="t-text">{m.text}</span>
      <span className="t-state">{say}</span>
      {open && (
        <>
          <button className="link" onClick={() => setDraft(m.text)}>
            editar
          </button>
          <button className="link dim" onClick={() => save()}>
            tirar
          </button>
        </>
      )}
    </li>
  )
}
