// A barra ao lado da conversa: o que espera você, o que anda e o que saiu hoje. Uma linha por coisa, e o detalhe na
// ficha. Até dois trabalhos rodando, a linha deles fica aberta, com os passos; larga (Ctrl+B), cada linha diz o que
// faz agora ou como terminou. Embaixo, as portas dos painéis. O núcleo decide o estado; aqui só a ordem e quanto cabe.
// A barra da janela (`Bar`), no alto, leva o nome, a frente e o botão que alarga a lateral.
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Now, Sources, Steps } from './details'
import { Icon } from './icons'
import { Helm, Mark } from './Mark'
import type { Goto } from './notify'
import { ended, later, named, sub, useTick } from './pieces'
import type { Linked } from './protocol/Linked'
import type { Scheduled } from './protocol/Scheduled'
import type { SessionRow } from './protocol/SessionRow'
import type { Task } from './protocol/Task'
import { DAY, elapsed, few, fit, look, over, room, running, since, type Need } from './tasks'
import './sidebar.css'

export type Side = 'memoria' | 'config' | 'prs'

type Props = {
  tasks: Record<string, Task>
  needs: Need[]
  agenda: Scheduled[]
  analyses: SessionRow[]
  /** Os que pedem ação: é a conta da porta. */
  prs: number
  /** Há algum PR para ver. */
  pulls: boolean
  /** O que dizer com nada em andamento. */
  idle: string
  /** O botão da atualização do app, quando há versão nova. */
  update: ReactNode
  opened: string | null
  wide: boolean
  panel: Side | null
  show: (p: Side) => void
  open: (t: Task) => void
  go: (to: Goto) => void
  send: (line: string) => void
  dismiss: (id: string) => void
}

/** Quantas ordens agendadas aparecem antes do «Mostrar as N». */
const SOON = 3

function useHeight() {
  const [h, set] = useState(innerHeight)
  useEffect(() => {
    const on = () => set(innerHeight)
    addEventListener('resize', on)
    return () => removeEventListener('resize', on)
  }, [])
  return h
}

