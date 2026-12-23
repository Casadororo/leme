// A conversa: cada item como veio do núcleo, a resposta que cresce no ritmo de leitura, o pensamento e o que se pode
// fazer com cada mensagem.
import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ActionCard } from './ActionCard'
import { age, layout, nextAge, ofTask, replyId, tail, type Chat, type Item, type Proposal, type Row, type Turn } from './chat'
import { Icon } from './icons'
import { Fold, Helm } from './Mark'
import { render } from './markdown'
import { ASKS, ended } from './pieces'
import { Thumb } from './pictures'
import { Day, isToday } from './Day'
import type { Goto } from './notify'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { Memo } from './protocol/Memo'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import { Ask, Batch, Block, Notice, Notices, Question } from './Results'

/** Quando a janela abriu: a divisa entre a conversa de antes e a de agora. */
const OPENED = new Date()
const opened = () => {
  const day = OPENED.toDateString() === new Date().toDateString() ? 'hoje' : OPENED.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit' })
  return `reaberto ${day} às ${OPENED.toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' })}`
}

/** O que se faz com uma peça da conversa. */
export type Does = {
  decide: (id: number, c: Choice, text?: string) => void
  send: (line: string) => boolean
  /** Leva ao que espera, onde quer que esteja. */
  go: (to: Goto) => void
  recall: (refs: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  retell: (n: number, text?: string) => boolean
  answer: (id: string, text: string) => boolean
  dismiss: (id: string) => void
  speak: (id: string, text: string) => void
}

/** As linhas de uma conversa, com o que se conta delas: a última pergunta de cada tarefa (a que ainda espera), quantas são
 * coisa que se lê (a rota e o fim do turno não), para o «N novas», e o que está sendo escrito no lugar em que vai ficar. */
export function useRows(items: Item[], tasks: Record<string, Task>) {
  const list = useMemo(() => layout(items), [items])
  const lastAsk = useMemo(() => new Map(list.flatMap((r) => (r.k === 'ask' && r.e.task ? [[r.e.task, r.e.id] as const] : []))), [list])
  const said = list.filter((r) => r.k !== 'item' || (r.it.k !== 'route' && r.it.k !== 'done')).length
  // O cartão que espera diz de quando é, e o do dia vale até a meia-noite: um relógio só, para o próximo que muda.
  const [, bump] = useState(0)
  const now = Date.now()
  const waiting = items.flatMap((it) => (it.k === 'card' && it.decided === null && it.p.at ? [nextAge(it.p.at, now) - now] : []))
  const day = list.some((r) => r.k === 'events' && isToday(r.es[0])) ? new Date(now).setHours(24, 0, 0, 0) - now : Infinity
  const next = Math.min(day, ...waiting)
  useEffect(() => {
    if (!Number.isFinite(next)) return
    const t = setTimeout(() => bump((n) => n + 1), next + 100)
    return () => clearTimeout(t)
  }, [next])
  const keys = useMemo(() => list.map(rowKey), [list])
  return { list, keys, lastAsk, said, now }
}

/** Quem é a linha, onde quer que ela esteja. */
function rowKey(r: Row): string | null {
  if (r.k !== 'item') return `e:${r.k === 'ends' || r.k === 'events' ? r.es[0].id : r.e.id}`
  const { it } = r
  return it.k === 'card' ? `c:${it.p.id}` : it.k === 'text' ? it.id : it.k === 'kept' ? `k:${it.id}` : it.k === 'mine' && it.id ? it.id : null
}

export function Rows({ rows: { list, lastAsk, now }, from = 0, going, tasks, opened = null, keyCard, asked, speaking, does }: { rows: ReturnType<typeof useRows>; /** A primeira linha que se desenha. */ from?: number; /** O que se escreve agora: na principal, o das frentes; na ficha, só o dela (`only`). */ going: Omit<Parameters<typeof Going>[0], 'at'>; tasks: Record<string, Task>; /** A ficha aberta: o resultado dela não oferece abri-la. */ opened?: string | null; /** O cartão que as teclas da caixa vazia decidem. */ keyCard: Proposal | null; /** As mensagens que esperam uma resposta do operador. */ asked: Map<string, Asking>; speaking: string | null; does: Does }) {
  // Um resultado entra acima do que espera: a linha segue a mesma (com o que se digitou nela), seja qual for a posição.
  const keys = new Set<string>()
  // O que vem depois e não conta: outra que terminou, uma nota, o fim do turno e o começo de uma que ainda anda.
  const passes = (r: Row) => r.k === 'ends' || (r.k === 'item' && (r.it.k === 'note' || r.it.k === 'done')) || (r.k === 'start' && !!r.e.task && !!tasks[r.e.task] && !ended(tasks[r.e.task]))
  const last = (i: number) => list.slice(i + 1).every(passes)
  // Uma resposta termina acima do cartão que ela propôs: é lá que ela cresce.
  const cards = list.length - tail(list.map((r) => (r.k === 'item' ? r.it : ({ k: 'note' } as Item))))
  const own = new Set(list.slice(list.length - cards).flatMap((r) => (r.k === 'item' && r.it.k === 'card' ? [r.it.p.ws ?? ''] : [])))
  const drawn = list.map((r: Row, i) => {
    let key = rowKey(r) ?? `${i}`
    if (keys.has(key)) key = `${key}:${i}`
    keys.add(key)
    switch (r.k) {
      case 'item': {
        const { it } = r
        // O fim do turno é o rodapé da resposta que ele escreveu.
        const [before, after] = [list[i - 1], list[i + 1]]
        if (it.k === 'done' && before?.k === 'item' && before.it.k === 'text') return null
        const turn = it.k === 'text' && after?.k === 'item' && after.it.k === 'done' ? after.it.turn : undefined
        return (
          <Entry key={key} it={it} turn={turn} keys={it.k === 'card' && it.p === keyCard} age={it.k === 'card' ? age(it.p.at, now) : null} asked={it.k === 'mine' && it.id ? asked.get(it.id) : undefined} speaking={it.k === 'text' && it.id === speaking} does={does} />
        )
      }
      case 'start': {
        const t = r.e.task ? tasks[r.e.task] : undefined
        return t ? <Block key={key} t={t} opened={opened} open={does.send} last={last(i)} /> : <Notice key={key} e={r.e} open={does.send} />
      }
      case 'ends':
        return <Batch key={key} es={r.es} tasks={tasks} last={last(i)} opened={opened} open={does.send} />
      case 'ask': {
        const t = r.e.task ? tasks[r.e.task] : undefined
        return <Ask key={key} e={r.e} t={t} open={t?.state === ASKS && lastAsk.get(t.id) === r.e.id} answer={does.answer} go={does.send} />
      }
      case 'events':
        if (isToday(r.es[0])) return <Day key={key} e={r.es[0]} chat={going.chat} does={does} />
        return r.es.length === 1 ? <Notice key={key} e={r.es[0]} open={does.send} /> : <Notices key={key} list={r.es} open={does.send} />
    }
  })
  // Uma lista só: o cartão decidido, que deixa de esperar, continua a mesma peça.
  if (cards) drawn.splice(drawn.length - cards, 0, <Going key="acima" {...going} at={(ws) => own.has(ws)} />)
  return [...drawn.slice(from), <Going key="fim" {...going} at={(ws) => !own.has(ws)} />]
}

/** O pensamento do turno em andamento, por frente: «Pensando», o relógio e os últimos passos em
 * palavras de trabalho, embaixo do que o turno já escreveu; quando o texto seguinte começa, ele toma o
 * lugar dos passos. Com mais de uma frente (ou uma que
 * não é a do último turno mostrado), o nome dela vem antes. */
function Going({ chat, only, at }: { chat: Chat; only?: string; /** As frentes deste lugar da conversa. */ at: (ws: string) => boolean }) {
  const all = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])]
  const going = all.filter((ws) => (only ? ws === only : !ofTask(ws)) && at(ws)).sort()
  // Enquanto a análise de uma frente roda, a caixa dela mostra o que se faz: o «Pensando» não repete.
  const analyzing = new Set(Object.values(chat.tasks).flatMap((t) => (t.kind === 'analise' && t.state === 'rodando' ? [t.ws ?? ''] : [])))
  if (going.length === 0) return chat.busy && !only && all.length === 0 && analyzing.size === 0 && at('') ? <div className="resposta" data-m="v:" data-home="conversa"><Thinking /></div> : null
  return going.map((ws) => {
    const live = chat.live[ws]
    if (!chat.partial[ws] && live && analyzing.has(ws)) return null
    return (
      <div key={ws} className="resposta escreve" data-m={`v:${ws}`} data-era="v:" data-home="conversa">
        {!only && (going.length > 1 || ws !== chat.turnWs) && <p className="de-onde">{ws}</p>}
        {chat.partial[ws] || !live ? <Paced text={chat.partial[ws] ?? ''} testId="partial" /> : <Thinking tools={live.tools.length ? live.tools : [live.line]} />}
      </div>
    )
  })
}

