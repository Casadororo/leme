// O painel da direita: as tarefas que o leme começou, um tipo de item só (a pesquisa, o trabalho num
// repositório, e o card, a mensagem e o merge aprovados). O núcleo decide o estado de cada uma; aqui
// só se ordena pelo que pede o operador e se decide quanto cabe: até 6 tarefas, uma lista; acima
// disso, grupos com teto (o que precisa de você no topo, o que roda por frente, o que terminou e o que
// parou fechado). Um clique abre o detalhe e o texto longo;
// «responder», «abrir» e «parar» mandam ao núcleo a linha que ele deu. Embaixo, as ordens agendadas e
// os lembretes, com quando rodam e o «cancelar», e as análises nas pastas dos repositórios, com
// «retomar» e «encerrar». Recolhido (o botão do topo ou Ctrl+B), vira uma faixa
// fina que ainda conta, em âmbar, o que precisa de você.
import { useEffect, useRef, useState } from 'react'
import { Icon } from './icons'
import { ASKS, Summary, TaskButtons, css, ended, named, rank, sub } from './pieces'
import type { Scheduled } from './protocol/Scheduled'
import type { SessionRow } from './protocol/SessionRow'
import type { Task } from './protocol/Task'
import type { Waiting } from './protocol/Waiting'
import { WaitPanel } from './Waiting'
import './work.css'

/** Até quantas tarefas o painel é uma lista só. */
const FEW = 6

/** O cabeçalho conta só o que está rodando ou precisa do operador. */
function head(tasks: Task[]): string {
  const n = (s: string) => tasks.filter((t) => t.state === s).length
  const parts = [`${n('rodando')} rodando`, `${n(ASKS)} precisa de você`].filter((p) => !p.startsWith('0 '))
  return parts.length ? parts.join(' · ') : 'nada rodando'
}

type Props = {
  tasks: Record<string, Task>
  agenda: Scheduled[]
  analyses: SessionRow[]
  waiting: Waiting[]
  send: (line: string) => void
  answer: (id: string, text: string) => void
  closed: boolean
  /** Na Doca o painel é uma gaveta: o mesmo conteúdo, e o botão do cabeçalho a fecha. */
  drawer?: boolean
  /** Sem valor até as configurações chegarem do núcleo: antes delas, recolher não teria o que gravar. */
  toggle?: () => void
}

/** A gaveta da Doca: ao abrir, o foco vai para ela; ao fechar, volta para onde estava (o contador, ou a caixa de mensagem
 * quando veio do Ctrl+B). Na janela estreita, em que ela cobre a conversa, o Tab não sai dela. */
function useDrawer(on: boolean) {
  const ref = useRef<HTMLElement>(null)
  useEffect(() => {
    if (!on) return
    const back = document.activeElement as HTMLElement | null
    const el = ref.current
    el?.focus()
    const trap = (e: globalThis.KeyboardEvent) => {
      if (e.key !== 'Tab' || !el || !window.matchMedia('(max-width: 899px)').matches) return
      const f = Array.from(el.querySelectorAll<HTMLElement>('button:not([disabled]), a[href], input, select, textarea')).filter((x) => x.offsetParent !== null)
      if (!f.length) return
      const [first, last] = [f[0], f[f.length - 1]]
      const at = document.activeElement
      if (!el.contains(at) || (e.shiftKey && (at === first || at === el))) {
        e.preventDefault()
        ;(e.shiftKey ? last : first).focus()
      } else if (!e.shiftKey && at === last) {
        e.preventDefault()
        first.focus()
      }
    }
    document.addEventListener('keydown', trap)
    return () => {
      document.removeEventListener('keydown', trap)
      if (back && back !== document.body && document.contains(back)) back.focus()
      else document.querySelector<HTMLElement>('.composer textarea')?.focus()
    }
  }, [on])
  return ref
}

