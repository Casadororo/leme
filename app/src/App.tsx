import { memo, useEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent } from 'react'
import { empty, step, type Chat, type Decided, type Item, type Proposal, type Turn } from './chat'
import { connect, type Core, type Link } from './core'
import { render } from './markdown'
import type { Choice } from './protocol/Choice'
import type { Opened } from './protocol/Opened'
import type { Task } from './protocol/Task'
import Work from './Work'

/** O botão de aprovar diz a ação que o Enter faz. */
const VERB: Record<string, string> = { envio: 'Enviar', card: 'Criar', trabalho: 'Começar', merge: 'Mergear' }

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
  // Com uma tarefa aberta, a coluna mostra a conversa dela.
  const shown = chat.task ? (chat.sides[chat.task.id] ?? []) : chat.items
  const rows = useMemo(() => shown.map((it, i) => <Row key={i} it={it} decide={decide} send={send} />), [shown])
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
          {chat.task ? chat.task.title : chat.front}
        </span>
        {chat.links.map((l) => (
          <button key={l.ws} className="chip" title={l.why} data-testid={`chip-${l.ws}`} onClick={() => send(`/frente ${l.ws}`)}>
            ↔ {l.ws}
          </button>
        ))}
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
          {chat.task && <TaskCard task={chat.task} live={chat.tasks[chat.task.id]} back={() => send('/frente')} />}
          {rows}
          <Going chat={chat} />
        </div>
      </div>
      <Composer busy={chat.busy} send={send} stop={stop} />
      <Work tasks={chat.tasks} send={send} />
    </div>
  )
}

/** O que está rodando agora, por frente: o texto sendo escrito ou, antes dele, os passos. Com mais de
 * uma frente (ou uma que não é a do último turno mostrado), o nome dela vem antes. */
function Going({ chat }: { chat: Chat }) {
  const going = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])].sort()
  if (going.length === 0) {
    return chat.busy ? (
      <p className="live" data-testid="live">
        pensando…
      </p>
    ) : null
  }
  return going.map((ws) => (
    <div key={ws} className="going">
      {(going.length > 1 || ws !== chat.turnWs) && <p className="going-ws">→ {ws}</p>}
      {chat.partial[ws] ? (
        <Paced text={chat.partial[ws]} className="text partial" testId="partial" />
      ) : (
        <p className="live" data-testid="live">
          {chat.live[ws]}…
        </p>
      )}
    </div>
  ))
}

/** Quanto de cada resposta já apareceu, pelo começo dela: a resposta inteira, quando chega, continua a
 * revelação do texto que crescia em vez de pular para o fim. Uma resposta curta (abaixo da chave) não
 * entra: o que falta dela é pouco. */
const revealed = new Map<string, number>()
const KEY = 80
const key = (text: string) => (text.length >= KEY ? text.slice(0, KEY) : null)

/** O texto que chega mais rápido do que se lê (o cérebro escreve ~280 letras por segundo) aparece num
 * ritmo de leitura: ~65 letras por segundo, e mais rápido quando fica para trás, nunca mais de 1,5 s
 * atrás do que já chegou. */
function Paced({ text, from = 0, className = 'text', testId }: { text: string; from?: number; className?: string; testId?: string }) {
  const [shown, setShown] = useState(from)
  const latest = useRef(text)
  latest.current = text
  // O relógio só anda enquanto falta texto, e um pedaço novo não o reinicia: o cérebro (e o demo)
  // mandam pedaços mais depressa que o passo do relógio.
  const behind = shown < text.length
  useEffect(() => {
    if (!behind) return
    const t = setInterval(() => {
      setShown((n) => {
        const len = latest.current.length
        return Math.min(len, n + Math.max(2, Math.ceil((len - n) / 50)))
      })
    }, 30)
    return () => clearInterval(t)
  }, [behind])
  useEffect(() => {
    const k = key(text)
    if (k) revealed.set(k, shown)
  }, [shown, text])
  return <Markdown text={text.slice(0, shown)} className={className} testId={testId} />
}

/** Uma resposta inteira: continua de onde o texto que crescia parou, ou aparece de uma vez (a que veio
 * do histórico, ou curta). */
function Reply({ text }: { text: string }) {
  const k = key(text)
  const from = k ? revealed.get(k) : undefined
  return from === undefined || from >= text.length ? <Markdown text={text} /> : <Paced text={text} from={from} />
}

/** O cartão da conversa de uma tarefa: a pergunta e o resultado inteiro, no tema de leitura das
 * respostas, e a volta. O estado e o texto seguem o painel: o trabalho respondido volta a rodar e
 * termina com a conversa aberta. */
