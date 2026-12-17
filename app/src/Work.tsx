// O painel da direita: as tarefas que o leme começou, um tipo de item só (a pesquisa, o trabalho num
// repositório, e o card, a mensagem e o merge aprovados). O núcleo decide o estado de cada uma; aqui
// só se ordena pelo que pede o operador e se decide quanto cabe: até 6 tarefas, uma lista; acima
// disso, grupos com teto (o que precisa de você no topo, o que roda por frente, o que terminou, os
// PRs do dia num resumo e o que parou fechado). Um clique abre o detalhe e o texto longo;
// «responder», «abrir» e «parar» mandam ao núcleo a linha que ele deu. Embaixo, as ordens agendadas e
// os lembretes, com quando rodam e o «cancelar», e as análises nas pastas dos repositórios, com
// «retomar» e «encerrar». Recolhido (o botão do topo ou Ctrl+B), vira uma faixa
// fina que ainda conta, em âmbar, o que precisa de você.
import { Fragment, useState } from 'react'
import { Icon } from './icons'
import { ASKS, OpenLink, css, ended, prRank, rank, sub } from './pieces'
import type { Pr } from './protocol/Pr'
import type { Scheduled } from './protocol/Scheduled'
import type { SessionRow } from './protocol/SessionRow'
import type { Task } from './protocol/Task'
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
  send: (line: string) => void
  answer: (id: string, text: string) => void
  closed: boolean
  /** Sem valor até as configurações chegarem do núcleo: antes delas, recolher não teria o que gravar. */
  toggle?: () => void
}

export default function Work({ tasks, agenda, analyses, send, answer, closed, toggle }: Props) {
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
    <button className="ghost fold" aria-label="Recolher as tarefas (Ctrl+B)" title="Recolher as tarefas (Ctrl+B)" onClick={toggle} disabled={!toggle}>
      <Icon n="painel" size={15} />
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
      <aside className="work" data-testid="tarefas">
        <header>
          <strong>Tarefas</strong>
          <span data-testid="tarefas-conta">{head(Object.values(tasks))}</span>
          {fold}
        </header>
        <ul>{list.map((t) => row(t, t.state === ASKS))}</ul>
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
  const prs = [...new Map(list.flatMap((t) => t.prs).map((p) => [p.name, p])).values()]
  return (
    <aside className="work grouped" data-testid="tarefas">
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
      {prs.length > 0 && (
        <section className="pgroup" data-testid="grupo-prs">
          <h4>
            PRs de hoje <span>{prs.length}</span>
          </h4>
          <Digest prs={prs} />
          <ul className="prs">
            {[...prs]
              .sort((a, b) => prRank(a) - prRank(b))
              .slice(0, all('prs') ? prs.length : 4)
              .map((p) => (
                <li key={p.name} className="prrow">
                  <Icon n="merge" size={13} />
                  <b>{p.name}</b>
                  <span className="pr-title">{p.title}</span>
                  <span className={`pr-state ${css(p.state)}`}>{p.state}</span>
                </li>
              ))}
            {plus('prs', prs.length - 4, `+${prs.length - 4} PRs`)}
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

/** Como se diz cada estado de PR no resumo, com o número. */
const SAID: [string, string, string][] = [
  ['mergeado', 'mergeado', 'mergeados'],
  ['em revisão', 'em revisão', 'em revisão'],
  ['aberto', 'aberto', 'abertos'],
  ['CI vermelho', 'com CI vermelho', 'com CI vermelho'],
  ['fechado', 'fechado', 'fechados'],
]

/** O resumo dos PRs do dia: «16 mergeados · 7 em revisão · 3 abertos · 4 com CI vermelho». */
function Digest({ prs }: { prs: Pr[] }) {
  const parts = SAID.flatMap(([state, one, many]) => {
    const n = prs.filter((p) => p.state === state).length
    return n ? [{ state, text: `${n} ${n === 1 ? one : many}` }] : []
  })
  return (
    <p className="pr-digest" data-testid="prs-resumo">
      {parts.map((p, i) => (
        <Fragment key={p.state}>
          {i > 0 && ' · '}
          <span className={`pr-state ${css(p.state)}`}>{p.text}</span>
        </Fragment>
      ))}
    </p>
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
        <span className="state">{t.state}</span>
      </button>
      {full && <p className="where">{[t.kind, t.place, t.ws, t.since].filter(Boolean).join(' · ')}</p>}
      {t.progress && !ended(t) && !asks && <p className="progress">{t.progress}</p>}
      {t.summary && <p className={asks ? 'summary question' : 'summary'}>{t.summary}</p>}
      {!t.summary && ended(t) && <p className="summary">{sub(t)}</p>}
      {rich && asks && t.options.length > 0 && (
        <p className="opts">
          {t.options.map((o, i) => (
            <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => answer(t.id, o)}>
              {o}
            </button>
          ))}
        </p>
      )}
      {(t.open || t.stop || t.link) && full && (
        <p className="actions">
          {t.link && <OpenLink l={t.link} />}
          {t.open && (
            <button className="open" onClick={() => send(t.open!)}>
              {asks ? 'responder' : 'abrir'}
            </button>
          )}
          {t.stop && (
            <button className="stop" onClick={() => send(t.stop!)}>
              parar
            </button>
          )}
        </p>
      )}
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
