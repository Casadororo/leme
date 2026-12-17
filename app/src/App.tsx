import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type UIEvent } from 'react'
import { empty, layout, step, type Chat, type Decided, type Event, type Item, type Proposal, type Turn } from './chat'
import { connect, type AppInfo, type Core, type Link } from './core'
import Dock from './Dock'
import { Icon, KIND_ICON } from './icons'
import { render } from './markdown'
import { notifier, type Goto } from './notify'
import { ASKS, Ask, Batch, Block, Diff, FOLD, Notice, Notices, PrList, Said, SourceTiles, Steps, css, ended, toldState, useTick } from './pieces'
import type { Choice } from './protocol/Choice'
import type { Opened } from './protocol/Opened'
import type { Settings } from './protocol/Settings'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import SettingsView from './SettingsView'
import MemoryView from './MemoryView'
import type { Memo } from './protocol/Memo'
import type { Memory } from './protocol/Memory'
import { arrived, asking, pick, Thumb, type Picked } from './pictures'
import type { Pasted } from './protocol/Pasted'
import { listener } from './sound'
import Work from './Work'
import { WaitLine } from './Waiting'

/** O botão de aprovar diz a ação que o Enter faz. */
const VERB: Record<string, string> = { envio: 'Enviar', card: 'Criar', trabalho: 'Subir', merge: 'Mergear' }
/** O que cada nível quer dizer para quem aprova. */
const TIER: Record<string, string> = { T1: 'interno, desfaz fácil', T2: 'visível a outras pessoas', T3: 'difícil de desfazer' }

