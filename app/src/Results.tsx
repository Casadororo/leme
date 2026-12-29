// O que uma tarefa deixa na conversa: o resultado quando acaba, a pergunta que espera uma resposta e os avisos. O que
// anda está na barra e na ficha.
import { useContext, useEffect, useState } from 'react'
import { plain, type Event } from './chat'
import { Files, Parts, Prs } from './details'
import { Icon, KIND_ICON } from './icons'
import { Mark } from './Mark'
import { Moves } from './Mover'
import { ASKS, OpenLink, Summary, and, count, ended, kindOf, later, named, sub, tally, toldState } from './pieces'
import { gist } from './markdown'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import type { Does } from './Talk'
import { look, since, took } from './tasks'

type Open = (line: string) => void
type Acts = Pick<Does, 'send' | 'answer' | 'next' | 'dismiss'>

/** O que você disse a ela e não chegou: a única notícia de uma tarefa que ainda anda. Parada numa pergunta, quem o diz é a
 * própria pergunta. */
const lost = (t: Task) => (ended(t) || t.state === ASKS ? undefined : t.told.find((m) => m.error))

/** Parada em parte, sem «Deixar como está» neste fim: há o que escolher, no resultado e na ficha. Se ela rodar de novo e
 * parar outra vez em parte, a escolha volta. */
export const undecided = (t: Task) => look(t) === 'parte' && !(t.left !== null && t.left === t.ended_at)

/** A mensagem dele que ainda vai à tarefa: até ela chegar, nada mais se escolhe. */
export const onItsWay = (t?: Task) => t?.told.filter((m) => !m.error).at(-1)

/** Até quantas palavras a resposta de um agente aparece inteira no bloco. */
const SHORT = 120

