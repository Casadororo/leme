// A conversa: cada item como veio do núcleo, a resposta que cresce no ritmo de leitura, o pensamento e o que se pode
// fazer com cada mensagem.
import { memo, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type ReactNode } from 'react'
import { ActionCard } from './ActionCard'
import { age, front, layout, nextAge, ofTask, replyId, spot, work, type Chat, type Item, type Proposal, type Row, type Turn } from './chat'
import { Icon } from './icons'
import { Fold, Helm } from './Mark'
import { calm, Moves } from './Mover'
import { patch, render, tidy } from './markdown'
import { ASKS, ended, useTick } from './pieces'
import { Thumb } from './pictures'
import { Day, isToday } from './Day'
import type { Goto } from './notify'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { Memo } from './protocol/Memo'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import { Stub, receipts, type Receipt } from './Receipt'
import { Ask, Batch, Block, Notice, Notices, Question } from './Results'
import { WORDS } from './words'

/** Quando a janela abriu: a divisa entre a conversa de antes e a de agora. */
const OPENED = new Date()
const opened = () => {
  const day = OPENED.toDateString() === new Date().toDateString() ? 'hoje' : OPENED.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit' })
  return `reaberto ${day} às ${OPENED.toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' })}`
}

/** O que se faz com uma peça da conversa. */
export type Does = {
  decide: (id: number, c: Choice, text?: string) => void
  /** Para uma resposta só, a do turno `ws`: as outras em andamento continuam. */
  halt: (ws: string) => void
  send: (line: string) => boolean
  /** Leva ao que espera, onde quer que esteja. */
  go: (to: Goto) => void
  recall: (refs: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  retell: (n: number, text?: string) => boolean
  answer: (id: string, text: string) => boolean
  /** Começa a próxima etapa de um trabalho: `text` é o que o botão mostra. */
  next: (id: string, text: string) => boolean
  dismiss: (id: string) => boolean
  again: (id: string) => void
}

/** As linhas de uma conversa, com o que se conta delas: a última pergunta de cada tarefa (a que ainda espera), quantas são
 * coisa que se lê (a rota e o fim do turno não), para o «N novas», e o que está sendo escrito no lugar em que vai ficar. */
export function useRows(items: Item[], tasks: Record<string, Task>) {
  const list = useMemo(() => layout(items), [items])
  const lastAsk = useMemo(() => new Map(list.flatMap((r) => (r.k === 'ask' && r.e.task ? [[r.e.task, r.e.id] as const] : []))), [list])
  const said = list.filter((r) => r.k !== 'item' || !['route', 'done', 'cite'].includes(r.it.k)).length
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
  return it.k === 'card' ? `c:${it.p.id}` : it.k === 'text' || it.k === 'cite' ? it.id : it.k === 'kept' ? `k:${it.id}` : it.k === 'mine' && it.id ? it.id : null
}

export function Rows({ rows: { list, lastAsk, now }, from = 0, going, tasks, opened = null, keyCard, asked, does, live = true }: { rows: ReturnType<typeof useRows>; /** A primeira linha que se desenha. */ from?: number; /** O que se escreve agora: na principal, o das frentes; na ficha, só o dela (`only`). */ going: { chat: Chat; only?: string }; tasks: Record<string, Task>; /** A ficha aberta: o resultado dela não oferece abri-la. */ opened?: string | null; /** O cartão que as teclas da caixa vazia decidem. */ keyCard: Proposal | null; /** As mensagens que esperam uma resposta do operador. */ asked: Map<string, Asking>; does: Does; /** O que chega já é ao vivo, e não a conversa de antes sendo reenviada. */ live?: boolean }) {
  // Um resultado entra acima do que espera: a linha segue a mesma (com o que se digitou nela), seja qual for a posição.
  const keys = new Set<string>()
  // O que vem depois e não conta: outra que terminou, uma nota, o fim do turno e o começo de uma que ainda anda.
  const passes = (r: Row) => r.k === 'ends' || (r.k === 'item' && (r.it.k === 'note' || r.it.k === 'done')) || (r.k === 'start' && !!r.e.task && !!tasks[r.e.task] && !ended(tasks[r.e.task]))
  const last = (i: number) => list.slice(i + 1).every(passes)
  const { chat, only } = going
  // O começo de uma tarefa segue sendo ele: é embaixo dele que a resposta dela se escreve.
  const items = useMemo(() => list.map((r): Item => (r.k === 'item' ? r.it : r.k === 'start' ? { k: 'event', e: r.e } : { k: 'note', level: 'dim', text: '' })), [list])
  const { fates, queue, agenda, offline } = chat
  const said = useMemo(() => receipts(items, { fates, queue, agenda, offline, tasks }), [items, fates, queue, agenda, offline, tasks])
  // O que se escreve agora cresce onde a resposta vai ficar: embaixo da mensagem dela, e acima do cartão que ela propôs.
  const growing = new Map<number, ReactNode[]>()
  const active = writing(chat, only)
  for (const ws of active) {
    const at = spot(items, ws, chat.answers[ws])
    growing.set(at, [...(growing.get(at) ?? []), <Going key={`v:${ws}`} chat={chat} ws={ws} named={!only && !chat.answers[ws] && front(ws) !== chat.turnWs} halt={active.length > 1 && chat.answers[ws] ? does.halt : undefined} live={live} />])
  }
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
          <Entry key={key} it={it} turn={turn} still={it.k === 'text' && !turn && !!chat.halted[it.ws ?? '']} keys={it.k === 'card' && it.p === keyCard} age={it.k === 'card' ? age(it.p.at, now) : null} asked={it.k === 'mine' && it.id ? asked.get(it.id) : undefined} receipt={it.k === 'mine' && it.id ? said.get(it.id) : undefined} does={does} live={live} />
        )
      }
      case 'start': {
        const t = r.e.task ? tasks[r.e.task] : undefined
        // O resultado entra onde o aviso do fim chega, um instante depois: aqui em cima, ele só passaria.
        if (t && ended(t) && t.kind !== 'analise') return null
        return t ? <Block key={key} t={t} opened={opened} does={does} last={last(i)} /> : <Notice key={key} e={r.e} open={does.send} />
      }
      case 'ends':
        return <Batch key={key} es={r.es} tasks={tasks} last={last(i)} opened={opened} does={does} />
      case 'ask': {
        const t = r.e.task ? tasks[r.e.task] : undefined
        return <Ask key={key} e={r.e} t={t} open={t?.state === ASKS && lastAsk.get(t.id) === r.e.id} answer={does.answer} go={does.send} />
      }
      case 'events':
        if (isToday(r.es[0])) return <Day key={key} e={r.es[0]} chat={going.chat} does={does} />
        return r.es.length === 1 ? <Notice key={key} e={r.es[0]} open={does.send} /> : <Notices key={key} list={r.es} open={does.send} />
    }
  })
  return [...drawn, null].flatMap((row, i) => (i < from ? [] : [...(growing.get(i) ?? []), row]))
}