export default function App() {
  const [chat, dispatch] = useReducer(step, empty)
  const [link, setLink] = useState<Link>('ligando')
  const [app, setApp] = useState<AppInfo | null>(null)
  const [setting, setSetting] = useState(false)
  // A tela de memória aberta (com as lembranças da resposta, se veio do «lembrou N») e a última lista
  // que o núcleo mandou para ela.
  const [remember, setRemember] = useState<{ refs: Memo[] | null } | null>(null)
  const [memory, setMemory] = useState<Memory | null>(null)
  const core = useRef<Core | null>(null)
  const settings = useRef<Settings | null>(null)
  settings.current = chat.settings
  // Trocas mandadas que o núcleo ainda não devolveu. Ele devolve na ordem; a devolução de uma troca
  // antiga, chegando depois de a tela já ter feito outra, desfaria a mais nova (e a seguinte partiria
  // dela): só a devolução da última vale.
  const unsaved = useRef(0)
  // O alvo do clique numa notificação, até a conversa o mostrar.
  const [want, setWant] = useState<Goto | null>(null)
  useEffect(() => {
    const ear = listener(
      () => settings.current,
      notifier(
        () => settings.current,
        (n) => core.current?.notify(n),
      ),
    )
    const c = connect({
      out: (o) => {
        if (o.t === 'image') return arrived(o.id, o.data)
        if (o.t === 'memory') return setMemory(o.memory)
        if (o.t === 'settings' && unsaved.current > 0 && --unsaved.current > 0) return
        ear.hear(o)
        dispatch(o)
      },
      link: setLink,
      fresh: () => {
        unsaved.current = 0
        ear.fresh()
        dispatch({ t: 'fresh' })
      },
      live: ear.live,
      app: setApp,
      // O atalho do sistema trouxe a janela: fecha o que está aberto por cima (as configurações, a
      // imagem) e põe o cursor na caixa de mensagem, na frente em que se está.
      show: () => {
        document.querySelectorAll<HTMLDialogElement>('dialog[open]').forEach((d) => d.close())
        document.querySelector<HTMLTextAreaElement>('textarea[aria-label=mensagem]')?.focus()
      },
      goto: setWant,
    })
    core.current = c
    asking((id) => c.send({ t: 'image', id }))
    return c.close
  }, [])
  // Cada troca vai ao núcleo, que grava e devolve; a tela já mostra a nova.
  const change = useCallback((s: Settings) => {
    dispatch({ t: 'settings', settings: s })
    unsaved.current++
    core.current?.send({ t: 'settings', settings: s })
  }, [])
  const ask = useCallback((query: string, refs?: Memo[]) => core.current?.send({ t: 'memory', query, refs }), [])
  // Abrir (pelo topo, pelo Ctrl+M ou pelo «lembrou N» de uma resposta) pede a primeira lista.
  const recall = useCallback((refs: Memo[] | null) => setRemember((r) => (refs || !r ? { refs } : r)), [])
  useEffect(() => {
    if (!remember) return
    setMemory(null)
    ask('', remember.refs ?? undefined)
  }, [remember, ask])
  const invalid = useCallback((memo: Memo, back: boolean) => core.current?.send({ t: 'invalid', memo, back }), [])
  const card = useCallback((ws: string, text: string, base: string) => core.current?.send({ t: 'card', ws, text, base }), [])
  // A disposição: o Fio (o painel à direita) ou a Doca (ladrilhos acima da caixa e o painel numa gaveta). Até as
  // configurações chegarem vale a última (`aparencia.js` a pôs no <html> antes da primeira pintura).
  const arranjo = chat.settings?.layout ?? (document.documentElement.dataset.layout === 'doca' ? 'doca' : 'fio')
  useEffect(() => {
    if (chat.settings) document.documentElement.dataset.layout = chat.settings.layout
  }, [chat.settings])
  const doca = arranjo === 'doca'
  const [drawer, setDrawer] = useState(false)
  const closed = chat.settings?.panel_closed ?? false
  // As cores: o tema vai no <html>, de onde `themes.css` tira as variáveis. Até as configurações chegarem
  // vale o último que o processo principal guardou (`index.html` o põe antes da primeira pintura), e não o Papel.
  const palette = chat.settings?.palette
  useEffect(() => {
    if (!palette) return
    document.documentElement.dataset.palette = palette
  }, [palette])
  const panel = useCallback(() => (doca ? setDrawer((d) => !d) : settings.current && change({ ...settings.current, panel_closed: !settings.current.panel_closed })), [change, doca])
  // Ctrl+, abre as configurações; Ctrl+B recolhe ou abre o painel das tarefas; Ctrl+M abre a memória.
  useEffect(() => {
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape' && drawer && !document.querySelector('dialog[open]')) return setDrawer(false)
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      if (e.key === ',') setSetting(true)
      else if (e.key.toLowerCase() === 'b') panel()
      else if (e.code === 'KeyM' || e.key.toLowerCase() === 'm') recall(null)
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [panel, recall, drawer])
  const send = useCallback((text: string, images: Pasted[] = []) => {
    sent()
    core.current?.send(images.length ? { t: 'line', text, images } : { t: 'line', text })
  }, [])
  const decide = useCallback((id: number, choice: Choice, text?: string) => core.current?.send({ t: 'decide', id, choice, text }), [])
  const answer = useCallback((id: string, text: string) => core.current?.send({ t: 'answer', id, text }), [])
  // Edita (com texto) ou tira (sem) a mensagem que a tarefa ainda não leu.
  const retell = useCallback((id: string, n: number, text?: string) => core.current?.send({ t: 'told', id, n, text }), [])
  const stop = useCallback(() => core.current?.send({ t: 'stop' }), [])
  // Com uma tarefa aberta, a coluna mostra a conversa dela.
  const shown = chat.task ? (chat.sides[chat.task.id] ?? []) : chat.items
  const rows = useMemo(() => layout(shown), [shown])
  // A pergunta que ainda espera é a última de cada tarefa.
  const lastAsk = useMemo(() => new Map(rows.flatMap((r) => (r.k === 'ask' && r.e.task ? [[r.e.task, r.e.id] as const] : []))), [rows])
  // O clique numa notificação leva à pergunta, ao cartão ou ao bloco da tarefa na conversa. Com a
  // conversa de outra tarefa aberta, volta antes à principal (como o «← conversa principal»), e o
  // efeito procura de novo quando ela chegar (uma vez só: na principal, `/frente` lista as frentes);
  // fora da conversa, a tarefa no painel.
  const back = useRef(false)
  useEffect(() => {
    if (!want) return
    const id = want.k === 'card' ? `proposta-${want.id}` : want.k === 'question' ? `pergunta-${lastAsk.get(want.id)}` : `bloco-${want.id}`
    const el = document.querySelector(`.column [data-testid="${id}"]`) ?? (chat.task ? null : document.querySelector(`.work [data-testid="tarefa-${want.id}"]`))
    if (!el && chat.task) {
      if (!back.current) core.current?.send({ t: 'line', text: '/frente' })
      back.current = true
      return
    }
    back.current = false
    el?.scrollIntoView({ block: 'center' })
    setWant(null)
  }, [want, lastAsk, chat.task])
  // O bloco que terminou vira uma linha depois de FOLD: um relógio só, para o próximo que dobra.
  const [, bump] = useState(0)
  const now = Date.now()
  const blocks = rows.flatMap((r) => (r.k === 'start' && r.es.length === 1 && r.es[0].task ? [chat.tasks[r.es[0].task]] : []))
  const next = Math.min(...blocks.flatMap((t) => (t?.ended_at && now - t.ended_at <= FOLD ? [t.ended_at + FOLD - now] : [])))
  useEffect(() => {
    if (!Number.isFinite(next)) return
    const t = setTimeout(() => bump((n) => n + 1), next + 100)
    return () => clearTimeout(t)
  }, [next])
  const reading = chat.settings?.reading ?? 'no-fim'
  // O que conta como uma «nova»: cada linha que se lê (a rota e a linha do fim do turno não) e cada
  // resposta sendo escrita.
  const said = rows.filter((r) => r.k !== 'item' || (r.it.k !== 'route' && r.it.k !== 'done')).length
  const { talk, sent, scroll, news, toEnd } = useReading(reading, shown, said + Object.keys({ ...chat.live, ...chat.partial }).length, chat.partial, chat.live)

  const tasks = Object.values(chat.tasks)
  const asks = tasks.filter((t) => t.state === ASKS).length
  const running = tasks.filter((t) => t.state === 'rodando').length
  return (
    <div className={`app ${closed && !doca ? 'closed' : ''} ${doca ? 'doca' : ''} ${doca && drawer ? 'with-drawer' : ''}`}>
      <header className="top">
        <span className="brand">
          <Icon n="leme" size={17} />
          leme
        </span>
        <span className="front" data-testid="front">
          {chat.task ? chat.task.title : chat.front}
        </span>
        {chat.links.map((l) => (
          <button key={l.ws} className="chip" title={l.why} data-testid={`chip-${l.ws}`} onClick={() => send(`/frente ${l.ws}`)}>
            ↔ {l.ws}
          </button>
        ))}
        {(() => {
          const count = (
            <>
              {(asks || running) > 0 && <i className="dot" />}
              {asks ? `${asks} ${asks === 1 ? 'precisa' : 'precisam'} de você` : running ? `${running} rodando` : 'nada rodando'}
            </>
          )
          const cls = `work-count ${asks ? 'has-att' : ''}`
          return doca ? (
            <button className={cls} data-testid="contador" aria-expanded={drawer} aria-label={`${asks ? `${asks} ${asks === 1 ? 'precisa' : 'precisam'} de você` : running ? `${running} rodando` : 'nada rodando'} · ${drawer ? 'fechar' : 'abrir'} o painel das tarefas (Ctrl+B)`} onClick={() => setDrawer(!drawer)}>
              {count}
            </button>
          ) : (
            <span className={cls} data-testid="contador">
              {count}
            </span>
          )
        })()}
        <span className="sr-only" role="status" data-testid="aviso-contador">
          {asks > 0 ? `${asks} ${asks === 1 ? 'tarefa precisa' : 'tarefas precisam'} de você` : ''}
        </span>
        <span className={`link ${link}`} data-testid="link">
          {link}
        </span>
        <button className="ghost gear" aria-label="Memória (Ctrl+M)" title="Memória (Ctrl+M)" onClick={() => recall(null)}>
          <Icon n="memoria" size={17} />
        </button>
        <button className="ghost gear" aria-label="Configurações (Ctrl+,)" title="Configurações (Ctrl+,)" onClick={() => setSetting(true)} disabled={!chat.settings}>
          <Icon n="engrenagem" size={17} />
        </button>
      </header>
      <main className="main">
        <div className="talk" ref={talk} onScroll={scroll}>
          <div className="column">
            {chat.task && <TaskCard task={chat.task} live={chat.tasks[chat.task.id]} back={() => send('/frente')} answer={answer} />}
            {rows.map((r, i) => {
              switch (r.k) {
                case 'item':
                  return <Entry key={i} it={r.it} decide={decide} send={send} recall={recall} invalid={invalid} />
                case 'start': {
                  const ts = r.es.map((e) => (e.task && chat.tasks[e.task]) || e)
                  if (ts.length > 1) return <Batch key={i} list={ts} open={send} line={doca} />
                  const t = ts[0]
                  if (!('state' in t)) return <Notice key={i} e={t} open={send} />
                  return <Block key={i} t={t} open={send} stop={send} now={now} line={doca} />
                }
                case 'ask': {
                  const t = r.e.task ? chat.tasks[r.e.task] : undefined
                  return <Ask key={i} e={r.e} t={t} open={t?.state === ASKS && lastAsk.get(t.id) === r.e.id} answer={answer} />
                }
                case 'events':
                  return r.es.length === 1 ? <Notice key={i} e={r.es[0]} open={send} /> : <Notices key={i} list={r.es} tasks={chat.tasks} open={send} />
                case 'day':
                  return <Notice key={i} e={r.e} open={send} />
              }
            })}
            <Going chat={chat} />
          </div>
        </div>
        {doca && <WaitLine items={chat.waiting} />}
        {doca && <Dock tasks={chat.tasks} send={send} answer={answer} all={() => setDrawer(true)} drawer={drawer} />}
        {!doca && <WaitLine items={chat.waiting} />}
        <Composer chat={chat} send={send} stop={stop} news={news} toEnd={toEnd} retell={retell} drawer={doca && drawer} />
      </main>
      {(!doca || drawer) && (
        <Work tasks={chat.tasks} agenda={chat.agenda} analyses={chat.analyses} waiting={chat.waiting} send={send} answer={answer} closed={closed && !doca} drawer={doca} toggle={doca ? () => setDrawer(false) : chat.settings ? panel : undefined} />
      )}
      {remember && <MemoryView m={memory} refs={remember.refs} ask={ask} invalid={invalid} card={card} close={() => setRemember(null)} />}
      {setting && chat.settings && <SettingsView s={chat.settings} app={app} change={change} close={() => setSetting(false)} />}
    </div>
  )
}

const near = (el: HTMLElement) => el.scrollHeight - el.scrollTop - el.clientHeight < 40

/** Os três modos de leitura (`Reading`): `no-fim` segue o fim só se o operador estava nele; `sempre`
 * vai ao fim a cada coisa nova; `no-lugar` nunca anda sozinho. Fora do fim, o que chegou conta no
 * botão «N novas ↓». O texto que chega palavra por palavra é coisa nova, e a mensagem do próprio
 * operador sempre leva ao fim. `count` é quanto há na conversa (as linhas e o que está sendo escrito):
 * o que passa do que o operador viu no fim são as novas. */
function useReading(mode: string, shown: Item[], count: number, partial: Record<string, string>, live: Record<string, unknown>) {
  const talk = useRef<HTMLDivElement>(null)
  // Segue o fim: o operador está nele e não rolou para cima. Um bloco alto que o navegador só desenha
  // ao aparecer (content-visibility) cresce depois da rolagem e a afasta do fim sem ser o operador:
  // só rolar para cima deixa de seguir.
  const follow = useRef(true)
  const lastTop = useRef(0)
  // O operador mandou uma mensagem: quando ela aparecer (uma mensagem dele a mais na conversa), a
  // conversa vai ao fim, em qualquer modo.
  const mine = shown.filter((it) => it.k === 'mine').length
  const mines = useRef(mine)
  mines.current = mine
  const jump = useRef<number | null>(null)
  const seen = useRef(0)
  const counted = useRef(count)
  counted.current = count
  const modeRef = useRef(mode)
  modeRef.current = mode
  const [news, setNews] = useState(0)
  const end = useCallback(() => {
    const el = talk.current
    if (!el) return
    follow.current = true
    seen.current = counted.current
    setNews(0)
    // O que o navegador só desenha ao aparecer (content-visibility) cresce no caminho e afasta o fim:
    // vai de novo, quadro a quadro, até chegar, ou até o operador rolar para cima.
    let n = 0
    const go = () => {
      el.scrollTop = el.scrollHeight
      requestAnimationFrame(() => follow.current && !near(el) && n++ < 30 && go())
    }
    go()
  }, [])
  // Pelo tamanho, e não pela mensagem: um cartão ou os passos abertos crescem depois de chegar, e o
  // texto aparece aos poucos (`Paced`).
  useEffect(() => {
    const el = talk.current
    if (!el?.firstElementChild) return
    const grow = new ResizeObserver(() => {
      if (follow.current && modeRef.current !== 'no-lugar') el.scrollTop = el.scrollHeight
    })
    grow.observe(el.firstElementChild)
    return () => grow.disconnect()
  }, [])
  // Coisa nova: a linha que chegou, o pedaço de texto, o passo do pensamento. Seguir o fim é do
  // observador de tamanho, que roda depois de o navegador entregar a rolagem do operador: rolar aqui,
  // na hora em que a mensagem chega, desfaria a rolagem para cima que ainda não virou evento.
  useLayoutEffect(() => {
    const el = talk.current
    if (!el) return
    if (jump.current !== null && mine > jump.current) {
      jump.current = null
      return end()
    }
    if (mode === 'sempre') return end()
    if (follow.current && mode === 'no-fim') {
      seen.current = counted.current
      return
    }
    // Parado: o que chegou fica abaixo e entra no botão, se ficou fora da vista.
    if (!near(el)) setNews(Math.max(1, counted.current - seen.current))
    else seen.current = counted.current
  }, [shown, partial, live, mode, end, mine])
  const scroll = useCallback((e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget
    if (near(el)) {
      follow.current = true
      seen.current = counted.current
      setNews(0)
    } else if (el.scrollTop < lastTop.current) follow.current = false
    lastTop.current = el.scrollTop
  }, [])
  const sent = useCallback(() => {
    jump.current = mines.current
  }, [])
  return { talk, sent, scroll, news, toEnd: end }
}

/** O pensamento do turno em andamento, por frente: «Pensando», o relógio e os últimos passos em
 * palavras de trabalho; quando o texto começa, ele toma o lugar. Com mais de uma frente (ou uma que
 * não é a do último turno mostrado), o nome dela vem antes. */
function Going({ chat }: { chat: Chat }) {
  const going = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])].sort()
  useTick(Object.keys(chat.live).length > 0)
  // Enquanto a análise de uma frente roda, a caixa dela mostra o que se faz: o «Pensando» não repete.
  const analyzing = new Set(Object.values(chat.tasks).flatMap((t) => (t.kind === 'analise' && t.state === 'rodando' ? [t.ws ?? ''] : [])))
  if (going.length === 0) {
    return chat.busy && analyzing.size === 0 ? (
      <div className="think live" data-testid="live">
        <p className="think-head">
          <Icon n="pensar" size={14} />
          Pensando…
        </p>
      </div>
    ) : null
  }
  return going.map((ws) => {
    const live = chat.live[ws]
    return (
      <div key={ws} className="going">
        {(going.length > 1 || ws !== chat.turnWs) && <p className="going-ws">→ {ws}</p>}
        {chat.partial[ws] || !live ? (
          <Paced text={chat.partial[ws] ?? ''} className="text partial" testId="partial" />
        ) : analyzing.has(ws) ? null : (
          <div className="think live" data-testid="live">
            <p className="think-head">
              <Icon n="pensar" size={14} />
              Pensando
              <span className="think-time">{Math.round((Date.now() - live.since) / 1000)} s</span>
            </p>
            <ol>
              {(live.tools.length ? live.tools.slice(-4) : [live.line]).map((t, i, all) => (
                <li key={i} className={i === all.length - 1 ? 'last' : ''}>
                  {t}
                </li>
              ))}
            </ol>
          </div>
        )}
      </div>
    )
  })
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

