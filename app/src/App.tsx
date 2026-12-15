import { memo, useEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent } from 'react'
import { empty, step, type Decided, type Item, type Proposal, type Turn } from './chat'
import { connect, type Core, type Link } from './core'
import { render } from './markdown'
import type { Choice } from './protocol/Choice'
import Work from './Work'

export default function App() {
  const [chat, dispatch] = useReducer(step, empty)
  const [link, setLink] = useState<Link>('ligando')
  const core = useRef<Core | null>(null)
  useEffect(() => {
    const c = connect({ out: dispatch, link: setLink, fresh: () => dispatch({ t: 'fresh' }) })
    core.current = c
    return c.close
  }, [])
  // Quem está no fim da conversa continua no fim quando chega mais; quem rolou para cima fica onde
  // está, até mandar uma mensagem (aí quer ver a resposta).
  const talk = useRef<HTMLDivElement>(null)
  const atEnd = useRef(true)
  const lastTop = useRef(0)
  const send = (text: string) => {
    atEnd.current = true
    core.current?.send({ t: 'line', text })
  }
  const decide = (id: number, choice: Choice, text?: string) => core.current?.send({ t: 'decide', id, choice, text })
  const stop = () => core.current?.send({ t: 'stop' })
  // Enquanto o cérebro escreve, a tela muda dezenas de vezes por segundo: a lista só se refaz quando
  // ela muda.
  const rows = useMemo(() => chat.items.map((it, i) => <Row key={i} it={it} decide={decide} />), [chat.items])
  // Pelo tamanho, e não pela mensagem: um cartão ou os passos abertos crescem depois de chegar.
  useEffect(() => {
    const el = talk.current
    if (!el?.firstElementChild) return
    const grow = new ResizeObserver(() => {
      if (atEnd.current) el.scrollTop = el.scrollHeight
    })
    grow.observe(el.firstElementChild)
    return () => grow.disconnect()
  }, [])

  return (
    <div className="app">
      <header className="top">
        <strong>leme</strong>
        <span className="front" data-testid="front">
          {chat.front}
        </span>
        <span className={`link ${link}`} data-testid="link">
          {link}
        </span>
      </header>
      <div
        className="talk"
        ref={talk}
        onScroll={(e) => {
          // Só rolar para cima deixa de seguir o fim. Um bloco alto que o navegador só desenha ao
          // aparecer (content-visibility) cresce depois da rolagem e a afasta do fim sem ser o operador.
          const el = e.currentTarget
          if (el.scrollHeight - el.scrollTop - el.clientHeight < 40) atEnd.current = true
          else if (el.scrollTop < lastTop.current) atEnd.current = false
          lastTop.current = el.scrollTop
        }}
      >
        <div className="column">
          {rows}
          {chat.partial ? (
            <Markdown text={chat.partial} className="text partial" testId="partial" />
          ) : (
            chat.busy && (
              <p className="live" data-testid="live">
                {chat.live ?? 'pensando'}…
              </p>
            )
          )}
        </div>
      </div>
      <Composer busy={chat.busy} send={send} stop={stop} />
      <Work tasks={chat.tasks} open={send} />
    </div>
  )
}

function Row({ it, decide }: { it: Item; decide: (id: number, c: Choice, text?: string) => void }) {
  switch (it.k) {
    case 'mine':
      return <p className="mine">{it.text}</p>
    case 'route':
      return <p className="route">{it.line}</p>
    case 'text':
      return <Markdown text={it.text} />
    case 'done':
      return <Done turn={it.turn} />
    case 'card':
      return <Card p={it.p} decided={it.decided} decide={decide} />
    case 'event':
      return <p className="event">{it.line}</p>
    case 'note':
      return <p className={`note ${it.level}`}>{it.text}</p>
  }
}

/** A resposta do cérebro em markdown, no tema de leitura (`markdown.ts`), desenhada de novo só quando
 * o texto muda. */