export default function Work({ tasks, agenda, analyses, waiting, send, answer, closed, drawer, toggle }: Props) {
  const drawerRef = useDrawer(!!drawer)
  const [shown, setShown] = useState<string | null>(null)
  const [more, setMore] = useState<Record<string, boolean>>({})
  if (closed) {
    const asks = Object.values(tasks).filter((t) => t.state === ASKS).length
    return (
      <aside className="work strip" data-testid="tarefas-recolhidas">
        <button aria-label="Abrir as tarefas (Ctrl+B)" title="Abrir as tarefas (Ctrl+B)" onClick={toggle}>
          <Icon n="painel" size={16} />
          {asks > 0 && (
            <span className="att" data-testid="recolhidas-precisa" title={`${asks} ${asks === 1 ? 'precisa' : 'precisam'} de você`}>
              {asks}
            </span>
          )}
          <span className="strip-label">Tarefas</span>
        </button>
      </aside>
    )
  }
  const fold = (
    <button className="ghost fold" aria-label={drawer ? 'Fechar a gaveta (Ctrl+B)' : 'Recolher as tarefas (Ctrl+B)'} title={drawer ? 'Fechar a gaveta (Ctrl+B)' : 'Recolher as tarefas (Ctrl+B)'} onClick={toggle} disabled={!toggle}>
      <Icon n={drawer ? 'x' : 'painel'} size={15} />
    </button>
  )
  // A análise conta no cabeçalho, mas não tem linha aqui: a caixa dela está na conversa, e a seção «Análises» a lista.
  const list = Object.values(tasks)
    .filter((t) => t.kind !== 'analise')
    .sort((a, b) => rank(a) - rank(b) || b.started_at - a.started_at)
  const grouped = list.length > FEW
  const row = (t: Task, rich = false) => (
    <Row key={t.id} t={t} on={shown === t.id} toggle={() => setShown(shown === t.id ? null : t.id)} rich={rich} grouped={grouped} send={send} answer={answer} />
  )
  const all = (key: string) => more[key] || false
  const open = (key: string) => setMore({ ...more, [key]: !more[key] })
  const plus = (key: string, n: number, label: string) =>
    n > 0 && (
      <li>
        <button className="link more" aria-expanded={all(key)} onClick={() => open(key)}>
          {all(key) ? 'mostrar menos' : label}
        </button>
      </li>
    )
  if (!grouped) {
    return (
      <aside ref={drawerRef} tabIndex={drawer ? -1 : undefined} className={`work ${drawer ? 'drawer' : ''}`} data-testid="tarefas">
        <header>
          <strong>Tarefas</strong>
          <span data-testid="tarefas-conta">{head(Object.values(tasks))}</span>
          {fold}
        </header>
        <ul>{list.map((t) => row(t, t.state === ASKS))}</ul>
        <WaitPanel items={waiting} />
        <Analyses items={analyses} send={send} />
        <Agenda items={agenda} send={send} />
      </aside>
    )
  }
  const asks = list.filter((t) => t.state === ASKS)
  const running = list.filter((t) => t.state === 'rodando')
  const done = list.filter((t) => t.state === 'pronto' || t.state === 'sem conclusão').sort((a, b) => (b.ended_at ?? 0) - (a.ended_at ?? 0))
  const stopped = list.filter((t) => t.state === 'falhou' || t.state === 'parado')
  const today = new Date().setHours(0, 0, 0, 0)
  // Com mais de 5 rodando, por frente: 2 de cada e o resto no «+N em X».
  const fronts = [...new Set(running.map((t) => t.ws ?? 'geral'))]
  return (
    <aside ref={drawerRef} tabIndex={drawer ? -1 : undefined} className={`work grouped ${drawer ? 'drawer' : ''}`} data-testid="tarefas">
      <header>
        <strong>Tarefas</strong>
        <span data-testid="tarefas-conta">{head(Object.values(tasks))}</span>
        {fold}
      </header>
      {asks.length > 0 && (
        <section className="pgroup att" data-testid="grupo-precisa">
          <h4>
            Precisa de você <span>{asks.length}</span>
          </h4>
          <ul>{asks.map((t) => row(t, true))}</ul>
        </section>
      )}
      {running.length > 0 && (
        <section className="pgroup" data-testid="grupo-rodando">
          <h4>
            Rodando <span>{running.length}</span>
          </h4>
          {running.length <= 5 ? (
            <ul>{running.map((t) => row(t))}</ul>
          ) : (
            fronts.map((ws) => {
              const of = running.filter((t) => (t.ws ?? 'geral') === ws)
              const key = `ws:${ws}`
              return (
                <div key={ws} className="pfront">
                  <h5>
                    <span className="fdot" />
                    {ws} <span>{of.length}</span>
                  </h5>
                  <ul>
                    {(all(key) ? of : of.slice(0, 2)).map((t) => row(t))}
                    {plus(key, of.length - 2, `+${of.length - 2} em ${ws}`)}
                  </ul>
                </div>
              )
            })
          )}
        </section>
      )}
      {done.length > 0 && (
        <section className="pgroup" data-testid="grupo-terminado">
          <h4>
            {done.every((t) => (t.ended_at ?? 0) >= today) ? 'Terminado hoje' : 'Terminado'} <span>{done.length}</span>
          </h4>
          <ul>
            {(all('done') ? done : done.slice(0, 3)).map((t) => row(t))}
            {plus('done', done.length - 3, `+${done.length - 3}`)}
          </ul>
        </section>
      )}
      {stopped.length > 0 && (
        <section className="pgroup" data-testid="grupo-parou">
          <button className="pg-fold" aria-expanded={all('stopped')} onClick={() => open('stopped')}>
            <Icon n="seta" size={12} />
            Parou <span>{stopped.length}</span>
          </button>
          {all('stopped') && <ul>{stopped.map((t) => row(t))}</ul>}
        </section>
      )}
      <WaitPanel items={waiting} />
      <Analyses items={analyses} send={send} />
      <Agenda items={agenda} send={send} />
    </aside>
  )
}