/** Os turnos que pensam ou escrevem agora nesta conversa; `only`, a de uma tarefa. A que tem uma análise rodando e ainda
 * não escreve fica de fora: a linha da análise mostra o que se faz. */
function writing(chat: Chat, only?: string): string[] {
  const analyzing = new Set(Object.values(chat.tasks).flatMap((t) => (t.kind === 'analise' && t.state === 'rodando' ? [t.ws ?? ''] : [])))
  const all = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])]
  if (!all.length) return chat.busy && !only && !analyzing.size ? [chat.turnWs] : []
  return all.filter((ws) => (only ? ws === only : !ofTask(ws)) && (chat.partial[ws] || !analyzing.has(ws))).sort()
}

/** Um turno em andamento: o que ele faz agora, até o texto começar e tomar o lugar disso. */
function Going({ chat, ws, named, halt, live = true }: { chat: Chat; ws: string; /** Não se sabe a que mensagem ela responde: diz de que frente é. */ named: boolean; /** Há outra em andamento: esta se para sozinha. */ halt?: Does['halt']; /** Só marca a frente como escrita nesta tela quando o turno corre ao vivo. */ live?: boolean }) {
  const step = chat.live[ws]
  // A cada desenho, sem lista de dependências: cada resposta que nasce apaga a marca, e o turno segue depois de uma frase
  // de andamento.
  useEffect(() => {
    if (live) wrote.add(ws)
  })
  return (
    <div className="resposta escreve" data-m={`v:${ws}`} data-home="conversa">
      {named && <p className="de-onde">{front(ws)}</p>}
      {chat.partial[ws] ? <Paced text={chat.partial[ws]} ws={ws} testId="partial" still={!!chat.halted[ws]} /> : <Thinking tools={step?.tools.length ? step.tools : step?.line ? [step.line] : []} />}
      {halt && !chat.halted[ws] && (
        <button className="parar" aria-label="Parar só esta resposta" title="Parar só esta resposta" onClick={() => halt(ws)}>
          <Icon n="parar" size={12} />
        </button>
      )}
    </div>
  )
}