export const Markdown = memo(function Markdown({ text, className = 'text', testId }: { text: string; className?: string; testId?: string }) {
  return <div className={`${className} md`} data-testid={testId} dangerouslySetInnerHTML={{ __html: render(text) }} />
})

/** Os passos de um turno dobrados numa linha, que abre com um clique. */
function Done({ turn }: { turn: Turn }) {
  return (
    <div className="done">
      {turn.tools.length > 0 ? (
        <details>
          <summary>{turn.line}</summary>
          <ol>
            {turn.tools.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
          </ol>
        </details>
      ) : (
        <p>{turn.line}</p>
      )}
      {turn.interrupted && <p>(interrompido)</p>}
      {turn.contaminated && <p className="warn">⚠ turno contaminado: entrou texto de terceiros</p>}
      {turn.error && <p className="warn">erro: {turn.error}</p>}
    </div>
  )
}

/** O cartão da proposta: o destino e o texto exatos, e a decisão. Os botões fazem o mesmo que Enter,
 * `x` e `e` na caixa de mensagem. */
function Card({ p, decided, decide }: { p: Proposal; decided: Decided | null; decide: (id: number, c: Choice, text?: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  const open = decided === null
  return (
    <article className={`card ${decided?.status ?? 'pendente'}`} data-testid={`proposta-${p.id}`}>
      <header>
        <strong>{p.title}</strong> · {p.tier} · proposta {p.id}
      </header>
      <p className="to">para {p.to}</p>
      {draft === null ? (
        <blockquote>{p.text}</blockquote>
      ) : (
        <textarea aria-label="texto da proposta" value={draft} rows={Math.min(10, draft.split('\n').length + 1)} onChange={(e) => setDraft(e.target.value)} />
      )}
      {p.rationale && <p className="why">por quê: {p.rationale}</p>}
      {p.contaminated && <p className="warn">⚠ turno contaminado: entrou texto de terceiros neste turno</p>}
      <footer>
        {!open && <span data-testid="decisao">{decided.line}</span>}
        {open && draft !== null && (
          <>
            <button className="primary" onClick={() => (decide(p.id, 'edit', draft), setDraft(null))}>
              Salvar
            </button>
            <button onClick={() => setDraft(null)}>Cancelar</button>
          </>
        )}
        {open && draft === null && p.needs_enter && (
          <>
            <button className="primary" onClick={() => decide(p.id, 'approve')}>
              {p.kind === 'envio' ? 'Enviar' : 'Aprovar'} <kbd>Enter</kbd>
            </button>
            <button onClick={() => decide(p.id, 'refuse')}>
              Recusar <kbd>x</kbd>
            </button>
            <button onClick={() => setDraft(p.text)}>
              Editar <kbd>e</kbd>
            </button>
          </>
        )}
        {open && !p.needs_enter && <span>roda direto</span>}
      </footer>
    </article>
  )
}

/** A mensagem: Enter envia (vazia, decide o cartão que espera, como na TUI), Shift+Enter quebra a
 * linha, Esc para o turno em andamento ou limpa. */
function Composer({ busy, send, stop }: { busy: boolean; send: (t: string) => void; stop: () => void }) {
  const [text, setText] = useState('')
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      if (busy && !text.trim()) return
      send(text)
      setText('')
    } else if (e.key === 'Escape') {
      if (busy) stop()
      else setText('')
    }
  }
  return (
    <footer className="composer">
      <textarea
        aria-label="mensagem"
        placeholder="Mensagem para o leme · Enter envia · Shift+Enter quebra a linha"
        value={text}
        rows={Math.min(8, text.split('\n').length)}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={key}
        autoFocus
      />
      {busy ? (
        <button onClick={stop}>
          Parar <kbd>Esc</kbd>
        </button>
      ) : (
        <button className="primary" onClick={() => (send(text), setText(''))} disabled={!text.trim()}>
          Enviar
        </button>
      )}
    </footer>
  )
}