function TaskCard({ task, live, back }: { task: Opened; live?: Task; back: () => void }) {
  const state = live?.state ?? task.state
  const text = live?.text ?? task.text
  return (
    <section className="opened" data-testid="tarefa-aberta">
      <button className="back" onClick={back}>
        ← conversa principal
      </button>
      <h2>{task.title}</h2>
      <p className="where">
        {task.kind} · {state}
      </p>
      {task.question && task.question !== task.title && <p className="question">{task.question}</p>}
      <Markdown text={text} className="result" testId="resultado" />
      {state === 'precisa de você' && (
        <p className="asks" data-testid="responda">
          Responda aqui embaixo: o leme leva a sua resposta e o trabalho continua.
        </p>
      )}
    </section>
  )
}

function Row({
  it,
  decide,
  send,
}: {
  it: Item
  decide: (id: number, c: Choice, text?: string) => void
  send: (text: string) => void
}) {
  switch (it.k) {
    case 'mine':
      return <p className="mine">{it.text}</p>
    case 'route':
      return <p className="route">{it.line}</p>
    case 'text':
      return <Reply text={it.text} />
    case 'done':
      return <Done turn={it.turn} />
    case 'card':
      return <Card p={it.p} decided={it.decided} decide={decide} />
    case 'event':
      return (
        <p className="event">
          {it.line}
          {it.open && (
            <>
              {' · '}
              <button className="open" onClick={() => send(it.open!)}>
                abrir
              </button>
            </>
          )}
        </p>
      )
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
 * `x`, `e` e, num card, `q <quadro>` na caixa de mensagem. */
function Card({ p, decided, decide }: { p: Proposal; decided: Decided | null; decide: (id: number, c: Choice, text?: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  // Card: o quadro novo que o operador digita antes do Enter.
  const [board, setBoard] = useState<string | null>(null)
  const saveBoard = () => board?.trim() && (decide(p.id, 'board', board.trim()), setBoard(null))
  // T3: o nome do alvo digitado; o botão só liga quando ele bate (o núcleo confere de novo).
  const [typed, setTyped] = useState('')
  const named = !p.confirm || typed.trim() === p.confirm
  const approve = () => named && decide(p.id, 'approve', p.confirm ? typed.trim() : undefined)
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
        <textarea aria-label="texto da proposta" value={draft} rows={2} onChange={(e) => setDraft(e.target.value)} />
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
        {open && board !== null && (
          <>
            <input
              aria-label="quadro novo"
              placeholder="slug do quadro"
              autoFocus
              value={board}
              onChange={(e) => setBoard(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && saveBoard()}
            />
            <button className="primary" onClick={saveBoard}>
              Trocar
            </button>
            <button onClick={() => setBoard(null)}>Cancelar</button>
          </>
        )}
        {open && draft === null && board === null && p.needs_enter && (
          <>
            {p.confirm && (
              <input
                aria-label="nome do alvo"
                placeholder={`digite ${p.confirm}`}
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && approve()}
              />
            )}
            <button className="primary" disabled={!named} onClick={approve}>
              {VERB[p.kind] ?? 'Aprovar'} <kbd>Enter</kbd>
            </button>
            <button onClick={() => decide(p.id, 'refuse')}>
              Recusar <kbd>x</kbd>
            </button>
            {!p.confirm && (
              <button onClick={() => setDraft(p.text)}>
                Editar <kbd>e</kbd>
              </button>
            )}
            {p.kind === 'card' && (
              <button onClick={() => setBoard('')}>
                Trocar quadro <kbd>q</kbd>
              </button>
            )}
          </>
        )}
        {open && !p.needs_enter && <span>roda direto</span>}
      </footer>
    </article>
  )
}

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela); vazia, decide o cartão que espera, como na TUI. Shift+Enter quebra a linha;
 * Esc limpa o que se escreve ou, com a caixa vazia, para os turnos em andamento. */
function Composer({ busy, send, stop }: { busy: boolean; send: (t: string) => void; stop: () => void }) {
  const [text, setText] = useState('')
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      send(text)
      setText('')
    } else if (e.key === 'Escape') {
      if (busy && !text) stop()
      else setText('')
    }
  }
  return (
    <footer className="composer">
      <textarea
        aria-label="mensagem"
        placeholder="Mensagem para o leme · Enter envia · Shift+Enter quebra a linha"
        value={text}
        rows={1}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={key}
        autoFocus
      />
      {busy && (
        <button onClick={stop}>
          Parar <kbd>Esc</kbd>
        </button>
      )}
      <button className="primary" onClick={() => (send(text), setText(''))} disabled={!text.trim()}>
        Enviar
      </button>
    </footer>
  )
}