const the = (kind: string) => (kind === 'pesquisa' ? 'à pesquisa' : kind === 'trabalho' ? 'ao trabalho' : 'à tarefa')

/** A conversa de uma tarefa: o que ela é, o pedido que o leme fez (fechado), o plano inteiro, as
 * fontes, os arquivos, os PRs e o resultado no tema de leitura. O estado e o texto seguem o painel: o
 * trabalho respondido volta a rodar e termina com a conversa aberta. */
function TaskCard({ task, live, back, answer }: { task: Opened; live?: Task; back: () => void; answer: (id: string, text: string) => void }) {
  const state = live?.state ?? task.state
  const text = live?.text ?? task.text
  return (
    <section className="opened" data-testid="tarefa-aberta">
      <button className="back" onClick={back}>
        ← conversa principal
      </button>
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[task.kind] ?? 'trabalho'} size={18} />
        </span>
        <div>
          <p className="o-kind">{[task.kind, live?.ws, live?.place].filter(Boolean).join(' · ')}</p>
          <h2>{task.title}</h2>
          <p className="o-meta">
            <span className={`state-pill ${css(state)}`}>{state}</span>
            {live && [live.since, live.cost !== null ? `US$ ${live.cost.toFixed(2).replace('.', ',')}` : ''].filter(Boolean).join(' · ')}
          </p>
        </div>
      </header>
      {task.question && task.question !== task.title && (
        <details className="brief">
          <summary>o que o leme pediu {the(task.kind)}</summary>
          <p className="question">{task.question}</p>
        </details>
      )}
      {live && (
        <>
          <Steps plan={live.plan} />
          <SourceTiles list={live.sources} />
          <Diff files={live.files} max={live.files.length} />
          <PrList prs={live.prs} max={live.prs.length} />
        </>
      )}
      {state === 'rodando' ? live?.progress && <p className="o-now">{live.progress}</p> : <Markdown text={text} className="result" testId="resultado" />}
      {live && <Said told={live.told} over={ended(live)} />}
      {state === ASKS && (
        <>
          {live && live.options.length > 0 && (
            <p className="opts">
              {live.options.map((o, i) => (
                <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => answer(live.id, o)}>
                  {o}
                </button>
              ))}
            </p>
          )}
          <p className="asks" data-testid="responda">
            Responda aqui embaixo: o leme leva a sua resposta e o trabalho continua.
          </p>
        </>
      )}
    </section>
  )
}