/** O que o cérebro faz agora, numa linha: o timão anda um raio a cada passo. */
const Thinking = ({ tools = [] }: { tools?: string[] }) => (
  <p className="passo" data-testid="live" role="status">
    <Helm n={tools.length + 1} />
    <span key={tools.length} className="entra">
      {tools.at(-1) || 'pensando'}
    </span>
  </p>
)

/** Quanto de cada resposta já apareceu, pelo começo dela: a resposta inteira, quando chega, continua a
 * revelação do texto que crescia em vez de pular para o fim. Uma resposta curta (abaixo da chave) não
 * entra: o que falta dela é pouco. */
const revealed = new Map<string, number>()
const KEY = 80
const key = (text: string) => (text.length >= KEY ? text.slice(0, KEY) : null)

/** O texto que chega mais rápido do que se lê (o cérebro escreve ~280 letras por segundo) aparece num
 * ritmo de leitura: ~65 letras por segundo, e mais rápido quando fica para trás, nunca mais de 1,5 s
 * atrás do que já chegou. */
function Paced({ text, from = 0, testId }: { text: string; from?: number; testId?: string }) {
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
  return <Markdown text={text.slice(0, shown)} testId={testId} />
}

/** Uma resposta inteira: continua de onde o texto que crescia parou, ou aparece de uma vez (a que veio do histórico, ou
 * curta). No rodapé, o que o turno fez (os passos abrem embaixo), o que a memória trouxe e o «Ouvir». */