/** O que o cérebro ou um trabalho faz agora, igual nas duas conversas: ao lado do timão, uma palavra à toa, que troca de
 * tempo em tempo; embaixo dela, o último passo de verdade. O timão anda um raio a cada passo. Quem usa leitor de tela ouve
 * só «pensando» e os passos; com o movimento reduzido, a palavra fica. `still`: ele espera algo de fora, então o timão
 * para, não há palavra e o passo fica ao lado dele. */
function Thinking({ tools = [], still, testid = 'live' }: { tools?: string[]; still?: boolean; testid?: string }) {
  const [first] = useState(() => Math.floor(Math.random() * WORDS.length))
  const word = WORDS[(first + 7 * useTick(!calm.matches && !still, 4000)) % WORDS.length]
  return (
    <p className="passo" data-testid={testid} role="status">
      <Helm n={tools.length + 1} on={!still} />
      {!still && (
        <span key={word} className="entra palavra" data-testid="palavra" aria-hidden>
          {word}…
        </span>
      )}
      {tools.length ? (
        <span key={`${tools.length} ${tools.at(-1)}`} className="entra" data-testid="passo-de-agora">
          {tools.at(-1)}
        </span>
      ) : (
        <span className="sr-only">pensando</span>
      )}
    </p>
  )
}

/** Quanto já se vê do que cada frente escreve agora: a resposta inteira, quando chega, continua dali em vez de pular para
 * o fim. Uma resposta curta não entra: o que falta dela é pouco. */
const revealed = new Map<string, { text: string; shown: number }>()
const SHORT = 80
/** De onde continua a resposta `text`, que acabou de chegar inteira. O começo do texto a distingue de outra da mesma
 * frente que volta à tela (ao rolar para cima) enquanto esta se escreve. */
const resume = (ws: string, text: string) => {
  const m = revealed.get(ws)
  return m && m.text.length >= SHORT && m.shown < text.length && text.startsWith(m.text.slice(0, SHORT)) ? m.shown : null
}

/** As frentes que escreviam nesta tela: o rodapé da resposta que elas terminam entra; o da que já estava lá, não. */
const wrote = new Set<string>()

/** Limpa o estado transitório de escrita ao reiniciar o núcleo sem recarregar a janela. */
export function resetTalk() {
  wrote.clear()
  revealed.clear()
}

/** O texto que chega mais rápido do que se lê (o cérebro escreve ~280 letras por segundo) aparece num
 * ritmo de leitura: ~65 letras por segundo, e mais rápido quando fica para trás, nunca mais de 1,5 s
 * atrás do que já chegou. */