/** Um item da conversa como veio do núcleo, desenhado de novo só quando ele muda. */
const Entry = memo(function Entry({
  it,
  decide,
  send,
  recall,
  invalid,
}: {
  it: Item
  decide: (id: number, c: Choice, text?: string) => void
  send: (text: string) => void
  recall: (refs: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
}) {
  switch (it.k) {
    case 'mine':
      return (
        <div className="mine">
          {it.images.length > 0 && (
            <div className="thumbs">
              {it.images.map((id, i) => (
                <Thumb key={id} id={id} n={i + 1} />
              ))}
            </div>
          )}
          {it.text && <p>{it.text}</p>}
        </div>
      )
    case 'route':
      // A conversa trocou de frente sem o operador pedir: a linha se destaca e oferece voltar.
      return it.back ? (
        <p className="route switched">
          {it.line}
          <button className="chip" data-testid="voltar" onClick={() => send(`/mover ${it.back}`)}>
            voltar para {it.back}
          </button>
        </p>
      ) : (
        <p className="route">{it.line}</p>
      )
    case 'text':
      return <Reply text={it.text} />
    case 'done':
      return <Think turn={it.turn} recall={recall} />
    case 'card':
      return <Card p={it.p} decided={it.decided} edited={it.edited} decide={decide} />
    case 'event':
      return null
    case 'note':
      return <p className={`note ${it.level}`}>{it.text}</p>
    case 'kept':
      return <Kept id={it.id} text={it.text} invalid={invalid} />
  }
})

/** A linha do que o leme guardou, com o «desfazer», que marca o fato como «não vale mais» (o mesmo da
 * tela de memória) e risca o texto. */
// ponytail: o «desfeito» é só desta tela; reaberta, a linha volta com o «desfazer», e desfazer de novo não muda nada.
function Kept({ id, text, invalid }: { id: number; text: string; invalid: (memo: Memo, back: boolean) => void }) {
  const [undone, setUndone] = useState(false)
  return (
    <p className="note kept" data-testid="guardado">
      {undone ? (
        <>
          desfeito: <s>{text}</s>
        </>
      ) : (
        <>
          guardei na memória: {text}{' '}
          <button
            className="ghost undo"
            onClick={() => {
              invalid({ kind: 'fato', id: String(id) }, false)
              setUndone(true)
            }}
          >
            desfazer
          </button>
        </>
      )}
    </p>
  )
}

/** A resposta do cérebro em markdown, no tema de leitura (`markdown.ts`), desenhada de novo só quando
 * o texto muda. */
export const Markdown = memo(function Markdown({ text, className = 'text', testId }: { text: string; className?: string; testId?: string }) {
  return <div className={`${className} md`} data-testid={testId} dangerouslySetInnerHTML={{ __html: render(text) }} />
})

/** O pensamento de um turno que acabou, fechado numa linha («o que fez · quanto levou · quanto
 * custou»), que abre com um clique nos passos em palavras de trabalho. O «lembrou N», que o núcleo
 * põe no começo da linha quando a resposta usou a memória, abre na tela de memória o que pesou nela. */
function Think({ turn, recall }: { turn: Turn; recall: (refs: Memo[]) => void }) {
  const [first, ...rest] = turn.line.split(' · ')
  const line =
    turn.memory.length === 0 ? (
      turn.line
    ) : (
      <>
        <button
          className="recalled"
          data-testid="lembrou"
          title="O que a memória trouxe para esta resposta"
          onClick={(e) => {
            e.preventDefault()
            e.stopPropagation()
            recall(turn.memory)
          }}
        >
          {first}
        </button>
        {rest.map((p) => ` · ${p}`).join('')}
      </>
    )
  return (
    <div className="done think">
      {turn.tools.length > 0 ? (
        <details>
          <summary>
            <Icon n="pensar" size={13} />
            {line}
          </summary>
          <ol>
            {turn.tools.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
          </ol>
        </details>
      ) : (
        <p className="think-head">
          <Icon n="pensar" size={13} />
          {line}
        </p>
      )}
      {turn.interrupted && <p>(interrompido)</p>}
      {turn.contaminated && <p className="warn taint">⚠ turno contaminado: entrou texto de terceiros</p>}
      {turn.error && <p className="warn">erro: {turn.error}</p>}
    </div>
  )
}

/** Um aviso ruim de um PR (o resto é o que está em ordem). */
const bad = (check: string) => /vermelho|mudanças pedidas|com conflito|sem aprovação/.test(check)

/** O cartão da proposta: o destino e o texto exatos, o nível, o porquê, a alternativa, o que foi
 * conferido e a decisão. Os botões fazem o mesmo que Enter, `x`, `e` e, num card, `q <quadro>` na
 * caixa de mensagem. */
function Card({ p, decided, edited, decide }: { p: Proposal; decided: Decided | null; edited: boolean; decide: (id: number, c: Choice, text?: string) => void }) {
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
    <article className={`proposal ${p.tier.toLowerCase()} ${decided?.status ?? 'pendente'}`} data-testid={`proposta-${p.id}`}>
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[p.kind] ?? 'envio'} size={14} />
        </span>
        <strong>{p.title}</strong>
        <span className="tier">
          {p.tier} · {TIER[p.tier] ?? ''}
        </span>
      </header>
      <dl>
        <dt>para</dt>
        <dd className="to">{p.to}</dd>
        {p.rationale && (
          <>
            <dt>por quê</dt>
            <dd className="why">{p.rationale}</dd>
          </>
        )}
        {p.alt && (
          <>
            <dt>outra opção</dt>
            <dd className="alt">{p.alt}</dd>
          </>
        )}
      </dl>
      {p.checks.length > 0 && (
        <ul className="checks">
          {p.checks.map((c) => (
            <li key={c} className={bad(c) ? 'bad' : ''}>
              <Icon n={bad(c) ? 'alerta' : 'check'} size={13} />
              {c}
            </li>
          ))}
        </ul>
      )}
      {draft === null ? (
        <blockquote className="exact">{p.text}</blockquote>
      ) : (
        <textarea className="exact" aria-label="texto da proposta" value={draft} rows={2} onChange={(e) => setDraft(e.target.value)} />
      )}
      {p.detail && (
        <details className="ids">
          <summary>detalhes</summary>
          <p>{p.detail}</p>
        </details>
      )}
      {p.contaminated && <p className="warn">⚠ turno contaminado: entrou texto de terceiros neste turno</p>}
      <footer>
        {!open && (
          <span className={`result ${decided.status}`} data-testid="decisao">
            {decided.line}
          </span>
        )}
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
              className="confirm"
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
                className="confirm"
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
            <button className="ghost" onClick={() => decide(p.id, 'refuse')}>
              Recusar <kbd>x</kbd>
            </button>
            {edited && <span className="edited">editado · pede o Enter de novo</span>}
            {p.confirm && <span className="hint">Enter sozinho não aprova</span>}
          </>
        )}
        {open && !p.needs_enter && <span className="hint">roda direto</span>}
      </footer>
    </article>
  )
}

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela, que aparece acima da caixa); vazia, decide o cartão que espera, como na TUI.
 * Shift+Enter quebra a linha; Esc limpa o que se escreve ou, com a caixa vazia, para os turnos em
 * andamento. «A fundo» manda a mensagem como pesquisa (`/fundo`). */