function Reply({ id, ws, text, brief, turn, speaking, does }: { id: string; /** A frente que a escreveu. */ ws?: string; text: string; brief?: boolean; turn?: Turn; speaking: boolean; does: Does }) {
  const k = key(text)
  const from = k ? revealed.get(k) : undefined
  return (
    <div className="resposta" data-m={id} data-era={`v:${ws}`} data-home="conversa">
      {/* A frase de andamento antes de uma ferramenta fica mais apagada e sem o «Ouvir». */}
      {brief || from === undefined || from >= text.length ? <Markdown text={text} className={brief ? 'text remark' : 'text'} /> : <Paced text={text} from={from} />}
      {turn ? (
        <Foot turn={turn} recall={does.recall}>
          {!brief && <Listen speaking={speaking} go={() => does.speak(id, text)} />}
        </Foot>
      ) : (
        (!brief || speaking) && (
          <div className="rodape so">
            <Listen speaking={speaking} go={() => does.speak(id, text)} />
          </div>
        )
      )}
    </div>
  )
}

const Listen = ({ speaking, go }: { speaking: boolean; go: () => void }) => (
  <button className="ouvir" data-testid="ouvir" aria-label={speaking ? 'Parar leitura' : 'Ouvir resposta'} aria-pressed={speaking} title={speaking ? 'Parar' : 'Ouvir'} onClick={go}>
    <Icon n={speaking ? 'parar' : 'som'} size={15} />
    {speaking && 'lendo em voz alta'}
  </button>
)

/** O fim de um turno: «lembrou 2 · leu 1 arquivo». O «lembrou N» abre a memória no que ela trouxe; o resto abre os
 * passos, com o tempo e o custo no fim deles. */