function Paced({ text, from = 0, ws, testId, still, full }: { text: string; from?: number; /** A frente que escreve: a resposta dela continua daqui. */ ws?: string; testId?: string; /** O operador mandou parar: fica no que já se via. */ still?: boolean; /** Apareceu inteiro. */ full?: () => void }) {
  const [shown, setShown] = useState(from)
  const latest = useRef(text)
  latest.current = text
  /** Onde a revelação está, com a fração de letra que um quadro curto deixa. */
  const at = useRef(from)
  // Anda nos quadros da tela, pelo tempo que passou, e só enquanto falta texto: um relógio próprio anda aos trancos ao
  // lado deles. Um pedaço novo não o reinicia.
  const behind = shown < text.length
  useEffect(() => {
    if (!behind || still) return
    let before = performance.now()
    let frame = requestAnimationFrame(function tick(now) {
      const secs = Math.min(0.1, Math.max(0, now - before) / 1000)
      before = now
      const len = latest.current.length
      at.current = Math.min(len, at.current + secs * Math.max(66, (len - at.current) / 1.5))
      setShown(Math.floor(at.current))
      frame = requestAnimationFrame(tick)
    })
    return () => cancelAnimationFrame(frame)
  }, [behind, still])
  useEffect(() => void (ws !== undefined && revealed.set(ws, { text, shown })), [ws, text, shown])
  useEffect(() => () => void (ws !== undefined && revealed.delete(ws)), [ws])
  useEffect(() => {
    if (!behind) full?.()
  }, [behind, full])
  return <Markdown text={tidy(text.slice(0, shown))} testId={testId} />
}

/** Uma resposta inteira: continua de onde o texto que crescia parou, ou aparece de uma vez (a que veio do histórico, ou
 * curta). No rodapé, que só entra com o texto todo à vista, o que o turno fez (os passos abrem embaixo) e o que a memória
 * trouxe. */
function Reply({ id, ws, text, brief, cut, fresh: arrived, still, turn, does, live = true }: { id: string; /** A frente que a escreveu. */ ws?: string; text: string; brief?: boolean; cut?: boolean; /** Chegou inteira agora: aparece no ritmo de leitura. */ fresh?: boolean; still?: boolean; turn?: Turn; does: Does; live?: boolean }) {
  // Lido uma vez, quando ela nasce: o que outra escreve depois não a muda.
  // Com menos movimento, ou com a janela escondida, a que chegou aparece inteira.
  const [from] = useState(() => (arrived ? (calm.matches || document.hidden ? null : 0) : resume(ws ?? '', text)))
  const [whole, full] = useReducer(() => true, from === null)
  const growing = !brief && !cut && !whole
  const [fresh] = useState(() => live && wrote.has(ws ?? ''))
  useEffect(() => void wrote.delete(ws ?? ''), [ws])
  return (
    <div className={`resposta ${growing ? 'escreve' : ''}`} data-m={id} data-era={`v:${ws}`} data-home="conversa">
      {/* A frase de andamento antes de uma ferramenta fica mais apagada. */}
      {growing ? <Paced text={text} from={from ?? 0} full={full} still={still} /> : <Markdown text={text} className={brief ? 'text remark' : 'text'} />}
      {!growing && turn && <Foot turn={turn} recall={does.recall} fresh={fresh} />}
    </div>
  )
}

/** O fim de um turno: «lembrou 2 · leu 1 arquivo». O «lembrou N» abre a memória no que ela trouxe; o resto abre os
 * passos, com o tempo e o custo no fim deles. */