function Composer({ chat, send, stop, news, toEnd, retell, drawer }: { drawer: boolean; chat: Chat; send: (t: string, images?: Pasted[]) => void; stop: () => void; news: number; toEnd: () => void; retell: (id: string, n: number, text?: string) => void }) {
  const [text, setText] = useState('')
  const [deep, setDeep] = useState(false)
  const [pics, setPics] = useState<Picked[]>([])
  const file = useRef<HTMLInputElement>(null)
  const go = () => {
    // Enter na caixa vazia também vai: é o Enter que aprova o cartão que espera.
    send(deep && !text.startsWith('/') ? `/fundo ${text}`.trimEnd() : text, pics.map(({ media_type, data }) => ({ media_type, data })))
    setText('')
    setPics([])
    setDeep(false)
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
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      go()
    } else if (e.key === 'Escape') {
      // Um Esc, uma coisa: com a gaveta aberta ele só a fecha (a janela cuida disso), sem parar o trabalho nem apagar o rascunho.
      if (drawer) return
      if (chat.busy && !text) stop()
      else setText('')
    }
  }
  const q = chat.queue
  // Na conversa de uma pesquisa ou de um trabalho que roda, a caixa diz a ele, na próxima pausa; a
  // fila do que ele ainda não leu fica acima dela.
  const live = chat.task ? chat.tasks[chat.task.id] : undefined
  const telling = live?.state === 'rodando' && (live.kind === 'pesquisa' || live.kind === 'trabalho')
  const to = live?.kind === 'pesquisa' ? 'à pesquisa' : 'ao trabalho'
  const hint = telling ? `Dizer ${to} · vai na próxima pausa` : live?.state === ASKS ? `Responder ${to}` : 'Mensagem para o leme'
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
          {q.length} na fila de {[...new Set(q.map((x) => x.ws))].join(' e ')} · «{q[0].text}» sai quando a resposta de lá terminar
        </p>
      )}
      {live && <ToldQueue t={live} retell={retell} />}
      <div className="box" onDragOver={(e) => e.preventDefault()} onDrop={drop}>
        {pics.length > 0 && (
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
        <textarea aria-label="mensagem" placeholder={hint} value={text} rows={1} onChange={(e) => setText(e.target.value)} onKeyDown={key} onPaste={paste} autoFocus />
        <div className="tools">
          <button className="ghost attach" aria-label="Anexar imagem" title="Anexar imagem (ou cole com Ctrl+V, ou arraste)" onClick={() => file.current?.click()}>
            <Icon n="imagem" size={15} />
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
          {!telling && (
            <button className={`toggle ${deep ? 'on' : ''}`} aria-pressed={deep} onClick={() => setDeep(!deep)}>
              <Icon n="fundo" size={13} />A fundo
            </button>
          )}
          <span className="keys">Enter envia · Shift+Enter quebra a linha · o chat nunca trava</span>
          {chat.busy && (
            <button className="ghost" onClick={stop}>
              Parar <kbd>Esc</kbd>
            </button>
          )}
          <button className="primary send" aria-label="Enviar" onClick={go} disabled={!text.trim() && !pics.length}>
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