function Foot({ turn, recall, children }: { turn: Turn; recall: (refs: Memo[]) => void; children?: ReactNode }) {
  const [on, setOn] = useState(false)
  // Uma conversa gravada por uma versão antiga só tem a linha com o tempo e o custo.
  const work = (turn.work || turn.line).split(' · ').filter((x) => x && !/^(\d+(,\d+)? s|US\$ .*)$/.test(x))
  const steps = turn.tools.length > 0
  return (
    <>
      <div className={`rodape ${work.length ? '' : 'so'}`} data-testid="rodape">
        {work.map((x) =>
          x.startsWith('lembrou') && turn.memory.length ? (
            <button key={x} data-testid="lembrou" title="O que a memória trouxe para esta resposta" onClick={() => recall(turn.memory)}>
              {x}
            </button>
          ) : steps ? (
            <button key={x} aria-expanded={on} onClick={() => setOn(!on)}>
              {x}
            </button>
          ) : (
            <span key={x}>{x}</span>
          ),
        )}
        {children}
      </div>
      {steps && (
        <Fold on={on}>
          <ol className="passos-feitos" data-testid="passos-da-resposta">
            {turn.tools.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
            <li>{[turn.ws !== 'geral' && turn.ws, `${turn.secs.toFixed(1).replace('.', ',')} s`, `US$ ${turn.cost.toFixed(2).replace('.', ',')}`].filter(Boolean).join(' · ')}</li>
          </ol>
        </Fold>
      )}
      {turn.interrupted && <p className="nota">Interrompida.</p>}
      {turn.error && <p className="nota warn">Não deu certo: {turn.error}</p>}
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
      <p className="passo" data-testid="escrevendo" role="status">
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
    <p className={`recibo ${m.error ? 'erro' : ''}`} data-testid={`dito-${m.n}`}>
      {m.error && <span>{m.error}</span>}
      {m.error && (
        <button className="link" onClick={() => retell(m.n, m.text)}>
          tentar de novo
        </button>
      )}
      <button className="link" onClick={() => setDraft(m.text)}>
        editar
      </button>
      <button className="link" onClick={() => retell(m.n)}>
        tirar
      </button>
    </p>
  )
}

/** Debaixo da mensagem que espera o operador: o que o leme precisa saber dele. Com a resposta logo abaixo
 * (`replied`), a pergunta que a termina não se repete. */
export function Asked({ a, replied, dismiss }: { a: Asking; replied?: boolean; dismiss: (id: string) => void }) {
  return (
    <p className="recibo espera" data-testid={`pedido-${a.id}`} title={a.note}>
      <span>precisa de você{replied && a.note.endsWith('?') ? '' : `: ${a.note}`}</span>
      <button className="link" onClick={() => dismiss(a.id)}>
        já resolvi
      </button>
    </p>
  )
}

/** O texto do cérebro em markdown (`markdown.ts`), desenhado de novo só quando ele muda. */
export const Markdown = memo(function Markdown({ text, className = 'text', testId }: { text: string; className?: string; testId?: string }) {
  return <div className={`${className} md`} data-testid={testId} dangerouslySetInnerHTML={{ __html: render(text) }} />
})

/** O que o operador disse, à direita. Embaixo, o que o leme fez com isso ou precisa saber. */
export function Mine({ id, images = [], text, held, children }: { id?: string | null; images?: string[]; text: string; /** Espera o núcleo que sobe. */ held?: boolean; children?: ReactNode }) {
  // «@fretes …»: a frente a que a mensagem foi.
  const at = text.match(/^@[\p{L}\w-]+/u)?.[0] ?? ''
  return (
    <div className="minha" data-m={id ?? undefined} data-home="conversa" data-from="caixa">
      <div className={`mine balao ${held ? 'held' : ''}`}>
        {images.length > 0 && (
          <div className="fotos">
            {images.map((x, i) => (
              <Thumb key={x} id={x} n={i + 1} />
            ))}
          </div>
        )}
        {text && (
          <p>
            {at && <b className="arroba">{at}</b>}
            {text.slice(at.length)}
          </p>
        )}
      </div>
      {children}
    </div>
  )
}

/** Um item da conversa como veio do núcleo, desenhado de novo só quando ele muda. */
export const Entry = memo(function Entry({ it, turn, keys, age, asked, speaking, does }: { it: Item; /** O turno que escreveu a resposta. */ turn?: Turn; keys: boolean; /** De quando é um cartão que não é de agora. */ age: string | null; asked?: Asking; speaking: boolean; does: Does }) {
  switch (it.k) {
    case 'mine':
      return (
        <Mine id={it.id ?? (it.told ? `dito:${it.told.n}` : replyId(it))} images={it.images} text={it.text}>
          {it.told && <ToldTools m={it.told} retell={does.retell} />}
          {asked && <Asked a={asked} replied dismiss={does.dismiss} />}
        </Mine>
      )
    case 'route':
      // A conversa trocou de frente sem o operador pedir: a linha se destaca e oferece voltar.
      return (
        <p className="nota route switched" data-m={replyId(it)} data-home="conversa">
          {it.line}
          <button className="link" data-testid="voltar" onClick={() => does.send(`/mover ${it.back}`)}>
            voltar para {it.back}
          </button>
        </p>
      )
    case 'text':
      return <Reply id={it.id} ws={it.ws} text={it.text} brief={it.brief} turn={turn} speaking={speaking} does={does} />
    case 'done':
      // O turno que acabou sem uma resposta escrita: só o rodapé.
      return (
        <div className="resposta" data-m={replyId(it)} data-era={`v:${it.turn.ws}`} data-home="conversa">
          <Foot turn={it.turn} recall={does.recall} />
        </div>
      )
    case 'card':
      return <ActionCard c={it} decide={does.decide} keys={keys} age={age} />
    case 'event':
      return null
    case 'note':
      return it.level === 'rule' ? <p className="divisa" data-m="divisa" data-home="conversa">{opened()}</p> : <p className={`nota ${it.level}`} data-m={replyId(it)} data-home="conversa">{it.text}</p>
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
    <p className="nota guardado" data-testid="guardado" data-m={`k:${id}`} data-home="conversa">
      <Icon n="memoria" size={14} />
      <span>
        {undone ? 'Desfeito: ' : 'Guardei na memória: '}
        {undone ? <s>{text}</s> : text}
      </span>
      {!undone && (
        <button
          className="link"
          onClick={() => {
            invalid({ kind: 'fato', id: String(id) }, false)
            setUndone(true)
          }}
        >
          Desfazer
        </button>
      )}
    </p>
  )
}