/** O resultado de uma tarefa, e, quando a conversa segue, uma linha, que o clique abre. */
export function Block({ t, opened, does, last }: { t: Task; opened: string | null; does: Acts; /** É a última coisa da conversa. */ last: boolean }) {
  const open = does.send
  // Aberto ou recolhido por você, só enquanto este fim é o último: o de um trabalho que rodou de novo se mostra de novo.
  const [mine, setMine] = useState<{ end: number | null; on: boolean }>()
  const on = mine?.end === t.ended_at ? mine.on : null
  const setOn = (v: boolean) => setMine({ end: t.ended_at, on: v })
  const moves = useContext(Moves)
  const part = look(t) === 'parte'
  const asks = undecided(t)
  const left = part && !asks
  const more = useSaid(`${t.id} ${t.ended_at}`, t, asks, does.answer)
  const going = asks && (more.sent || more.going)
  const id = `bloco-${t.id}`
  if (!ended(t)) {
    const m = lost(t)
    if (!m) return null
    return (
      <button className={`linha r-${look(t)}`} data-testid={id} onClick={() => open(t.open!)} disabled={!t.open}>
        <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={18} />
        <b>{t.title}</b>
        <span className="mal">{`«${m.text}» ${toldState(m, false)[1]}`}</span>
      </button>
    )
  }
  if (t.kind === 'analise') {
    // Por que acabou, em palavras: o limite que parou o pedido, ou «parada» (o operador) e «falhou».
    const why = (t.summary && gist(t.summary)) ?? (t.state === 'parado' ? 'parada' : t.state === 'falhou' ? 'falhou' : '')
    return (
      <p className={`nota analise r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa" data-from={`l:${t.id}`}>
        {[`Análise «${t.title}» no ${t.place}`, why].filter(Boolean).join(' · ')}
      </p>
    )
  }
  if (!(on ?? (!left && (last || part)))) {
    return (
      <button className={`linha r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa" data-from={`l:${t.id}`} aria-expanded={false} onClick={() => (setOn(true), moves())}>
        <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={18} />
        <b>{t.title}</b>
        <span>{later(t) || (t.summary ? gist(t.summary) : named(t.kind, t.state))}</span>
        <Icon n="baixo" size={14} className="abre" />
      </button>
    )
  }
  // A resposta curta de um agente vai inteira, sem precisar abrir; a longa, no resumo, com a pergunta dele à vista.
  // Só de quem acabou: num parado ou que falhou, o texto é o de antes, e o que vale é o motivo.
  const done = t.state === 'pronto' || part
  // O que o leme segurou está na lista, junto do botão: a resposta inteira não o repete.
  const text = t.text?.replace(/\n\n\*\*O leme segurou, porque não estava no seu pedido:\*\*.*/, '')
  const whole = done && t.kind === 'trabalho' && text && text.split(/\s+/).filter(Boolean).length <= SHORT ? text : null
  return (
    <section className={`resultado r-${look(t)}`} data-testid={id} data-m={`t:${t.id}`} data-home="conversa" data-from={`l:${t.id}`} aria-label={t.title}>
      <header>
        <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={20} />
        <b>{t.title}</b>
        <span className="dim">{t.state === 'pronto' && t.ended_at ? `em ${took(t)}` : named(t.kind, t.state) + (left ? ', fica como está' : '')}</span>
      </header>
      {whole ? <Summary text={whole} /> : t.summary && <Summary text={t.summary} />}
      {done && !whole && t.ask && <Summary text={t.ask} />}
      {t.depois && <p className="dim">{later(t)}</p>}
      {part ? <Parts list={t.wanted} /> : <Files list={t.files} />}
      <Prs list={t.prs} />
      {asks && !going && more.lost && <Lost m={more.lost} />}
      <div className="acoes">
        {t.link && <OpenLink l={t.link} />}
        {going && (
          <span className="recibo">
            <Icon n="relogio" size={13} />
            entregando
          </span>
        )}
        {/* Um clique vale por todos: a escolha sai na hora, e só volta se a mensagem não chegar. Enquanto isso, nenhum outro
            botão desliza para baixo do cursor. */}
        {asks && !going && (
          <>
            {t.rest && (
              <button className="primary" onClick={() => more.say(t.rest!)}>
                {t.rest_label ?? 'Pedir o que falta'}
              </button>
            )}
            <NextStage t={t} next={does.next} className={t.rest ? 'etapa' : 'primary'} />
            <button onClick={() => does.dismiss(t.id) && (setOn(false), moves())}>Deixar como está</button>
          </>
        )}
        {t.open && opened !== t.id && !going && (!whole || asks) && (
          <button className={asks ? 'ghost' : ''} onClick={() => open(t.open!)}>
            Abrir
          </button>
        )}
        {!last && !going && (
          <button className="ghost" onClick={() => (setOn(false), moves())}>
            Recolher
          </button>
        )}
      </div>
    </section>
  )
}

/** A próxima etapa de um trabalho que acabou em parte, com o que o clique leva: no resultado e na ficha. */
export function NextStage({ t, next, className }: { t: Task; next: Does['next']; className: string }) {
  const moves = useContext(Moves)
  // A etapa clicada: abrir o trabalho leva alguns segundos, e o botão não se clica de novo nesse meio. Se não
  // começou (a conversa diz por quê), ele volta.
  const [starting, setStarting] = useState<string>()
  useEffect(() => {
    if (!starting) return
    const wait = setTimeout(() => setStarting(undefined), NO_NEWS)
    return () => clearTimeout(wait)
  }, [starting])
  return (
    <>
      {/* O texto da etapa vai inteiro no botão: o clique sobre o que se leu é a ordem. */}
      {t.next_note && <span className="dim antes">{t.next_note}</span>}
      {t.next && (
        <button className={className} disabled={starting === t.next} onClick={() => next(t.id, t.next!) && (setStarting(t.next!), moves())}>
          {`Começar a próxima: ${t.next}`}
        </button>
      )}
    </>
  )
}

/** Quantas terminadas seguidas aparecem sem o «N prontos antes». */
const MANY = 4

/** As que terminaram uma atrás da outra: uma linha cada, e só a que é a última coisa da conversa já nasce aberta. */
export function Batch({ es, tasks, last, opened, does }: { es: Event[]; tasks: Record<string, Task>; last: boolean; opened: string | null; does: Acts }) {
  const [all, setAll] = useState(false)
  const moves = useContext(Moves)
  const hide = es.length > MANY && !all ? es.length - MANY + 1 : 0
  const of = (e: Event) => (e.task ? tasks[e.task] : undefined)
  return (
    <div className="prontos" data-testid="lote">
      {hide > 0 && (
        <button className="linha" data-m={`n:${es[0].id}`} data-home="conversa" onClick={() => (setAll(true), moves())}>
          <span className="sinal-linha">
            <Icon n="mais" size={14} />
          </span>
          <b>{hide} prontos antes</b>
          <span>{es.slice(0, hide).map((e) => of(e)?.title ?? e.line).join(', ')}</span>
        </button>
      )}
      {es.slice(hide).map((e) => {
        const t = of(e)
        // A que já saiu da barra (terminou há mais de um dia) fica com a linha que o núcleo escreveu.
        return t ? <Block key={e.id} t={t} opened={opened} does={does} last={last && es.length === 1} /> : <Notice key={e.id} e={e} open={does.send} />
      })}
    </div>
  )
}

/** O que o operador disse a uma tarefa numa peça da conversa, pela peça: a pergunta respondida mostra o que foi dito. */
const answered = new Map<string, { text: string; at: number }>()
/** Uma resposta de que o núcleo não deu notícia em tanto tempo não chegou a ele: a peça volta a pedir. */
const NO_NEWS = 20_000

/** O que se disse à tarefa na peça `key`. `open`: a peça ainda pede algo, e volta a pedir se a mensagem não chegar. */
function useSaid(key: string, t: Task | undefined, open: boolean, answer: Does['answer']) {
  const [, draw] = useState(0)
  const moves = useContext(Moves)
  const sent = answered.get(key)
  const lost = t?.told.filter((m) => m.error).at(-1)
  // Na fila do núcleo, ou a caminho: vai chegar, demore o que demorar, e outra iria junto com ela.
  const going = onItsWay(t)
  useEffect(() => {
    if (!sent || !open || going) return
    const again = () => {
      answered.delete(key)
      draw((n) => n + 1)
      moves()
    }
    if (lost && lost.at >= sent.at) return again()
    const wait = setTimeout(again, Math.max(0, sent.at + NO_NEWS - Date.now()))
    return () => clearTimeout(wait)
  }, [sent, lost, going, open, key, moves])
  const say = (s: string) => {
    const mine = { text: s.trim(), at: Date.now() }
    if (!t || !mine.text || answered.has(key) || !answer(t.id, mine.text)) return
    answered.set(key, mine)
    draw((n) => n + 1)
    moves()
  }
  return { sent, lost, going, say }
}

const Lost = ({ m }: { m: Told }) => (
  <p className="perdida" role="status">
    {`«${m.text}» não chegou: ${m.error}`}
  </p>
)

/** A pergunta de um trabalho, na conversa: a pergunta inteira, as opções que ele deu e a linha para responder com as
 * próprias palavras. Respondida (ou já não esperando), vira o que se disse, com a pergunta citada numa linha que abre a
 * pergunta inteira; a resposta que não chegou a reabre, com o motivo. */
export function Ask({ e, t, open, answer, go }: { e: Event; t?: Task; open: boolean; answer: (id: string, text: string) => boolean; go: Open }) {
  const { sent, lost, going, say } = useSaid(`pergunta ${e.id}`, t, open, answer)
  const [shown, setShown] = useState(false)
  const moves = useContext(Moves)
  // Aberta, a pergunta é a de agora, como as opções: nunca o texto de uma com as respostas de outra.
  const question = (open && t?.summary) || e.line.split('precisa de você: ').slice(1).join('precisa de você: ') || e.line
  const title = t?.title ?? e.reference
  if (open && !sent && !going && t) {
    return <Question t={t} text={question} lost={lost} reply={say} go={t.open ? () => go(t.open!) : null} testid={`pergunta-${e.id}`} />
  }
  // Fechada, a que está a caminho já é outra conversa, e não a resposta a ela.
  const said = sent?.text ?? (open ? going?.text : undefined)
  return (
    <div className="minha respondida" data-testid={`pergunta-${e.id}`} data-m={`r:${e.id}`} data-home="conversa">
      <div className="balao">
        <button className="cita" aria-expanded={shown} title={shown ? 'Recolher a pergunta' : 'Ver a pergunta'} onClick={() => (setShown(!shown), moves())}>
          <span>{shown ? title : `${title}: ${question.replace(/\*\*|`/g, '')}`}</span>
          <Icon n="baixo" size={13} className="abre" />
        </button>
        {shown && <Summary className="cita" text={question} />}
        {said}
      </div>
      {/* Entregue, não precisa dizer mais nada a quem vê: o trabalho anda na barra. */}
      <span className={open || t?.state === 'parado' ? 'recibo' : 'sr-only'}>
        <Icon n={open ? 'relogio' : 'x'} size={13} />
        {open ? 'entregando' : t?.state === 'parado' ? 'o trabalho parou' : 'o trabalho continuou'}
      </span>
    </div>
  )
}

/** A pergunta que espera, igual na conversa e na ficha. */
export function Question({ t, text, lost, reply, go, testid }: { t: Task; text: string | null; lost?: Told; reply: (text: string) => void; go?: (() => void) | null; testid: string }) {
  return (
    <section className="pergunta" data-testid={testid} data-m={go ? `t:${t.id}` : undefined} data-home="conversa" data-from={`l:${t.id}`} aria-label={`${t.title} precisa de você`}>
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
      {lost && <Lost m={lost} />}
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
    <div className="aviso" data-testid={`aviso-${e.kind}`} data-m={`e:${e.id}`} data-home="conversa">
      <p className={`event ${e.kind}`}>
        <Icon n={e.kind === 'tarefa' ? 'check' : e.kind === 'lembrete' || e.kind === 'espera' ? 'sino' : ['github', 'resumo', 'pr'].includes(e.kind) ? 'merge' : 'seta'} size={14} />
        <span className="ev-line" title={e.line}>
          {plain(e)}
        </span>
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

/** Avisos seguidos numa linha só («3 avisos · ver»), que abre na lista. */
export function Notices({ list, open }: { list: Event[]; open: Open }) {
  const [shown, setShown] = useState(false)
  return (
    <div className="aviso" data-testid="avisos" data-m={`e:${list[0].id}`} data-home="conversa">
      <p className="event">
        <Icon n="sino" size={14} />
        <b>{list.length} avisos</b>
        <span className="evnames">{list.map(plain).join(' · ')}</span>
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      </p>
      {shown && (
        <ul className="evlist">
          {list.map((e) => [
            <li key={e.id}>
              <span title={e.line}>{plain(e)}</span>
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
          ])}
        </ul>
      )}
    </div>
  )
}