function Foot({ turn, recall, fresh }: { turn: Turn; recall: (refs: Memo[]) => void; /** Acabou agora. */ fresh?: boolean }) {
  const [on, setOn] = useState(false)
  const moves = useContext(Moves)
  // Uma conversa gravada por uma versão antiga só tem a linha com o tempo e o custo.
  // Que dela nasceu um trabalho ou uma pesquisa, quem diz é o recibo da mensagem.
  const parts = work(turn.work || turn.line)
  const steps = turn.tools.length > 0
  return (
    <>
      <div className={`rodape ${parts.length ? '' : 'so'} ${fresh ? 'entra' : ''}`} data-testid="rodape">
        {parts.map((x) =>
          x.startsWith('lembrou') && turn.memory.length ? (
            <button key={x} data-testid="lembrou" title="O que a memória trouxe para esta resposta" onClick={() => recall(turn.memory)}>
              {x}
            </button>
          ) : steps ? (
            <button key={x} aria-expanded={on} onClick={() => (setOn(!on), moves())}>
              {x}
            </button>
          ) : (
            <span key={x}>{x}</span>
          ),
        )}
      </div>
      {steps && (
        <Fold on={on}>
          <ol className="passos-feitos" data-testid="passos-da-resposta">
            {turn.tools.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
            <li>{[front(turn.ws) !== 'geral' && front(turn.ws), `${turn.secs.toFixed(1).replace('.', ',')} s`, `US$ ${turn.cost.toFixed(2).replace('.', ',')}`].filter(Boolean).join(' · ')}</li>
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

/** O fim da conversa com um trabalho: o passo de agora (ou o que ele espera), o mesmo timão da conversa principal
 * enquanto ele não recebeu a última mensagem e, com ele parado numa pergunta, as opções para responder com um clique. */
export function Answering({ t, talk, answer }: { t?: Task; talk: Told[]; answer: Does['answer'] }) {
  const last = talk.at(-1)
  const mine = last && last.from === null && last.error === null
  const unread = mine && last.read === null
  if (unread || (t?.state === 'rodando' && t.progress)) {
    const doing = !unread && t?.progress
    return <Thinking testid="escrevendo" tools={doing ? [doing] : []} still={!unread && t?.waiting} />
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
  const box = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => patch(box.current!, render(text)), [text])
  return <div ref={box} className={`${className} md`} data-testid={testId} />
})

/** O que o operador disse, à direita. Embaixo, o que o leme fez com isso ou precisa saber. */
export function Mine({ id, images = [], text, held, old, children }: { id?: string | null; images?: string[]; text: string; /** Espera o núcleo que sobe. */ held?: boolean; /** Já estava na ficha quando ela abriu: não sai da caixa. */ old?: boolean; children?: ReactNode }) {
  // «@fretes …»: a frente a que a mensagem foi.
  const at = text.match(/^@[\p{L}\w-]+/u)?.[0] ?? ''
  return (
    <div className="minha" data-m={id ?? undefined} data-home="conversa" data-from={old ? undefined : 'caixa'}>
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
export const Entry = memo(function Entry({ it, turn, still, keys, age, asked, receipt, does, live = true }: { it: Item; /** O turno que escreveu a resposta. */ turn?: Turn; /** O operador mandou parar a frente dela. */ still?: boolean; keys: boolean; /** De quando é um cartão que não é de agora. */ age: string | null; asked?: Asking; receipt?: Receipt; does: Does; live?: boolean }) {
  switch (it.k) {
    case 'mine':
      return (
        <Mine id={it.id ?? (it.told ? `dito:${it.told.n}` : replyId(it))} images={it.images} text={it.text} old={!!it.told && !it.fresh}>
          {it.told && <ToldTools m={it.told} retell={does.retell} />}
          {asked ? <Asked a={asked} replied dismiss={does.dismiss} /> : receipt && <Stub r={receipt} open={does.send} go={does.go} again={does.again} />}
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
      return <Reply id={it.id} ws={it.ws} text={it.text} brief={it.brief} cut={it.cut} fresh={it.fresh} still={still} turn={turn} does={does} live={live} />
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
    case 'cite':
      return (
        <button className="cita" data-testid="cita" data-m={it.id} data-home="conversa" title="Ir ao seu pedido" onClick={() => does.go({ k: 'mine', id: it.of })}>
          {it.text}
        </button>
      )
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