/** As análises nas pastas dos repositórios: o assunto, onde, o estado («trabalhando agora», «ativa ·
 * há 2 min», «parada há 40 min») e o custo, com «retomar» na parada e «encerrar», que mandam ao
 * núcleo a linha que ele deu. */
function Analyses({ items, send }: { items: SessionRow[]; send: (line: string) => void }) {
  if (items.length === 0) return null
  return (
    <section className="pgroup agenda" data-testid="analises">
      <h4>
        Análises <span>{items.length}</span>
      </h4>
      <ul>
        {items.map((s) => (
          <li key={s.id} className="sched" data-testid={`analise-${s.id}`}>
            <p className="s-head">
              <Icon n="tabela" size={13} />
              <span className="title">{s.subject}</span>
              {s.resume && (
                <button className="link" aria-label={`Retomar ${s.subject}`} onClick={() => send(s.resume!)}>
                  retomar
                </button>
              )}
              <button className="link" aria-label={`Encerrar ${s.subject}`} onClick={() => send(s.close)}>
                encerrar
              </button>
            </p>
            <p className="where">{s.place}</p>
            <p className="where" data-testid={`analise-estado-${s.id}`}>
              {[s.state, s.cost].filter(Boolean).join(' · ')}
            </p>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** Quantas ordens agendadas aparecem antes do «+N». */
const SOME = 4

/** As ordens agendadas e os lembretes, a próxima primeiro: o nome, quando roda, a próxima vez (ou
 * «rodando agora») e a última, e o «cancelar», que manda ao núcleo a linha que ele deu. */
function Agenda({ items, send }: { items: Scheduled[]; send: (line: string) => void }) {
  const [all, setAll] = useState(false)
  if (items.length === 0) return null
  return (
    <section className="pgroup agenda" data-testid="agendado">
      <h4>
        Agendado <span>{items.length}</span>
      </h4>
      <ul>
        {(all ? items : items.slice(0, SOME)).map((s) => (
          <li key={s.id} className="sched" data-testid={`agendada-${s.id}`}>
            <p className="s-head">
              <Icon n={s.kind === 'lembrete' ? 'relogio' : 'pesquisa'} size={13} />
              <span className="title">{s.title}</span>
              <button className="link" aria-label={`Cancelar ${s.title}`} onClick={() => send(s.cancel)}>
                cancelar
              </button>
            </p>
            <p className="where">{[s.when, s.ws].filter(Boolean).join(' · ')}</p>
            {(s.running || s.next || s.last) && (
              <p className="where">{s.running ? 'rodando agora' : [s.next, s.last && `última ${s.last}`].filter(Boolean).join(' · ')}</p>
            )}
          </li>
        ))}
        {items.length > SOME && (
          <li>
            <button className="link more" aria-expanded={all} onClick={() => setAll(!all)}>
              {all ? 'mostrar menos' : `+${items.length - SOME}`}
            </button>
          </li>
        )}
      </ul>
    </section>
  )
}

type RowProps = { t: Task; on: boolean; toggle: () => void; rich: boolean; grouped: boolean; send: (l: string) => void; answer: (id: string, text: string) => void }

/** Uma tarefa no painel: o título e o estado, onde roda e a linha de agora (o passo, a pergunta ou o
 * resultado). A que precisa de você vem rica: a pergunta inteira e as opções para responder dali. Nos
 * grupos, a linha é curta (o título, o estado e a linha de agora) e o resto aparece ao abri-la. */
function Row({ t, on, toggle, rich, grouped, send, answer }: RowProps) {
  const asks = t.state === ASKS
  const full = !grouped || rich || on
  return (
    <li className={`task ${css(t.state)}`} data-testid={`tarefa-${t.id}`}>
      <button aria-expanded={on} onClick={toggle}>
        <span className="dot" aria-hidden />
        <span className="title">{t.title}</span>
        <span className="state">{named(t.kind, t.state)}</span>
      </button>
      {full && <p className="where">{[t.kind, t.place, t.ws, t.since].filter(Boolean).join(' · ')}</p>}
      {t.progress && !ended(t) && !asks && <p className="progress">{t.progress}</p>}
      {t.summary && (asks ? <Summary className="summary question" text={t.summary} /> : <p className="summary">{t.summary}</p>)}
      {!t.summary && ended(t) && <p className="summary">{sub(t)}</p>}
      <TaskButtons t={t} send={send} answer={answer} opts={rich} actions={full} />
      {on && (
        <div className="detail">
          {t.detail.map((d, i) => (
            <p key={i}>{d}</p>
          ))}
          {t.text ? <blockquote>{t.text}</blockquote> : <p className="none">sem texto ainda</p>}
        </div>
      )}
    </li>
  )
}
