// O que uma tarefa deixa na conversa: o resultado quando acaba, a pergunta que espera uma resposta e os avisos. O que
// anda está na barra e na ficha.
import { useEffect, useState } from 'react'
import type { Event } from './chat'
import { Files, Parts, Prs } from './details'
import { Icon, KIND_ICON } from './icons'
import { Mark } from './Mark'
import { ASKS, OpenLink, Summary, and, count, ended, kindOf, named, sub, tally, toldState } from './pieces'
import type { Task } from './protocol/Task'
import { elapsed, look, share } from './tasks'

type Open = (line: string) => void

/** Depois de quanto tempo um resultado vira uma linha. */
export const FOLD = 5 * 60_000

/** O que você disse a ela e não chegou: a única notícia de uma tarefa que ainda anda. */
const lost = (t: Task) => (ended(t) ? undefined : t.told.find((m) => m.error))

/** A tarefa no lugar em que ela começou: o resultado quando acaba e, minutos depois, uma linha, que o clique abre. */
export function Block({ t, opened, open, now, folded = false }: { t: Task; opened: string | null; open: Open; now: number; /** Num grupo, os que terminaram bem já nascem recolhidos. */ folded?: boolean }) {
  const [on, setOn] = useState<boolean | null>(null)
  const id = `bloco-${t.id}`
  if (!ended(t)) {
    const m = lost(t)
    if (!m) return null
    return (
      <button className={`linha r-${look(t)}`} data-testid={id} onClick={() => open(t.open!)} disabled={!t.open}>
        <Mark look={look(t)} share={share(t)} size={18} />
        <b>{t.title}</b>
        <span className="mal">{`«${m.text}» ${toldState(m, false)[1]}`}</span>
      </button>
    )
  }
  if (t.kind === 'analise') {
    // Por que acabou, em palavras: o limite que parou o pedido, ou «parada» (o operador) e «falhou».
    const why = t.summary ?? (t.state === 'parado' ? 'parada' : t.state === 'falhou' ? 'falhou' : '')
    return (
      <p className={`nota analise r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa">
        {[`Análise «${t.title}» no ${t.place}`, why].filter(Boolean).join(' · ')}
      </p>
    )
  }
  const fresh = t.ended_at === null || now - t.ended_at <= FOLD
  if (!(on ?? (fresh && (!folded || t.state !== 'pronto')))) {
    return (
      <button className={`linha r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa" aria-expanded={false} onClick={() => setOn(true)}>
        <Mark look={look(t)} share={share(t)} size={18} />
        <b>{t.title}</b>
        <span>{t.summary ?? named(t.kind, t.state)}</span>
        <Icon n="baixo" size={14} className="abre" />
      </button>
    )
  }
  const part = look(t) === 'parte'
  return (
    <section className={`resultado r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa" aria-label={t.title}>
      <header>
        <Mark look={look(t)} share={share(t)} size={20} />
        <b>{t.title}</b>
        <span className="dim">{t.state === 'pronto' && t.ended_at ? `em ${elapsed(t.ended_at - t.started_at)}` : named(t.kind, t.state)}</span>
      </header>
      {t.summary && <Summary text={t.summary} />}
      {part ? <Parts list={t.wanted} /> : <Files list={t.files} />}
      <Prs list={t.prs} />
      <div className="acoes">
        {t.link && <OpenLink l={t.link} />}
        {t.open && opened !== t.id && <button onClick={() => open(t.open!)}>Abrir</button>}
        {(!fresh || folded) && (
          <button className="ghost" onClick={() => setOn(false)}>
            Recolher
          </button>
        )}
      </div>
    </section>
  )
}

/** Quantas tarefas de um pedido aparecem sem o «N prontos antes». */
const MANY = 4

/** As tarefas que um pedido só começou, juntas: uma linha cada. */
export function Batch({ list, opened, open, now }: { list: (Task | Event)[]; opened: string | null; open: Open; now: number }) {
  const [all, setAll] = useState(false)
  const tasks = list.filter((x): x is Task => 'state' in x && (ended(x) || !!lost(x))).sort((a, b) => (a.ended_at ?? Infinity) - (b.ended_at ?? Infinity))
  if (tasks.length === 0) return null
  const hide = tasks.length > MANY && !all ? tasks.length - MANY + 1 : 0
  return (
    <div className="prontos" data-testid="lote">
      {hide > 0 && (
        <button className="linha" onClick={() => setAll(true)}>
          <span className="sinal-linha">
            <Icon n="mais" size={14} />
          </span>
          <b>{hide} prontos antes</b>
          <span>{tasks.slice(0, hide).map((t) => t.title).join(', ')}</span>
        </button>
      )}
      {tasks.slice(hide).map((t) => (
        <Block key={t.id} t={t} opened={opened} open={open} now={now} folded />
      ))}
    </div>
  )
}

/** As respostas que o operador deu, pelo id do evento da pergunta: a pergunta respondida mostra o que
 * foi dito. */
const answered = new Map<number, { text: string; at: number }>()
/** Uma resposta de que o núcleo não deu notícia em tanto tempo não chegou a ele: a pergunta reabre. */
const NO_NEWS = 20_000

/** A pergunta de um trabalho, na conversa: a pergunta inteira, as opções que ele deu e a linha para responder com as
 * próprias palavras. Respondida (ou já não esperando), vira o que se disse, com a pergunta citada; a resposta que não
 * chegou a reabre, com o motivo. */
export function Ask({ e, t, open, answer, go }: { e: Event; t?: Task; open: boolean; answer: (id: string, text: string) => boolean; go: Open }) {
  const [sent, setSent] = useState(answered.get(e.id))
  // Aberta, a pergunta é a de agora, como as opções: nunca o texto de uma com as respostas de outra.
  const question = (open && t?.summary) || e.line.split('precisa de você: ').slice(1).join('precisa de você: ') || e.line
  const lost = t?.told.filter((m) => m.error).at(-1)
  // Na fila do núcleo, ou a caminho: vai chegar, demore o que demorar, e outra iria junto com ela.
  const going = t?.told.filter((m) => !m.error).at(-1)
  useEffect(() => {
    if (!sent || !open || going) return
    const again = () => {
      answered.delete(e.id)
      setSent(undefined)
    }
    if (lost && lost.at >= sent.at) return again()
    const wait = setTimeout(again, Math.max(0, sent.at + NO_NEWS - Date.now()))
    return () => clearTimeout(wait)
  }, [sent, lost, going, open, e.id])
  const reply = (s: string) => {
    if (!t || !s.trim()) return
    const mine = { text: s.trim(), at: Date.now() }
    if (!answer(t.id, mine.text)) return
    answered.set(e.id, mine)
    setSent(mine)
  }
  const title = t?.title ?? e.reference
  if (open && !sent && !going && t) {
    return <Question t={t} text={question} lost={lost ? `«${lost.text}» não chegou: ${lost.error}` : null} reply={reply} go={t.open ? () => go(t.open!) : null} testid={`pergunta-${e.id}`} />
  }
  // Fechada, a que está a caminho já é outra conversa, e não a resposta a ela.
  const said = sent?.text ?? (open ? going?.text : undefined)
  return (
    <div className="minha respondida" data-testid={`pergunta-${e.id}`} data-m={`r:${e.id}`} data-home="conversa">
      <div className="balao">
        <span className="cita">
          {title}: {question}
        </span>
        {said}
      </div>
      <span className="recibo">
        <Icon n={open ? 'relogio' : 'check'} size={13} />
        {open ? 'entregando' : t?.state === 'parado' ? 'o trabalho parou' : 'o trabalho continuou'}
      </span>
    </div>
  )
}

/** A pergunta que espera, igual na conversa e na ficha. */
export function Question({ t, text, lost, reply, go, testid }: { t: Task; text: string | null; lost?: string | null; reply: (text: string) => void; go?: (() => void) | null; testid: string }) {
  return (
    <section className="pergunta" data-testid={testid} data-m={go ? `t:${t.id}` : undefined} data-home="conversa" aria-label={`${t.title} precisa de você`}>
      <header>
        <Mark look="espera" size={18} />
        <b>{t.title}</b>
        <span className="dim">precisa de você</span>
        {go && (
          <button className="ghost" onClick={go}>
            Abrir
          </button>
        )}
      </header>
      {text && <Summary className="q" text={text} />}
      {lost && (
        <p className="perdida" role="status">
          {lost}
        </p>
      )}
      <div className="acoes">
        {t.options.map((o, i) => (
          <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => reply(o)}>
            {o}
          </button>
        ))}
        {/* Sem conversa para abrir (parou antes de começar), não há a quem escrever: só as opções. */}
        {t.open && <Free go={reply} />}
      </div>
    </section>
  )
}

/** A resposta com as próprias palavras: o botão só aparece com texto, e o Enter faz o mesmo. */
function Free({ go }: { go: (text: string) => void }) {
  const [text, setText] = useState('')
  return (
    <form
      className="livre"
      onSubmit={(e) => {
        e.preventDefault()
        go(text)
      }}
    >
      <input className="campo" aria-label="resposta" placeholder="ou responda do seu jeito" value={text} onChange={(e) => setText(e.target.value)} />
      {text.trim() && (
        <button className="redondo" aria-label="responder">
          <Icon n="subir" size={14} />
        </button>
      )}
    </form>
  )
}

/** Um aviso da conversa (o fim de uma tarefa que não tem lugar aqui, um lembrete, o que mudou nos PRs), com o «abrir», ou
 * o «ver» que mostra o detalhe. */
export function Notice({ e, open }: { e: Event; open: Open }) {
  const [shown, setShown] = useState(false)
  return (
    <div className="aviso" data-testid={`aviso-${e.kind}`}>
      <p className={`event ${e.kind}`}>
        <Icon n={e.kind === 'tarefa' ? 'check' : e.kind === 'lembrete' ? 'sino' : e.kind === 'github' || e.kind === 'resumo' ? 'merge' : 'seta'} size={14} />
        <span className="ev-line">{e.line}</span>
        {e.open && (
          <button className="link" onClick={() => open(e.open!)}>
            abrir
          </button>
        )}
        {e.link && <OpenLink l={e.link} />}
        {e.detail.length > 0 && (
          <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
            {shown ? 'fechar' : 'ver'}
          </button>
        )}
      </p>
      {shown && (
        <ul className="evlist">
          {e.detail.map((d) => (
            <li key={d}>
              <span>{d}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/** Avisos seguidos numa linha só («3 terminaram: 2 trabalhos e 1 pesquisa · ver»), que abre na lista. */
export function Notices({ list, tasks, open }: { list: Event[]; tasks: Record<string, Task>; open: Open }) {
  const [shown, setShown] = useState(false)
  const ends = list.every((e) => e.kind === 'tarefa')
  const kinds = tally(list, (e) => (e.task ? (tasks[e.task]?.kind ?? kindOf(e.task)) : e.kind))
  const head = ends ? `${list.length} terminaram: ${and(kinds.map(([k, n]) => count(n, k)))}` : `${list.length} avisos`
  return (
    <div className="aviso" data-testid="avisos">
      <p className="event">
        <Icon n="check" size={14} />
        <b>{head}</b>
        <span className="evnames">{list.map((e) => (e.task && tasks[e.task]?.title) || '').filter(Boolean).join(' · ')}</span>
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      </p>
      {shown && (
        <ul className="evlist">
          {list.map((e) => {
            const t = e.task ? tasks[e.task] : undefined
            return [
              <li key={e.id}>
                <Icon n={KIND_ICON[t?.kind ?? ''] ?? 'check'} size={14} />
                {t ? (
                  <>
                    <b>{t.title}</b>
                    <span>{t.summary ?? named(t.kind, t.state)}</span>
                  </>
                ) : (
                  <span>{e.line}</span>
                )}
                {e.open && (
                  <button className="link" onClick={() => open(e.open!)}>
                    abrir
                  </button>
                )}
                {e.link && <OpenLink l={e.link} />}
              </li>,
              // O detalhe de um aviso (os PRs que mudaram) vem logo abaixo dele, recuado.
              ...e.detail.map((d) => (
                <li key={`${e.id}:${d}`} className="sub">
                  <span>{d}</span>
                </li>
              )),
            ]
          })}
        </ul>
      )}
    </div>
  )
}
