// A caixa de mensagem: texto, imagens, microfone e «A fundo»; em cima dela, o que espera na fila.
import { useCallback, useEffect, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent } from 'react'
import { keyFor, nextCard, type Chat } from './chat'
import { Icon } from './icons'
import { pick, type Picked } from './pictures'
import { ended, toldState } from './pieces'
import type { Pasted } from './protocol/Pasted'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import type { Need } from './VoiceModal'
import { MAX_RECORD_SECS, startRecording, type Recording } from './voice'

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela, que aparece acima da caixa); vazia, decide o cartão que espera, como na TUI.
 * Shift+Enter quebra a linha; Esc limpa o que se escreve ou, com a caixa vazia, para os turnos em
 * andamento. «A fundo» manda a mensagem como pesquisa (`/fundo`). */
export default function Composer({
  chat,
  away,
  send,
  why,
  stop,
  news,
  toEnd,
  retell,
  drawer,
  transcribe,
  onTranscriptRef,
  micToggleTick,
  voiceError,
  voiceDone,
  clearVoiceError,
  withVoice,
}: {
  drawer: boolean
  chat: Chat
  away: boolean
  send: (t: string, images?: Pasted[]) => boolean
  why: string | null
  stop: () => void
  news: number
  toEnd: () => void
  retell: (id: string, n: number, text?: string) => void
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
  const [recLevel, setRecLevel] = useState(0)
  const [micErr, setMicErr] = useState<string | null>(null)
  const recRef = useRef<Recording | null>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  const textRef = useRef(text)
  textRef.current = text
  const chatRef = useRef(chat)
  chatRef.current = chat

  // Na conversa de um trabalho, a caixa fala com ele, em qualquer estado, e só com texto. Na de uma
  // pesquisa que roda, diz a ela, na próxima pausa; a fila do que ela ainda não leu fica acima da caixa.
  const live = chat.task ? chat.tasks[chat.task.id] : undefined
  const job = chat.task?.kind === 'trabalho'
  const telling = live?.state === 'rodando' && live.kind === 'pesquisa'
  // O «A fundo» e as imagens são da conversa com o leme: aqui eles não vão, e esperam a volta a ela.
  const plain = job || telling

  const go = () => {
    // Enter na caixa vazia também vai: é o Enter que aprova o cartão que espera.
    if (!send(deep && !plain && !text.startsWith('/') ? `/fundo ${text}`.trimEnd() : text, job ? [] : pics.map(({ media_type, data }) => ({ media_type, data })))) return
    setText('')
    if (!job) setPics([])
    if (!plain) setDeep(false)
  }

  const cancelRec = useCallback(() => {
    recRef.current?.cancel()
    recRef.current = null
    setRecState('idle')
    setRecSecs(0)
    setRecLevel(0)
  }, [])

  const finishRec = useCallback(async () => {
    const r = recRef.current
    if (!r) return
    recRef.current = null
    setRecState('transcribing')
    setRecLevel(0)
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
      const r = await startRecording((lvl) => setRecLevel(lvl))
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
      if (autoSend && send(deep && !plain && !clean.startsWith('/') ? `/fundo ${clean}` : clean) !== false) {
        if (!plain) setDeep(false)
      } else {
        setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${clean}` : clean))
        requestAnimationFrame(() => inputRef.current?.focus())
      }
    }
    return () => {
      onTranscriptRef.current = null
    }
  }, [onTranscriptRef, send, deep, plain])
  // Ctrl+V, arrastar e soltar, ou o botão: cada imagem entra reduzida, na ordem em que veio.
  const add = async (files: ArrayLike<File>) => {
    if (job) return // o trabalho só recebe texto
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
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      // A tecla presa não decide: o primeiro Enter pode ter só levado até o cartão.
      if (e.repeat) return
      go()
    } else if (e.key === 'Escape') {
      // Um Esc, uma coisa: com gravação aberta ele cancela a gravação; com a gaveta aberta ele só a fecha.
      if (recState === 'recording') {
        e.preventDefault()
        return cancelRec()
      }
      if (drawer) return
      if (chat.busy && !text) stop()
      else setText('')
    }
  }
  const q = chat.queue
  const hint = job ? 'Mensagem para o trabalho' : telling ? 'Dizer à pesquisa · vai na próxima pausa' : 'Mensagem para o leme'
  return (
    <footer className="composer">
      {news > 0 && (
        <button className="news" data-testid="novas" onClick={toEnd}>
          {news} {news === 1 ? 'nova' : 'novas'} ↓
        </button>
      )}
      {q.length > 0 && (
        <p className="queue" data-testid="fila">
          <Icon n="fila" size={13} />
          {q.length} na fila · «{q[0].text}» vai na próxima pausa da resposta em andamento, ou logo que ela terminar
        </p>
      )}
      {live && !job && <ToldQueue t={live} retell={retell} />}
      <div className="box" onDragOver={(e) => e.preventDefault()} onDrop={drop}>
        {pics.length > 0 && !job && (
          <div className="thumbs" data-testid="na-caixa">
            {pics.map((p, i) => (
              <span key={p.url.slice(-40) + i} className="thumb">
                <img src={p.url} alt="" />
                <button className="drop" aria-label={`Tirar a imagem ${i + 1}`} onClick={() => setPics((ps) => ps.filter((_, j) => j !== i))}>
                  <Icon n="x" size={11} />
                </button>
              </span>
            ))}
          </div>
        )}
        {recState === 'recording' && (
          <div className="rec-bar" data-testid="gravando">
            <span className="rec-dot" aria-hidden="true" />
            <span className="rec-time">
              Gravando {Math.floor(recSecs / 60)}:{String(recSecs % 60).padStart(2, '0')}
            </span>
            <span className="rec-meter" aria-hidden="true">
              <i style={{ width: `${Math.max(8, Math.round(recLevel * 100))}%` }} />
            </span>
            <button className="primary rec-act" data-testid="transcrever" onClick={() => void finishRec()}>
              Transcrever
            </button>
            <button className="ghost rec-act" data-testid="cancelar-gravacao" onClick={cancelRec}>
              Cancelar <kbd>Esc</kbd>
            </button>
          </div>
        )}
        {recState === 'transcribing' && (
          <div className="rec-bar" data-testid="transcrevendo">
            <span className="spin" aria-hidden="true" />
            <span>Transcrevendo…</span>
          </div>
        )}
        {voiceDone && (
          <p className="voice-done" data-testid="voz-acabou">
            {voiceDone.text}
            <button className="ghost rec-act" onClick={voiceDone.open}>
              Abrir
            </button>
          </p>
        )}
        {(micErr || voiceError) && (
          <p className="voice-err" data-testid="erro-voz">
            {micErr ?? voiceError}
          </p>
        )}
        <textarea ref={inputRef} aria-label="mensagem" placeholder={hint} value={text} rows={1} onChange={(e) => setText(e.target.value)} onKeyDown={key} onPaste={paste} autoFocus />
        <div className="tools">
          {!job && <button className="ghost attach" aria-label="Anexar imagem" title="Anexar imagem (ou cole com Ctrl+V, ou arraste)" onClick={() => file.current?.click()}>
            <Icon n="imagem" size={15} />
          </button>}
          <button
            className={`ghost mic ${recState === 'recording' ? 'on' : ''}`}
            data-testid="mic"
            aria-label={recState === 'recording' ? 'Parar gravação' : 'Falar pelo microfone'}
            aria-pressed={recState === 'recording'}
            title={recState === 'recording' ? 'Parar e transcrever (Ctrl+Shift+M)' : 'Falar pelo microfone (Ctrl+Shift+M)'}
            disabled={recState === 'transcribing'}
            onClick={() => (recState === 'recording' ? void finishRec() : beginRec())}
          >
            <Icon n={recState === 'recording' ? 'parar' : 'microfone'} size={15} />
          </button>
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
          {!plain && (
            <button className={`toggle ${deep ? 'on' : ''}`} aria-pressed={deep} onClick={() => setDeep(!deep)}>
              <Icon n="fundo" size={13} />A fundo
            </button>
          )}
          {/* No lugar da dica, e não numa linha a mais: a caixa mais alta tiraria o cartão da vista. */}
          <span className={`keys ${!away && why ? 'why' : ''}`} role="status" title={(!away && why) || undefined} data-testid="tecla">
            {away ? (chat.task ? 'reabrindo, envie em instantes' : 'reabrindo, o que você enviar espera por ele') : (why ?? 'Enter envia · Shift+Enter quebra a linha · o chat nunca trava')}
          </span>
          {chat.busy && (
            <button className="ghost" onClick={stop}>
              Parar <kbd>Esc</kbd>
            </button>
          )}
          <button className="primary send" aria-label="Enviar" onClick={go} disabled={!text.trim() && (job || !pics.length)}>
            <Icon n="envio" size={15} />
          </button>
        </div>
      </div>
    </footer>
  )
}

/** Até quantas mensagens à tarefa a fila mostra; o resto vira «+N». */
const TOLD_SHOWN = 4

/** O que o operador disse à tarefa e ela ainda não leu, acima da caixa: cada mensagem com o pé em que
 * está e, enquanto não foi entregue, «editar» e «tirar». Lida, ela sai daqui e fica na linha «você
 * disse» do bloco e do cartão. */
function ToldQueue({ t, retell }: { t: Task; retell: (id: string, n: number, text?: string) => void }) {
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
          onKeyDown={(e) => {
            if (e.key === 'Enter') done(true)
            else if (e.key === 'Escape') done(false)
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
      <Icon n="fila" size={13} />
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