export default function Sidebar({ tasks, needs, agenda, analyses, prs, pulls, idle, update, opened, wide, panel, show, open, go, send, dismiss }: Props) {
  const height = useHeight()
  const [all, setAll] = useState<Record<string, boolean>>({})
  const now = Date.now()
  const run = running(tasks)
  const done = over(tasks, now)
  const busy = analyses.filter((s) => s.busy)
  // A que parou há dias não é de hoje: fica à mão, para retomar ou encerrar, com o nome certo.
  const [still, old] = [true, false].map((today) => analyses.filter((s) => !s.busy && now - s.last_at < DAY === today))
  useTick(run.length > 0, 5000)
  const soon = all.soon || agenda.length <= SOON + 1 ? agenda : agenda.slice(0, SOON)
  const going = run.length + busy.length + agenda.length
  const open1 = few(run.length)
  const cap = room(height, wide, run.length + busy.length, soon.length, needs.length)
  const cut = done.length + still.length > cap + 1
  const shown = all.done || !cut ? done : fit(done, cap)
  const more = (key: string, n: number) => (
    <button className="ghost" aria-expanded={!!all[key]} onClick={() => setAll({ ...all, [key]: !all[key] })}>
      {all[key] ? 'Mostrar menos' : `Mostrar as ${n}`}
    </button>
  )
  // Nasce da mensagem só quem acabou de chegar: a linha que o limite da lista escondia já existia.
  const known = useRef(new Set<string>())
  useEffect(() => void [...Object.keys(tasks), ...agenda.map((s) => s.id)].forEach((id) => known.current.add(id)))
  const born = (x: Task | Scheduled) => (known.current.has(x.id) ? undefined : (x.from ?? undefined))
  const row = (t: Task, rest: { more?: 'agora' | 'tudo'; sum?: boolean }) => <Row key={t.id} t={t} from={born(t)} on={opened === t.id} now={now} open={open} send={send} {...rest} />
  return (
    <nav className={`lateral ${wide ? 'larga' : ''}`} aria-label="o seu trabalho" data-testid="lateral">
      <div className="rola" data-rola>
        {needs.length > 0 && (
          <section className="precisa" data-testid="grupo-precisa">
            <h3>Precisa de você</h3>
            {needs.map((x) => (
              <article key={`${x.to.k}:${x.to.id}`} className="item espera" data-testid={`espera-${x.to.id}`} data-m={x.t ? `l:${x.to.id}` : `lc:${x.to.id}`} data-home="lateral" data-sec="precisa">
                <button className="cobre" onClick={() => go(x.to)} aria-label={`${x.title}, ${x.what}: ir até lá`} title={x.title} />
                {x.t ? <Mark look="espera" size={17} /> : <span className="ponto" />}
                <div className="cresce">
                  <b>{x.title}</b>
                  <span className="agora">{x.what}</span>
                </div>
                {x.to.k === 'request' && (
                  <button className="parar" onClick={() => dismiss(x.to.id)}>
                    já resolvi
                  </button>
                )}
              </article>
            ))}
          </section>
        )}
        {(going > 0 || (!needs.length && !done.length && !still.length)) && (
          <section data-testid="grupo-rodando">
            {going > 0 && <h3>Em andamento {going > 1 && <span>{going}</span>}</h3>}
            {run.map((t) => row(t, { more: open1 ? 'tudo' : wide ? 'agora' : undefined }))}
            {busy.map((s) => (
              <Analysis key={s.id} s={s} t={s.task ? tasks[s.task] : undefined} send={send} />
            ))}
            {soon.map((s) => (
              <Order key={s.id} s={s} from={born(s)} wide={wide} send={send} />
            ))}
            {agenda.length > SOON + 1 && more('soon', agenda.length)}
            {!going && <p className="vazio">{idle}</p>}
          </section>
        )}
        {done.length + still.length > 0 && (
          <section data-testid="grupo-terminado">
            <h3>
              Hoje <span>{done.length + still.length}</span>
            </h3>
            {shown.map((t) => row(t, { sum: wide }))}
            {still.map((s) => (
              <Analysis key={s.id} s={s} send={send} />
            ))}
            {cut && more('done', done.length + still.length)}
          </section>
        )}
        {old.length > 0 && (
          <section data-testid="grupo-antes">
            <h3>
              Antes <span>{old.length}</span>
            </h3>
            {old.map((s) => (
              <Analysis key={s.id} s={s} send={send} />
            ))}
          </section>
        )}
      </div>
      <footer>
        {update}
        {(prs > 0 || pulls) && (
          <button onClick={() => show('prs')} aria-pressed={panel === 'prs'} title="Pull requests" data-testid="porta-prs">
            <Icon n="merge" size={16} />
            <span>Pull requests</span>
            {prs > 0 && <em>{prs}</em>}
          </button>
        )}
        <button onClick={() => show('memoria')} aria-pressed={panel === 'memoria'} aria-label="Memória" title="Memória (Ctrl+M)">
          <Icon n="memoria" size={16} />
          <span>Memória</span>
        </button>
        <button onClick={() => show('config')} aria-pressed={panel === 'config'} aria-label="Configurações" title="Configurações (Ctrl+,)">
          <Icon n="config" size={16} />
          <span>Configurações</span>
        </button>
      </footer>
    </nav>
  )
}

type BarProps = {
  front: string
  links: Linked[]
  /** O leme pensa, responde ou faz o que se aprovou: o timão da marca gira. */
  thinking: boolean
  wide: boolean
  widen: () => void
  send: (line: string) => void
}

/** A barra da janela, no lugar da do sistema: arrasta a janela, e à direita ficam os botões dele. */
export function Bar({ front, links, thinking, wide, widen, send }: BarProps) {
  return (
    <header className="barra" data-testid="barra">
      <span className="marca-leme">
        <Helm size={19} on={thinking} />
        <span>leme</span>
      </span>
      <Front front={front} links={links} send={send} />
      <button className="icone" aria-label={wide ? 'estreitar a barra' : 'alargar a barra'} aria-pressed={wide} title={`${wide ? 'Estreitar' : 'Alargar'} (Ctrl+B)`} onClick={widen}>
        <Icon n="painel" size={16} />
      </button>
    </header>
  )
}

function Row({ t, from, on, now, more, sum, open, send }: { t: Task; from?: string; on: boolean; now: number; more?: 'agora' | 'tudo'; sum?: boolean; open: (t: Task) => void; send: (line: string) => void }) {
  const over = ended(t)
  const said = t.told.some((m) => m.error)
  return (
    <article className={`item r-${look(t)} ${on ? 'escolhido' : ''} ${more === 'tudo' ? 'tudo' : ''}`} data-testid={`tarefa-${t.id}`} data-m={`l:${t.id}`} data-home="lateral" data-from={from} data-sec={over ? 'hoje' : 'anda'}>
      <button className="cobre" onClick={() => open(t)} aria-expanded={on} aria-label={`${t.title}, ${named(t.kind, t.state)}${said ? ', uma mensagem sua não chegou' : ''}`} title={over ? t.title : `${t.title}\nhá ${elapsed(now - since(t))} neste pedido`} />
      <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={17} />
      <div className="cresce">
        <b>{t.title}</b>
        {more && !over && t.progress && <Now text={t.progress} />}
        {sum && over && <span className="agora">{sub(t)}</span>}
        {t.depois && <span className="agora">{later(t)}</span>}
      </div>
      <span className="tempo">{!over && elapsed(now - since(t))}</span>
      {!over && t.stop && (
        <button className="parar" aria-label={`parar ${t.title}`} title="Parar" onClick={() => send(t.stop!)}>
          <Icon n="parar" size={12} />
        </button>
      )}
      {more === 'tudo' && !over && (t.plan.length > 0 || t.sources.length > 0) && (
        <div className="miolo">
          <Steps plan={t.plan} />
          <Sources list={t.sources} max={5} />
        </div>
      )}
    </article>
  )
}

