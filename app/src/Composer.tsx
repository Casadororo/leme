// A caixa de mensagem: texto, imagens, microfone e «A fundo»; em cima dela, o que se precisa saber antes de escrever, e
// embaixo, por que a tecla não valeu. A da ficha fala com a tarefa aberta, só com texto.
import { useLayoutEffect, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { keyFor, nextCard, type Chat } from './chat'
import { Misheard, Speaking, SpeakingButtons, useDictation, type Ears } from './Dictation'
import { Icon } from './icons'
import { pick, type Picked } from './pictures'
import { ended, toldState } from './pieces'
import type { Pasted } from './protocol/Pasted'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import type { useVoice } from './useVoice'

/** O que se falou vai direto quando a pessoa pediu isso e a caixa está vazia. A fala que é uma tecla do cartão que espera
 * nunca o decide sozinha: fica na caixa. */
const straight = (chat: Chat, said: string, text: string, task?: string) => {
  const card = nextCard(chat, task)
  return chat.settings?.voice.stt_auto_send === true && !text.trim() && !(card && keyFor(card, said))
}
const after = (text: string, said: string) => (text.trim() ? `${text.trimEnd()} ${said}` : said)

/** Pede o cursor de volta à caixa: ela só o recebe quando a gravação sai e ela reaparece na tela, e nunca de quem foi
 * escrever noutro lugar enquanto isso. */
function useBack(box: RefObject<HTMLTextAreaElement | null>, hidden: boolean) {
  const want = useRef(false)
  useLayoutEffect(() => {
    if (!want.current || hidden) return
    want.current = false
    if (document.activeElement === document.body) box.current?.focus()
  })
  return () => void (want.current = true)
}

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela, que aparece acima da caixa); vazia, decide o cartão que espera, como na TUI.
 * Shift+Enter quebra a linha. «A fundo» manda a mensagem como pesquisa (`/fundo`). */
