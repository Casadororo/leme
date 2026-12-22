// A conversa: cada item como veio do núcleo, a resposta que cresce no ritmo de leitura, o pensamento e o que se pode
// fazer com cada mensagem.
import { memo, useEffect, useMemo, useRef, useState } from 'react'
import { ActionCard } from './ActionCard'
import { age, layout, nextAge, type Chat, type Item, type Row, type Turn } from './chat'
import { Icon } from './icons'
import { Helm } from './Mark'
import { render } from './markdown'
import { ASKS, useTick } from './pieces'
import { Thumb } from './pictures'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { Memo } from './protocol/Memo'
import type { Proposal } from './protocol/Proposal'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import { Ask, Batch, Block, FOLD, Notice, Notices, Question } from './Results'

/** O que se faz com uma peça da conversa. */
export type Does = {
  decide: (id: number, c: Choice, text?: string) => void
  send: (line: string) => boolean
  recall: (refs: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  retell: (n: number, text?: string) => boolean
  answer: (id: string, text: string) => boolean
  dismiss: (id: string) => void
  speak: (id: string, text: string) => void
}

/** As linhas de uma conversa, com o que se conta delas: a última pergunta de cada tarefa (a que ainda espera) e
 * quantas são coisa que se lê (a rota e o fim do turno não), para o «N novas». */
export function useRows(items: Item[], tasks: Record<string, Task>) {
  const list = useMemo(() => layout(items), [items])
  const lastAsk = useMemo(() => new Map(list.flatMap((r) => (r.k === 'ask' && r.e.task ? [[r.e.task, r.e.id] as const] : []))), [list])
  const said = list.filter((r) => r.k !== 'item' || (r.it.k !== 'route' && r.it.k !== 'done')).length
  // O bloco que terminou vira uma linha depois de FOLD, e o cartão que espera diz de quando é: um relógio só, para o
  // próximo que muda.
  const [, bump] = useState(0)
  const now = Date.now()
  const blocks = list.flatMap((r) => (r.k === 'start' && r.es.length === 1 && r.es[0].task ? [tasks[r.es[0].task]] : []))
  const waiting = items.flatMap((it) => (it.k === 'card' && it.decided === null && it.p.at ? [nextAge(it.p.at, now) - now] : []))
  const next = Math.min(...waiting, ...blocks.flatMap((t) => (t?.ended_at && now - t.ended_at <= FOLD ? [t.ended_at + FOLD - now] : [])))
  useEffect(() => {
    if (!Number.isFinite(next)) return
    const t = setTimeout(() => bump((n) => n + 1), next + 100)
    return () => clearTimeout(t)
  }, [next])
  return { list, lastAsk, said, now }
}

export function Rows({ rows: { list, lastAsk, now }, tasks, keyCard, asked, speaking, does }: { rows: ReturnType<typeof useRows>; tasks: Record<string, Task>; /** O cartão que as teclas da caixa vazia decidem. */ keyCard: Proposal | null; /** As mensagens que esperam uma resposta do operador. */ asked: Map<string, Asking>; speaking: string | null; does: Does }) {
  return list.map((r: Row, i) => {
    switch (r.k) {
      case 'item': {
        const { it } = r
        return (
          <Entry key={i} it={it} keys={it.k === 'card' && it.p === keyCard} age={it.k === 'card' ? age(it.p.at, now) : null} asked={it.k === 'mine' && it.id ? asked.get(it.id) : undefined} speaking={it.k === 'text' && it.id === speaking} does={does} />
        )
      }
      case 'start': {
        const ts = r.es.map((e) => (e.task && tasks[e.task]) || e)
        if (ts.length > 1) return <Batch key={i} list={ts} open={does.send} now={now} />
        const t = ts[0]
        return 'state' in t ? <Block key={i} t={t} open={does.send} now={now} /> : <Notice key={i} e={t} open={does.send} />
      }
      case 'ask': {
        const t = r.e.task ? tasks[r.e.task] : undefined
        return <Ask key={i} e={r.e} t={t} open={t?.state === ASKS && lastAsk.get(t.id) === r.e.id} answer={does.answer} go={does.send} />
      }
      case 'events':
        return r.es.length === 1 ? <Notice key={i} e={r.es[0]} open={does.send} /> : <Notices key={i} list={r.es} tasks={tasks} open={does.send} />
      case 'day':
        return <Notice key={i} e={r.e} open={does.send} />
    }
  })
}

/** O pensamento do turno em andamento, por frente: «Pensando», o relógio e os últimos passos em
 * palavras de trabalho, embaixo do que o turno já escreveu; quando o texto seguinte começa, ele toma o
 * lugar dos passos. Com mais de uma frente (ou uma que
 * não é a do último turno mostrado), o nome dela vem antes. `only`: só o da conversa da ficha; `not`: menos o dela. */
export function Going({ chat, only, not }: { chat: Chat; only?: string; not?: string | null }) {
  const all = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])]
  const going = all.filter((ws) => (only ? ws === only : ws !== not)).sort()
  useTick(Object.keys(chat.live).length > 0)
  // Enquanto a análise de uma frente roda, a caixa dela mostra o que se faz: o «Pensando» não repete.
  const analyzing = new Set(Object.values(chat.tasks).flatMap((t) => (t.kind === 'analise' && t.state === 'rodando' ? [t.ws ?? ''] : [])))
  if (going.length === 0) {
    return chat.busy && !only && all.length === 0 && analyzing.size === 0 ? (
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
        {!only && (going.length > 1 || ws !== chat.turnWs) && <p className="going-ws">→ {ws}</p>}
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
              {(live.tools.length ? live.tools.slice(chat.spoke[ws] ? -1 : -4) : [live.line]).map((t, i, all) => (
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
 * do histórico, ou curta), com um botão discreto para ouvir ou parar a leitura em voz alta. */
function Reply({ id, text, brief, speaking, speak }: { id: string; text: string; brief?: boolean; speaking: boolean; speak: (id: string, text: string) => void }) {
  const k = key(text)
  const from = k ? revealed.get(k) : undefined
  // A frase de andamento fica mais apagada e sem o «Ouvir»; só enquanto é lida aparece o «Parar».
  if (brief && !speaking) return <Markdown text={text} className="text remark" />
  return (
    <>
      {from === undefined || from >= text.length ? <Markdown text={text} className={brief ? 'text remark' : 'text'} /> : <Paced text={text} from={from} />}
      <div className="reply-tools">
        <button
          className={`ghost listen ${speaking ? 'on' : ''}`}
          data-testid="ouvir"
          aria-label={speaking ? 'Parar leitura' : 'Ouvir resposta'}
          aria-pressed={speaking}
          title={speaking ? 'Parar leitura' : 'Ouvir resposta'}
          onClick={() => speak(id, text)}
        >
          <Icon n={speaking ? 'parar' : 'som'} size={14} />
          {speaking ? 'Parar' : 'Ouvir'}
        </button>
      </div>
    </>
  )
}

/** Quanto texto cabe entre a pergunta e as opções, em caracteres, para as duas se verem juntas: a que ficou
 * mais longe se repete ali. */
const LONG = 600

/** O fim da conversa com um trabalho: o que ele faz agora (ou por que espera), «escrevendo…» enquanto ele
 * não o disse depois da última mensagem e, com ele parado numa pergunta, as opções para responder com um clique. */
export function Answering({ t, talk, answer }: { t?: Task; talk: Told[]; answer: Does['answer'] }) {
  const last = talk.at(-1)
  const mine = last && last.from === null && last.error === null
  if (t?.state === 'rodando' || (mine && last.read === null)) {
    return (
      <p className="answering" data-testid="escrevendo" role="status">
        <Helm />
        {(!(mine && last.read === null) && t?.progress) || 'escrevendo…'}
      </p>
    )
  }
  if (t?.state !== ASKS || mine) return null
  const asked = t.summary ?? ''
  const near = (said: string) => said.includes(asked) && said.length - said.lastIndexOf(asked) - asked.length < LONG
  const said = last?.from ? last.text : ''
  return <Question t={t} text={asked && !near(said) ? asked : null} reply={(o) => answer(t.id, o)} testid="responda" />
}

/** O que se pode fazer com a mensagem que o trabalho ainda não recebeu (editar, tirar) e com a que não
 * chegou a ele (tentar de novo). A entregue não diz nada, como numa conversa. */
function ToldTools({ m, retell }: { m: Told; retell: (n: number, text?: string) => boolean }) {
  const [draft, setDraft] = useState<string | null>(null)
  if (m.sent !== null && m.error === null) return null
  if (draft !== null) {
    const done = (keep: boolean) => {
      if (keep && draft.trim() && !retell(m.n, draft)) return
      setDraft(null)
    }
    return (
      <div className="told-edit">
        <textarea
          aria-label="editar a mensagem"
          value={draft}
          rows={Math.min(12, draft.split('\n').length + 1)}
          autoFocus
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Escape' && (e.key !== 'Enter' || e.shiftKey)) return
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
      </div>
    )
  }
  return (
    <p className={`told-tools ${m.error ? 'erro' : ''}`} data-testid={`dito-${m.n}`}>
      {m.error && <span>{m.error}</span>}
      {m.error && (
        <button className="link" onClick={() => retell(m.n, m.text)}>
          tentar de novo
        </button>
      )}
      <button className="link dim" onClick={() => setDraft(m.text)}>
        editar
      </button>
      <button className="link dim" onClick={() => retell(m.n)}>
        tirar
      </button>
    </p>
  )
}

/** Debaixo da mensagem que espera o operador: o que o leme precisa saber dele. Com a resposta logo abaixo
 * (`replied`), a pergunta que a termina não se repete. */
export function Asked({ a, replied, dismiss }: { a: Asking; replied?: boolean; dismiss: (id: string) => void }) {
  return (
    <p className="told-tools waits" data-testid={`pedido-${a.id}`} title={a.note}>
      <span>precisa de você{replied && a.note.endsWith('?') ? '' : `: ${a.note}`}</span>
      <button className="link dim" onClick={() => dismiss(a.id)}>
        já resolvi
      </button>
    </p>
  )
}

/** Um item da conversa como veio do núcleo, desenhado de novo só quando ele muda. */
export const Entry = memo(function Entry({ it, keys, age, asked, speaking, does }: { it: Item; keys: boolean; /** De quando é um cartão que não é de agora. */ age: string | null; asked?: Asking; speaking: boolean; does: Does }) {
  switch (it.k) {
    case 'mine':
      return (
        <>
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
          {it.told && <ToldTools m={it.told} retell={does.retell} />}
          {asked && <Asked a={asked} replied dismiss={does.dismiss} />}
        </>
      )
    case 'route':
      // A conversa trocou de frente sem o operador pedir: a linha se destaca e oferece voltar.
      return it.back ? (
        <p className="route switched">
          {it.line}
          <button className="chip" data-testid="voltar" onClick={() => does.send(`/mover ${it.back}`)}>
            voltar para {it.back}
          </button>
        </p>
      ) : it.line ? (
        <p className="route">{it.line}</p>
      ) : null // a conversa de sempre não se anuncia
    case 'text':
      return <Reply id={it.id} text={it.text} brief={it.brief} speaking={speaking} speak={does.speak} />
    case 'done':
      return <Think turn={it.turn} recall={does.recall} />
    case 'card':
      return <ActionCard c={it} decide={does.decide} keys={keys} age={age} />
    case 'event':
      return null
    case 'note':
      return <p className={`note ${it.level}`}>{it.text}</p>
    case 'kept':
      return <Kept id={it.id} text={it.text} invalid={does.invalid} />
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
      {turn.error && <p className="warn">erro: {turn.error}</p>}
    </div>
  )
}