/** Uma ordem agendada ou um lembrete: espera a hora dela, com a marca tracejada. */
function Order({ s, from, wide, send }: { s: Scheduled; from?: string; wide: boolean; send: (line: string) => void }) {
  const rest = [s.next, s.last && `última ${s.last}`, s.ws].filter(Boolean).join(' · ')
  return (
    <article className="item" title={[s.title, s.when, rest].filter(Boolean).join('\n')} data-testid={`agendada-${s.id}`} data-m={`l:${s.id}`} data-home="lateral" data-from={from} data-sec="anda">
      <Mark look={s.running ? 'rodando' : 'esperando'} size={17} />
      <div className="cresce">
        <b>{s.title}</b>
        <span className="agora">{s.running ? 'rodando agora' : s.when}</span>
        {wide && rest && <span className="agora">{rest}</span>}
      </div>
      <button className="parar" aria-label={`Cancelar ${s.title}`} title="Cancelar" onClick={() => send(s.cancel)}>
        <Icon n="x" size={13} />
      </button>
    </article>
  )
}

/** Uma análise na pasta de um repositório, até alguém a encerrar: aberta, diz onde é, quanto custou e o que dá para
 * fazer com ela. `t`: o pedido que ela faz agora, com o passo e o «parar», que para só ele. */
function Analysis({ s, t, send }: { s: SessionRow; t?: Task; send: (line: string) => void }) {
  const [on, setOn] = useState(false)
  return (
    <article className={`item ${s.busy ? '' : 'r-cancelado'} ${on ? 'escolhido' : ''}`} data-testid={`analise-${s.id}`} data-m={`l:${s.id}`} data-home="lateral" data-from={t?.from ?? undefined} data-sec={s.busy ? 'anda' : 'hoje'}>
      <button className="cobre" onClick={() => setOn(!on)} aria-expanded={on} aria-label={`análise ${s.subject}, ${s.state}`} title={s.subject} />
      <Mark look={s.busy ? 'rodando' : 'cancelado'} size={17} />
      <div className="cresce">
        <b>{s.subject}</b>
        <span className="agora" data-testid={`analise-estado-${s.id}`}>
          {[t?.progress ?? s.state, on && s.cost].filter(Boolean).join(' · ')}
        </span>
        {on && <span className="agora">{s.place}</span>}
        {on && (
          <span className="acoes">
            {s.resume && (
              <button aria-label={`Retomar ${s.subject}`} onClick={() => send(s.resume!)}>
                Retomar
              </button>
            )}
            <button className="ghost" aria-label={`Encerrar ${s.subject}`} onClick={() => send(s.close)}>
              Encerrar
            </button>
          </span>
        )}
      </div>
      {t?.stop && (
        <button className="parar" aria-label={`parar ${s.subject}`} title="Parar" onClick={() => send(t.stop!)}>
          <Icon n="parar" size={12} />
        </button>
      )}
    </article>
  )
}

/** A frente da conversa, só fora da geral: o clique lista as ligadas a ela e a volta. */
function Front({ front, links, send }: { front: string; links: Linked[]; send: (line: string) => void }) {
  const list = [...links.map((l) => [l.ws, l.why] as const), ...(front === 'geral' ? [] : [['geral', 'a conversa principal'] as const])]
  if (front === 'geral' && links.length === 0) return null
  return (
    <>
      <button className="frente" popoverTarget="frentes" title="Trocar de frente" data-testid="front">
        <span>{front}</span>
        <Icon n="baixo" size={12} />
      </button>
      <div id="frentes" popover="auto" className="menu" role="group" aria-label="outras frentes">
        {list.map(([ws, why]) => (
          <button
            key={ws}
            className="ghost"
            data-testid={`chip-${ws}`}
            onClick={(e) => {
              e.currentTarget.closest<HTMLElement>('[popover]')?.hidePopover()
              send(`/frente ${ws}`)
            }}
          >
            <b>{ws}</b>
            <span className="dim">{why}</span>
          </button>
        ))}
      </div>
    </>
  )
}