export default function Composer({
  chat,
  strip,
  motor,
  send,
  why,
  stop,
  clear,
  voice,
  ears,
}: {
  chat: Chat
  /** O núcleo abrindo ou religando, em palavras. */
  strip: string | null
  /** O cartão do motor de voz, quando algo precisa dele. */
  motor: ReactNode
  /** `click`: o `/fundo` que o botão «A fundo» escreve, e não a pessoa. */
  send: (t: string, images?: Pasted[], click?: boolean) => boolean
  /** Por que a tecla não decidiu o cartão. */
  why: string | null
  stop: () => void
  /** O Esc chegou à caixa: apaga o que se escreve. `false`: não havia nada. */
  clear: RefObject<(() => boolean) | null>
  voice: ReturnType<typeof useVoice>
  ears: RefObject<Ears>
}) {
  const [text, setText] = useState('')
  const [deep, setDeep] = useState(false)
  const [pics, setPics] = useState<Picked[]>([])
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  // Com «A fundo», quem escreve o `/fundo` é o botão.
  const out = (said: string, images?: Pasted[]) => {
    const click = deep && !said.startsWith('/')
    return send(click ? `/fundo ${said}`.trimEnd() : said, images, click)
  }
  const d = useDictation('main', ears, voice, (said) => {
    if (straight(chat, said, text) && out(said)) return setDeep(false)
    setText(after(text, said))
    back()
  }, () => back())
  const back = useBack(inputRef, d.on)

  const go = () => {
    // Enter na caixa vazia também vai: é o Enter que aprova o cartão que espera.
    if (!out(text, pics.map(({ media_type, data }) => ({ media_type, data })))) return
    setText('')
    setPics([])
    setDeep(false)
  }
  clear.current = () => {
    setText('')
    return !!text
  }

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
  const empty = !text.trim() && !pics.length
  return (
    <footer className="caixa composer" data-m="pe">
      {motor}
      {chat.offline && (
        <p className="faixa semrede entra" role="status" data-testid="sem-rede">
          <Icon n="semrede" size={15} />
          <span>
            <b>Sem rede.</b> Pode escrever: as mensagens saem sozinhas na volta.
          </span>
        </p>
      )}
      {strip && (
        <p className="faixa entra" role="status">
          <Icon n={strip.startsWith('Religando') ? 'ligar' : 'relogio'} size={15} />
          {strip}
        </p>
      )}
      {d.err && <Misheard said={d.err} again={d.toggle} close={() => (d.hush(), inputRef.current?.focus())} />}
      <div className={`caixa-dentro ${d.on ? 'gravando' : ''}`} onDragOver={(e) => e.preventDefault()} onDrop={drop}>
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
        <Speaking d={d} />
        {/* Gravando, o que já se escreveu fica guardado e volta com a transcrição. */}
        <textarea ref={inputRef} hidden={d.on} aria-label="mensagem" placeholder="Peça, pergunte, corrija" value={text} rows={1} onChange={(e) => (setText(e.target.value), d.hush())} onKeyDown={key} onPaste={paste} autoFocus />
        <div className="botoes">
          {!d.on && (
            <>
              <button className="icone" aria-label="Anexar imagem" title="Anexar imagem (ou cole com Ctrl+V, ou arraste)" onClick={() => file.current?.click()}>
                <Icon n="imagem" size={18} />
              </button>
              <button className="icone" data-testid="mic" aria-label="Falar pelo microfone" title="Falar pelo microfone (Ctrl+Shift+M)" onClick={d.toggle}>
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
          {d.on ? (
            <SpeakingButtons d={d} />
          ) : chat.busy && empty ? (
            // Com texto na caixa, ele vira o enviar: a mensagem entra na fila sem parar a resposta.
            <button className="manda para" data-m="caixa" data-home="caixa" aria-label="Parar" title="Parar a resposta (Esc)" onClick={stop}>
              <Icon n="parar" size={14} />
            </button>
          ) : (
            <button className="manda" data-m="caixa" data-home="caixa" aria-label="Enviar" title="Enviar (Enter)" onClick={go} disabled={empty}>
              <Icon n="subir" size={18} />
            </button>
          )}
        </div>
      </div>
      {/* O lugar da frase é fixo, no respiro sob a caixa: ela aparecer não empurra a conversa. */}
      <p className="sob tecla" role="status" data-testid="tecla">
        {why && <span className="entra">{why}</span>}
      </p>
    </footer>
  )
}

/** A caixa da ficha: fala com a tarefa aberta. O rascunho é de cada tarefa, e fechar a ficha não o perde. */
export function SideBox({
  chat,
  t,
  off,
  why,
  drafts,
  send,
  retell,
  voice,
  ears,
}: {
  chat: Chat
  t: Task
  /** Só leitura: a ficha diz por quê. */
  off: boolean
  why: string | null
  drafts: Record<string, string>
  send: (text: string) => boolean
  retell: (id: string, n: number, text?: string) => boolean
  voice: ReturnType<typeof useVoice>
  ears: RefObject<Ears>
}) {
  const [text, setText] = useState(drafts[t.id] ?? '')
  drafts[t.id] = text
  const input = useRef<HTMLTextAreaElement>(null)
  // O que se dita com o cursor nesta caixa vai a esta tarefa, e nunca à conversa.
  const d = useDictation('side', ears, voice, (said) => {
    if (straight(chat, said, text, t.id) && send(said)) return
    // A ficha pode ter fechado enquanto se transcrevia: o rascunho a espera.
    setText((drafts[t.id] = after(text, said)))
    back()
  }, () => back())
  const back = useBack(input, d.on)
  const go = () => send(text) && setText('')
  return (
    <footer className="caixa do-lado">
      {t.kind !== 'trabalho' && <ToldQueue t={t} retell={retell} />}
      {d.err && <Misheard said={d.err} again={d.toggle} close={() => (d.hush(), input.current?.focus())} />}
      <div className={`caixa-dentro ${d.on ? 'gravando' : ''}`}>
        <Speaking d={d} />
        <textarea
          ref={input}
          hidden={d.on}
          aria-label={`perguntar sobre ${t.title}`}
          placeholder="Pergunte sobre isto"
          disabled={off}
          value={text}
          rows={1}
          onChange={(e) => (setText(e.target.value), d.hush())}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || e.shiftKey || e.altKey || e.nativeEvent.isComposing) return
            e.preventDefault()
            if (!e.repeat) go()
          }}
        />
        <div className="botoes">
          <span className="cresce" />
          {d.on ? (
            <SpeakingButtons d={d} />
          ) : (
            <button className="manda" data-m="caixa-lado" data-home="caixa" aria-label="Enviar sobre isto" title="Enviar (Enter)" onClick={go} disabled={off || !text.trim()}>
              <Icon n="subir" size={18} />
            </button>
          )}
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
