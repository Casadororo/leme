// A conversa na tela, feita do que o núcleo manda. Nenhuma regra de produto aqui (o núcleo já
// decidiu tudo): só onde cada coisa aparece e o que substitui o quê.
import type { Goto } from './notify'
import { ASKS } from './pieces'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { First } from './protocol/First'
import type { Level } from './protocol/Level'
import type { Memory } from './protocol/Memory'
import type { Opened } from './protocol/Opened'
import type { Linked } from './protocol/Linked'
import type { Out } from './protocol/Out'
import type { Queued } from './protocol/Queued'
import type { Rule } from './protocol/Rule'
import type { Scheduled } from './protocol/Scheduled'
import type { SessionRow } from './protocol/SessionRow'
import type { Settings } from './protocol/Settings'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import type { Pull } from './protocol/Pull'
import type { Waiting } from './protocol/Waiting'

type Of<T extends Out['t']> = Extract<Out, { t: T }>
export type Proposal = Of<'proposal'>
export type Decided = Of<'decided'>
export type Turn = Of<'done'>
export type Event = Of<'event'>
/** O que virou uma mensagem do operador. */
export type Fate = Of<'fate'>

export type Item =
  /** `images`: os ids das imagens da mensagem, que a tela pede ao núcleo para mostrar. `told`: a
   * mensagem é para um trabalho, com o pé em que ela está. `id`: o do pedido, quando ela é um (`Asking`). */
  | { k: 'mine'; text: string; images: string[]; told?: Told; /** Chegou com a ficha aberta. */ fresh?: boolean; id?: string | null; /** O turno que a leu e ainda responde. */ by?: string; /** Um turno que a leu já acabou. */ over?: true }
  /** `back`: a frente de onde a conversa saiu sem o operador pedir; a linha oferece voltar. */
  | { k: 'route'; ws: string; why: string; line: string; back?: string | null }
  /** `brief`: só uma frase de andamento antes de uma ferramenta. */
  | { k: 'text'; id: string; text: string; brief?: boolean; ws?: string; /** O turno parou no meio: o que chegou aparece de uma vez. */ cut?: boolean; /** Chegou com a ficha aberta: aparece no ritmo de leitura. */ fresh?: boolean }
  | { k: 'done'; turn: Turn }
  /** `edited`: o operador editou o texto e ele voltou do núcleo; pede o Enter de novo. `tap`: o clique
   * que a tela já mostra, antes de o núcleo responder. `run`: o núcleo confirmou que roda (`cancel`:
   * ainda dá para cancelar). `checked`: a conferência que chegou depois do «feito». */
  | { k: 'card'; p: Proposal; decided: Decided | null; edited: boolean; tap: Choice | null; run: { cancel: boolean } | null; checked: { line: string; ok: boolean } | null }
  | { k: 'event'; e: Event }
  | { k: 'note'; level: Level; text: string }
  /** O que o operador mandou guardar na memória, pelo id do fato. */
  | { k: 'kept'; id: number; text: string }
  /** A mensagem `of`, citada em cima de uma resposta a ela que chegou tarde (`late`). */
  | { k: 'cite'; id: string; of: string; text: string }

export type Card = Extract<Item, { k: 'card' }>
type Cite = Extract<Item, { k: 'cite' }>

/** O pensamento de um turno em andamento: a linha contada, os últimos passos em palavras e desde
 * quando (o relógio do «Pensando»). */
export type Live = { line: string; tools: string[]; since: number }

export type Chat = {
  items: Item[]
  /** Os passos de cada turno em andamento, pela chave dele (`front`): várias respostas correm juntas. A próxima
   * linha do turno os substitui, e o texto que começa a chegar os esconde. */
  live: Record<string, Live>
  /** O texto que cada turno está escrevendo, até o bloco chegar inteiro (`text`) ou o
   * turno acabar. */
  partial: Record<string, string>
  /** Os turnos em andamento que já deixaram texto na conversa: os passos dele ficam curtos,
   * para o texto seguinte tomar o lugar deles sem a conversa pular. */
  spoke: Record<string, true>
  /** A frente do último turno mostrado: a resposta de outra frente que chega no meio vem com o nome
   * dela antes. */
  turnWs: string
  /** A que mensagem responde cada turno, pelo id dela. */
  answers: Record<string, string | null>
  /** Os turnos que o operador mandou parar: o texto deles não anda até o núcleo dizer que o turno acabou. */
  halted: Record<string, true>
  /** O que virou cada mensagem, pelo id dela. */
  fates: Record<string, Fate>
  /** O Claude não responde por falta de rede. */
  offline: boolean
  front: string
  /** As frentes ligadas à atual (`links.toml`). */
  links: Linked[]
  busy: boolean
  /** As tarefas da lateral, pelo id: a última versão de cada uma que o núcleo mandou. */
  tasks: Record<string, Task>
  /** A tarefa que o núcleo abriu na ficha, ao lado: `task` com o pedido e o resultado inteiros. Só `note`: por que não
   * abriu; `note` com `task`: por que só se lê. */
  side: { id: string; task: Opened | null; note: string | null } | null
  /** A conversa de cada tarefa aberta, pelo id; a principal fica em `items`. */
  sides: Record<string, Item[]>
  /** A conversa com cada trabalho aberto, pelo id, como o núcleo a guardou. */
  talks: Record<string, Told[]>
  /** A ficha cuja conversa já chegou desde que abriu, e o número do que o trabalho disse depois disso. */
  talked: string
  fresh: number[]
  /** As mensagens que esperam o turno da frente delas, na ordem. */
  queue: Queued[]
  /** As configurações do app, como o núcleo as guardou; antes da primeira, nenhuma. */
  settings: Settings | null
  agy: boolean
  /** As ordens agendadas e os lembretes ativos, a próxima primeiro. */
  agenda: Scheduled[]
  /** As análises nas pastas dos repositórios que não foram encerradas, a mais recente primeiro. */
  analyses: SessionRow[]
  /** Os PRs parados por causa do operador, o que mais trava primeiro. */
  waiting: Waiting[]
  /** O painel dos PRs: os abertos e os que entraram hoje. */
  prs: Pull[]
  /** Quando o GitHub foi olhado e respondeu, pela última vez. */
  prsAt: number | null
  /** Os pedidos que esperam uma resposta do operador, o mais antigo primeiro. */
  asking: Asking[]
  /** As regras de trabalho que valem agora, as padrão e as do operador. */
  rules: Rule[]
  /** O primeiro uso: as pastas a oferecer, até a pessoa escolher ou mandar uma mensagem. */
  first: First | null
  /** Quando o operador decidiu, ou um cartão chegou, mudou ou ganhou as teclas: uma tecla logo depois não
   * decide nada (`early`). */
  tapAt: number
  /** Quantas vezes a estrutura da tela mudou, e não só um texto dela: é quando as peças andam (`Mover`). */
  moves: number
}

export const empty: Chat = { items: [], live: {}, partial: {}, spoke: {}, turnWs: '', answers: {}, halted: {}, fates: {}, offline: false, front: 'geral', links: [], busy: false, tasks: {}, side: null, sides: {}, talks: {}, talked: '', fresh: [], queue: [], settings: null, agy: false, agenda: [], analyses: [], waiting: [], prs: [], prsAt: null, asking: [], rules: [], first: null, tapAt: 0, moves: 0 }

const replyIds = new WeakMap<object, string>()
let replies = 0

/** O id de uma peça da conversa que o núcleo não numera: um por objeto. O da resposta é um por `text` que o
 * núcleo manda, também quando duas respostas dizem o mesmo. */
export function replyId(line: object): string {
  let id = replyIds.get(line)
  if (!id) replyIds.set(line, (id = `reply-${++replies}`))
  return id
}

/** A frente de um turno. A chave de um turno é a frente dele, ou `frente#3` quando ele responde ao lado de outro. */
export const front = (key: string): string => key.split('#')[0]

/** O registro sem o turno. */
function without<T>(r: Record<string, T>, ws: string): Record<string, T> {
  if (!(ws in r)) return r
  const copy = { ...r }
  delete copy[ws]
  return copy
}

/** `fresh`: o núcleo vai mandar a conversa desde o começo (a tela religou). */
export type Action = Out | { t: 'fresh' } | { t: 'tap'; id: number; choice: Choice; now: number } | { t: 'hold'; now: number } | { t: 'halt'; /** Só este turno. */ ws?: string }

/** O mesmo intervalo do núcleo (`ENTER_GUARD`), com folga para a ida e a volta. */
export const ENTER_GUARD = 1200

/** O nome da proposta já é a primeira linha do texto dela (um card): quem a apresenta diz o verbo, e não o nome duas vezes. */
export const headed = (p: Proposal) => p.text.startsWith(p.title)

/** O cartão que espera a decisão, com os botões à mostra. */
const waits = (it: Item): it is Card => it.k === 'card' && it.decided === null && it.run === null && it.tap === null

/** A conversa é de uma tarefa (`pesquisa:…`, `trabalho:…`), e não de uma frente. */
export const ofTask = (ws?: string | null) => !!ws?.includes(':')

/** Os cartões não expiram, e pode haver vários esperando: as teclas são do primeiro que chegou depois da
 * última mensagem do operador, e ficam com ele até ele se decidir, para o que chega depois não tomar o
 * Enter dele. Se todos são de antes dela, do último, o mais perto da caixa. `side`: as da conversa da
 * ficha, que tem a caixa dela. */
export function nextCard(c: Chat, side?: string): Proposal | null {
  const shown = side ? (c.sides[side] ?? []) : c.items
  let key: Proposal | null = null
  let before = false
  for (let i = shown.length - 1; i >= 0; i--) {
    const it = shown[i]
    if (it.k === 'mine') {
      if (key) return key
      before = true
    }
    if (waits(it)) {
      key = it.p
      if (before) return key
    }
  }
  return key
}

/** O que espera o operador, em qualquer conversa: os pedidos sem resposta dele, os cartões por decidir e
 * as tarefas que perguntam. */
export const needs = (c: Chat): Goto[] => [
  ...c.asking.map((a) => ({ k: 'request' as const, id: a.id })),
  ...[c.items, ...Object.values(c.sides)].flatMap((items) => items.filter(waits).map((it) => ({ k: 'card' as const, id: String(it.p.id) }))),
  ...Object.values(c.tasks).flatMap((t) => (t.state === ASKS ? [{ k: 'question' as const, id: t.id }] : [])),
]

/** Logo depois de uma decisão, ou de um cartão chegar, mudar ou ganhar as teclas, a tecla não decide: ela
 * foi apertada antes de o operador ver o que está ali. O núcleo faz o mesmo. */
export const early = (c: Chat, now: number): boolean => now - c.tapAt < ENTER_GUARD

/** O que a caixa pede ao cartão das teclas: vazia aprova (num T3, o núcleo diz o nome que falta), `x`
 * recusa, `e` edita, a tecla de trocar com o valor troca, e o nome digitado de um T3 o aprova. Outra
 * coisa é mensagem. */
export function keyFor(p: Proposal, text: string): { choice: Choice; text?: string } | null {
  const t = text.trim()
  if (!t) return { choice: 'approve' }
  if (t === 'x') return { choice: 'refuse' }
  if (t === 'e' && p.editable) return { choice: 'edit' }
  if (p.confirm && t === p.confirm) return { choice: 'approve', text: t }
  if (p.swap && t.startsWith(`${p.swap.key} `)) return { choice: 'board', text: t.slice(p.swap.key.length).trim() }
  return null
}

/** De quando é um cartão que não é de agora (mais de uma hora): «de hoje às 14:10», «de ontem às 14:10»,
 * «de 14/12 às 19:07». */
export function age(at: number, now: number): string | null {
  if (!at || now - at < HOUR) return null
  const d = new Date(at)
  const day = (t: number) => new Date(t).setHours(0, 0, 0, 0)
  const two = (n: number) => String(n).padStart(2, '0')
  const days = Math.round((day(now) - day(at)) / (24 * HOUR))
  return `de ${days === 0 ? 'hoje' : days === 1 ? 'ontem' : `${two(d.getDate())}/${two(d.getMonth() + 1)}`} às ${two(d.getHours())}:${two(d.getMinutes())}`
}

/** Quando a idade de um cartão muda na tela: uma hora depois de ele nascer, e a cada meia-noite. */
export function nextAge(at: number, now: number): number {
  return now - at < HOUR ? at + HOUR : new Date(now).setHours(24, 0, 0, 0)
}

export const HOUR = 3_600_000

/** Um passo da conversa. O cartão que chega ou muda, e o que ganha as teclas, abrem o intervalo em que uma
 * tecla não decide. */
export function step(c: Chat, o: Action): Chat {
  const after = apply(c, o)
  const next = moved(c, after) ? { ...after, moves: c.moves + 1 } : after
  if (next.items === c.items && next.sides === c.sides && next.side === c.side) return next
  const keyed = (x: Chat) => `${nextCard(x)?.id} ${x.side && nextCard(x, x.side.id)?.id}`
  return o.t === 'proposal' || keyed(next) !== keyed(c) ? { ...next, tapAt: Date.now() } : next
}

const shape = (tasks: Chat['tasks']) => Object.values(tasks).map((t) => `${t.id} ${t.state} ${t.plan.length} ${t.told.length}`).join()
const same = (a: object, b: object) => a === b || Object.keys(a).join() === Object.keys(b).join()
const moved = (a: Chat, b: Chat) =>
  a.items !== b.items ||
  a.sides !== b.sides ||
  a.talks !== b.talks ||
  a.side !== b.side ||
  a.busy !== b.busy ||
  a.queue !== b.queue ||
  a.agenda !== b.agenda ||
  a.analyses !== b.analyses ||
  a.asking !== b.asking ||
  a.waiting.length !== b.waiting.length ||
  a.fates !== b.fates ||
  a.offline !== b.offline ||
  !same(a.live, b.live) ||
  !same(a.partial, b.partial) ||
  (a.tasks !== b.tasks && shape(a.tasks) !== shape(b.tasks))

// ponytail: copia a lista a cada mensagem; uma conversa de dias pede uma estrutura que não copie.
function apply(c: Chat, o: Action): Chat {
  // O que é da conversa de uma tarefa (a mensagem, a nota, a resposta dela) vai para lá, também com a ficha fechada: ao
  // recarregar, a conversa volta antes de a ficha abrir. O `ws` diz de quem é, como no núcleo (`is_side`).
  const side = (ws?: string | null) => (ofTask(ws) ? ws! : null)
  const add = (it: Item, ws?: string | null): Chat => {
    const id = side(ws)
    if (id) return { ...c, sides: { ...c.sides, [id]: [...(c.sides[id] ?? []), it] } }
    return { ...c, items: [...c.items, it] }
  }
  // O texto ou o fim de uma frente vai para baixo da mensagem a que responde, e sai o que estava ao vivo dela.
  const answer = (ws: string, it: Item): Chat => {
    const id = side(ws)
    const items = id ? (c.sides[id] ?? []) : c.items
    const at = spot(items, ws, c.answers[ws])
    const next = [...items.slice(0, at), it, ...items.slice(at)]
    return { ...c, ...(id ? { sides: { ...c.sides, [id]: next } } : { items: next, turnWs: front(ws) || c.turnWs }), live: without(c.live, ws), partial: without(c.partial, ws) }
  }
  // O último cartão com o id: depois de um `leme rebuild` os ids recomeçam, e um cartão novo não pode
  // cair em cima de um antigo que veio da execução anterior. Ele está na conversa em que nasceu: a
  // principal ou a de uma tarefa.
  const card = (id: number): { it: Card; put: (it: Card) => Chat } | null => {
    for (const [ws, items] of [['', c.items] as const, ...Object.entries(c.sides)]) {
      for (let i = items.length - 1; i >= 0; i--) {
        const it = items[i]
        if (it.k !== 'card' || it.p.id !== id) continue
        return {
          it,
          put: (now) => {
            const next = items.map((x, j) => (j === i ? now : x))
            return ws ? { ...c, sides: { ...c.sides, [ws]: next } } : { ...c, items: next }
          },
        }
      }
    }
    return null
  }
  switch (o.t) {
    case 'fresh':
      return { ...empty, settings: c.settings, rules: c.rules, moves: c.moves }
    case 'hold':
      return { ...c, tapAt: o.now }
    case 'settings':
      return { ...c, settings: o.settings, agy: o.agy ?? c.agy }
    case 'agenda':
      return { ...c, agenda: o.items }
    case 'sessions':
      return { ...c, analyses: o.items }
    case 'rules':
      return { ...c, rules: o.rules }
    case 'waiting':
      return { ...c, waiting: o.items }
    case 'prs':
      return { ...c, prs: o.items, prsAt: o.at }
    case 'offline':
      return { ...c, offline: o.on }
    case 'welcome':
      return { ...c, first: o.first }
    case 'asking':
      return { ...c, asking: o.items }
    case 'got':
      return c // é do processo principal, que guarda a mensagem até ela chegar ao núcleo
    case 'steps':
      // Os passos entram embaixo do texto: o de antes da ferramenta já chegou inteiro e é da conversa.
      // Um bloco só de quebras de linha não vira texto: sem isto, ele tapava os passos.
      return { ...c, partial: c.partial[o.ws]?.trim() ? c.partial : without(c.partial, o.ws), live: { ...c.live, [o.ws]: { line: o.line, tools: o.tools, since: c.live[o.ws]?.since ?? Date.now() } } }
    case 'front':
      return { ...c, front: o.ws, links: o.links }
    case 'side': {
      // Outra ficha, ou a mesma reaberta: o que ela já tinha não é novo.
      const same = o.id === c.side?.id
      const next = { ...c, side: o.id ? { id: o.id, task: o.task, note: o.note } : null, talked: same ? c.talked : '', fresh: same ? c.fresh : [] }
      if (!c.side || c.side.id === o.id) return next
      // Ao fechar a ficha, o cartão dela que ainda espera vem para a principal: numa conversa fechada, nada diria que
      // ele espera.
      const left = c.sides[c.side.id] ?? []
      if (!left.some(waits)) return next
      return { ...next, items: [...c.items, ...left.filter(waits)], sides: { ...c.sides, [c.side.id]: left.filter((it) => !waits(it)) } }
    }
    case 'busy':
      return o.busy ? { ...c, busy: true } : { ...c, busy: false, live: {}, partial: {}, spoke: {} }
    case 'partial':
      return { ...c, live: without(c.live, o.ws), partial: { ...c.partial, [o.ws]: (c.partial[o.ws] ?? '') + o.text } }
    case 'task':
      return { ...c, tasks: { ...c.tasks, [o.task.id]: o.task } }
    case 'answers': {
      // O turno começou: já se vê que ele pensa, embaixo da mensagem que o abriu.
      const quiet = released(c, (id, ws) => id === o.id && ws !== o.ws)
      const live = c.busy && !c.live[o.ws] && !c.partial[o.ws] ? { ...quiet.live, [o.ws]: { line: '', tools: [], since: Date.now() } } : quiet.live
      // Um turno que começa não nasce parado: o de antes pode ter acabado sem dizer (sem rede, a mensagem volta à fila).
      const halted = without(c.halted, o.ws)
      const id = side(o.ws)
      // Ela já tinha uma resposta pela metade (a rede caiu, o leme fechou): o pedaço dá lugar à nova.
      const whole = o.again ? unfinished(id ? (c.sides[id] ?? []) : c.items, o.ws, o.id) : c.items
      const text = id ? null : late(whole, o.id)
      const items = id ? whole : whole.map((it) => (it.k === 'mine' && it.id === o.id && it.by !== o.ws ? { ...it, by: o.ws } : it))
      const kept = id ? (o.again ? { sides: { ...c.sides, [id]: items } } : {}) : { items }
      if (text === null) return { ...c, ...kept, ...quiet, answers: { ...quiet.answers, [o.ws]: o.id }, live, halted }
      // O leme fechou ou a rede caiu antes de escrever: a citação que ficou sem resposta sai, e a desta vai para o fim.
      const alone = items.find((it, i): it is Cite => it.k === 'cite' && it.of === o.id && !answers(items[i + 1]))
      const cite: Cite = { k: 'cite', id: replyId(o), of: o.id!, text }
      return { ...c, ...quiet, items: [...items.filter((it) => it !== alone), cite], answers: { ...quiet.answers, [o.ws]: cite.id }, live, halted }
    }
    case 'fate':
      return { ...c, fates: { ...c.fates, [o.id]: o } }
    case 'talk': {
      // A conversa vem inteira: o que não mudou segue o mesmo objeto, e só o que chegou se desenha.
      const had = new Map((c.talks[o.id] ?? []).map((m) => [m.n, m]))
      const items = o.items.map((m) => {
        const was = had.get(m.n)
        return was && JSON.stringify(was) === JSON.stringify(m) ? was : m
      })
      const said = c.talked === o.id ? items.filter((m) => !m.from?.startsWith('leme:') && !had.has(m.n)) : []
      return { ...c, talks: { ...c.talks, [o.id]: items }, talked: c.side?.id === o.id ? o.id : c.talked, fresh: said.length ? [...c.fresh, ...said.map((m) => m.n)] : c.fresh }
    }
    case 'taskgone': {
      const tasks = { ...c.tasks }
      delete tasks[o.id]
      return { ...c, tasks }
    }
    case 'quit':
      return c
    case 'queue': {
      // O turno devolveu a mensagem à fila (a rede caiu, ou ela é de outra resposta em andamento): ele não pensa mais.
      const back = (id?: string | null) => o.items.some((q) => q.id === id)
      return { ...c, items: c.items.map((it) => (it.k === 'mine' && it.by && back(it.id) ? { ...it, by: undefined } : it)), queue: o.items, ...released(c, back) }
    }
    case 'clear':
      return { ...c, items: [], live: {}, partial: {}, spoke: {} }
    case 'mine':
      return add({ k: 'mine', text: o.text, images: o.images ?? [], id: o.id }, o.ws)
    case 'image':
      return c // a imagem vai direto às miniaturas (`pictures.tsx`), não à conversa
    case 'memory':
      return c // a lista da tela de memória fica com ela (`MemoryView.tsx`), fora da conversa
    case 'transcript':
    case 'voicestatus':
      return c // tratados pela camada de voz (`voice.ts`), fora da conversa
    case 'route':
      return { ...add({ k: 'route', ws: o.ws, why: o.why, line: o.line, back: o.back ?? null }, o.ws), turnWs: o.ws }
    case 'text': {
      const next = answer(o.ws, { k: 'text', id: replyId(o), text: o.text, brief: o.brief, ws: o.ws })
      return { ...next, spoke: { ...next.spoke, [o.ws]: true } }
    }
    case 'done': {
      const stopped = o.interrupted || o.error || c.halted[o.ws]
      const next = answer(o.ws, { k: 'done', turn: o })
      const id = side(o.ws)
      const whole: Partial<Pick<Chat, 'items' | 'sides'>> = stopped ? (id ? { sides: { ...next.sides, [id]: cut(next.sides[id], o) } } : { items: cut(next.items, o) }) : {}
      if (!id) whole.items = (whole.items ?? next.items).map((it) => (it.k === 'mine' && it.by === o.ws ? { ...it, by: undefined, over: true } : it))
      return { ...next, ...whole, spoke: without(next.spoke, o.ws), answers: without(next.answers, o.ws), halted: without(next.halted, o.ws) }
    }
    case 'halt':
      return { ...c, halted: o.ws ? { ...c.halted, [o.ws]: true } : Object.fromEntries(Object.keys({ ...c.answers, ...c.live, ...c.partial }).map((ws) => [ws, true as const])) }
    case 'event': {
      const at = START.includes(o.kind) || o.kind === 'pergunta' || o.kind === 'resumo' ? c.items.length : above(c)
      return { ...c, items: [...c.items.slice(0, at), { k: 'event', e: o }, ...c.items.slice(at)] }
    }
    case 'note': {
      // Que a mensagem espera, quem diz é o recibo dela.
      if (o.level === 'dim' && o.text.startsWith('na fila: ')) return c
      if (o.level !== 'rule') return add({ k: 'note', level: o.level, text: o.text }, o.ws)
      // A divisa entre a conversa de antes e a de agora: o cartão que ainda espera fica abaixo dela.
      const at = tail(c.items)
      return { ...c, items: [...c.items.slice(0, at), { k: 'note', level: o.level, text: o.text }, ...c.items.slice(at)] }
    }
    case 'remembered': {
      // Chega logo depois do fim do turno que guardou, e fica com ele: outra mensagem pode já estar embaixo.
      const id = side(o.ws)
      const items = id ? (c.sides[id] ?? []) : c.items
      const turn = items.map((it) => (it.k === 'done' ? it.turn.ws : null)).lastIndexOf(o.ws)
      let at = turn < 0 ? items.length : turn + 1
      while (items[at]?.k === 'kept') at++
      const next: Item[] = [...items.slice(0, at), { k: 'kept', id: o.id, text: o.text }, ...items.slice(at)]
      return id ? { ...c, sides: { ...c.sides, [id]: next } } : { ...c, items: next }
    }
    case 'tap': {
      // O clique já se vê: o cartão recolhe e o botão fica «executando», sem esperar o núcleo.
      const at = card(o.id)
      if (!at) return c
      const { it, put } = at
      const waiting = it.decided === null && it.run === null && it.tap === null
      if (o.choice === 'cancel') return it.run?.cancel && it.tap === null ? put({ ...it, tap: 'cancel' }) : c
      if (o.choice === 'retry') return it.decided?.retry ? { ...put({ ...it, tap: 'retry' }), tapAt: o.now } : c
      if (!waiting || (o.choice !== 'approve' && o.choice !== 'refuse')) return c
      return { ...put({ ...it, tap: o.choice }), tapAt: o.now }
    }
    case 'proposal': {
      // Editada ou cancelada, a proposta volta com o mesmo id: o cartão que espera muda no lugar e pede
      // a decisão de novo, como a que o operador trouxe de volta. Um decidido (ou expirado) com o mesmo id
      // fica como está. O novo entra na conversa da frente que o propôs.
      const at = card(o.id)
      return at && (at.it.decided === null || at.it.decided.status === 'tirada')
        ? at.put({ ...at.it, p: o, decided: null, edited: at.it.edited || at.it.p.text !== o.text, tap: null, run: null })
        : // O cartão de uma ficha fechada nasce na principal: na conversa fechada, nada diria que ele espera.
          add({ k: 'card', p: o, decided: null, edited: false, tap: null, run: null, checked: null }, c.side?.id === o.ws ? o.ws : null)
    }
    case 'running': {
      // Rodando, o cartão deixa de esperar: o «tentar de novo» de uma falha também passa por aqui.
      const at = card(o.id)
      return at ? at.put({ ...at.it, decided: null, checked: null, tap: null, run: { cancel: o.cancel } }) : c
    }
    case 'decided': {
      const at = card(o.id)
      // O trocado de antes de um `/clear` não está na tela, e a linha dele não vira um aviso solto.
      if (!at && (o.status === 'tirada' || o.status === 'retirada')) return c
      return at ? at.put({ ...at.it, decided: o, tap: null, run: null }) : add({ k: 'note', level: o.status === 'falhou' ? 'warn' : 'dim', text: o.line })
    }
    case 'checked': {
      const at = card(o.id)
      return at ? at.put({ ...at.it, checked: { line: o.line, ok: o.ok } }) : c
    }
  }
}

/** A memória que o painel mostra, do que o núcleo devolveu: a última resposta e, das duas listas do painel, a inteira e a
 * do turno. Elas chegam em respostas separadas, às vezes no mesmo quadro. */
export type Known = { last?: Memory; all?: Memory; turn?: Memory }
export const heard = (k: Known, m: Memory): Known => ({ ...k, last: m, ...(m.turn ? { turn: m } : m.query === '' ? { all: m } : {}) })

/** Os turnos em andamento sem os que respondiam a uma mensagem que já não é deles: não pensam nem escrevem mais. */
function released({ live, partial, answers }: Chat, gone: (id: string, ws: string) => boolean): Pick<Chat, 'live' | 'partial' | 'answers'> {
  for (const [ws, id] of Object.entries(answers)) if (id && gone(id, ws)) [live, partial, answers] = [without(live, ws), without(partial, ws), without(answers, ws)]
  return { live, partial, answers }
}

/** Onde começam os cartões que esperam no fim da conversa; com `ws`, só os da frente deste turno. */
export function tail(items: Item[], ws?: string): number {
  let at = items.length
  while (at > 0 && waits(items[at - 1]) && (ws === undefined || (items[at - 1] as Card).p.ws === front(ws))) at--
  return at
}

/** O turno `turn` parou no meio: os textos dele, que ainda podiam estar se escrevendo, aparecem inteiros. */
function cut(items: Item[], turn: Turn): Item[] {
  const end = items.findIndex((it) => it.k === 'done' && it.turn === turn)
  const from = items.map((it, i) => (it.k === 'done' && it.turn.ws === turn.ws && i < end ? i : -1)).reduce((a, b) => Math.max(a, b), -1)
  return items.map((it, i) => (i > from && i < end && it.k === 'text' && it.ws === turn.ws ? { ...it, cut: true } : it))
}

/** A conversa sem o que o turno da mensagem `id` escreveu e não terminou, embaixo dela: a nova pode vir de outro turno. A
 * resposta atrasada de outra mensagem, que chegou nele, fica. */
function unfinished(items: Item[], ws: string, id: string | null): Item[] {
  const at = items.map((it) => (it.k === 'mine' && it.id === id) || (it.k === 'cite' && it.of === id)).lastIndexOf(true)
  const next = items.findIndex((it, i) => i > at && (it.k === 'mine' || it.k === 'cite'))
  const to = next < 0 ? items.length : next
  const from = Math.max(at, items.slice(0, to).map((it) => it.k === 'done' && front(it.turn.ws) === front(ws)).lastIndexOf(true))
  const late = (it?: Item) => it?.k === 'note' && it.text.startsWith('chegou depois, sobre ')
  return items.filter((it, i) => !(at >= 0 && i > from && i < to && it.k === 'text' && front(it.ws ?? '') === front(ws) && !late(items[i - 1])))
}

/** O que uma resposta escreve: o texto ou o fim do turno. */
const answers = (it?: Item) => it?.k === 'text' || it?.k === 'done'

/** O texto da mensagem `id`, se o que vem agora é outra resposta a ela, já com uma mensagem mais nova na conversa (a
 * análise que terminou): lá em cima, quem está no fim não a veria. */
function late(items: Item[], id: string | null): string | null {
  const at = id ? items.map((it) => (it.k === 'mine' ? it.id : null)).lastIndexOf(id) : -1
  const asked = items[at]
  return asked?.k === 'mine' && asked.over && items.slice(at + 1).some((it) => it.k === 'mine') ? asked.text || 'a imagem que você mandou' : null
}

/** Onde entra a resposta do turno `ws` à mensagem `id` (ou à citação dela): embaixo dela e do que ela já respondeu, acima
 * do cartão que ela propôs e das novidades que chegaram enquanto se escrevia. Sem a mensagem, no fim. */
export function spot(items: Item[], ws: string, id?: string | null): number {
  let at = id ? items.map((it) => (it.k === 'mine' || it.k === 'cite' ? it.id : null)).lastIndexOf(id) : -1
  if (at < 0) return tail(items, ws)
  const told = (it?: Item) =>
    it && (it.k === 'text' || it.k === 'done' || it.k === 'kept' || it.k === 'route' || (it.k === 'card' && !waits(it)) || (it.k === 'event' && START.includes(it.e.kind)))
  do at++
  while (told(items[at]))
  // O começo de uma tarefa pode chegar antes do fim do turno que a abriu: fica embaixo do que ele diz, e não no meio.
  const starts = (it?: Item) => it?.k === 'event' && START.includes(it.e.kind)
  let up = at
  while (starts(items[up - 1])) up--
  return items[up - 1].k === 'done' || items[up - 1].k === 'kept' ? at : up
}

/** Onde entra o que chega de um trabalho: acima do que espera o operador, com a resposta que o propôs. Assim a pergunta e
 * o cartão ficam sempre junto da caixa. */
function above(c: Chat): number {
  let at = c.items.length
  for (let i = at - 1; i >= 0; i--) {
    const it = c.items[i]
    const next = c.items[at]?.k
    if (waits(it) || (it.k === 'event' && it.e.kind === 'pergunta' && it.e.task && c.tasks[it.e.task]?.state === ASKS)) at = i
    // A resposta com o rodapé dela, logo acima do cartão que ela propôs.
    else if ((it.k === 'done' && next === 'card') || (it.k === 'text' && (next === 'card' || next === 'done')) || (it.k === 'cite' && next === 'text')) at = i
    // O começo de uma tarefa e a troca de frente não aparecem na conversa: não separam nada.
    else if (it.k !== 'done' && !(it.k === 'route' && !it.back) && !(it.k === 'event' && it.e.kind !== 'analise' && START.includes(it.e.kind))) break
  }
  return at
}

/** O evento do começo de uma tarefa. */
export const START = ['trabalho', 'pesquisa', 'analise']

/** Uma linha da conversa: um item como veio, ou os eventos que a tela junta: o começo de uma tarefa (que só diz algo se
 * uma mensagem não chegou a ela, ou se é uma análise), as que terminaram em seguida, a pergunta e os outros avisos. */
export type Row = { k: 'item'; it: Item } | { k: 'start'; e: Event } | { k: 'ends'; es: Event[] } | { k: 'ask'; e: Event } | { k: 'events'; es: Event[] }

/** O que a conversa mostra dos eventos. O resultado de uma tarefa entra quando ela acaba, e não onde ela começou; o de
 * uma análise fica no lugar dela. Frases de andamento seguidas viram um parágrafo só. */
export function layout(items: Item[]): Row[] {
  const seen = (kinds: string[]) => new Set(items.flatMap((it) => (it.k === 'event' && kinds.includes(it.e.kind) && it.e.task ? [it.e.task] : [])))
  const [analyses, over] = [seen(['analise']), seen(['tarefa'])]
  // O fim de uma ação cujo cartão está à vista na conversa não se repete: o cartão já diz o que houve. O id da tarefa de
  // uma ação começa pelo tipo dela («card:…»), e só ela não tem o que abrir.
  const decided = new Set(items.flatMap((it) => (it.k === 'card' && it.decided ? [it.p.kind] : [])))
  // A que terminou em parte e continuou termina de novo: é uma peça só, onde ela acabou por último.
  const final = new Map(items.flatMap((it) => (it.k === 'event' && it.e.kind === 'tarefa' && it.e.task ? [[it.e.task, it.e.id] as const] : [])))
  const rows: Row[] = []
  let before: Item | undefined
  for (const it of items) {
    const last = rows.at(-1)
    const same = before?.k === it.k
    before = it
    if (it.k !== 'event') {
      if (same && it.k === 'text' && it.brief && last?.k === 'item' && last.it.k === 'text' && last.it.brief) last.it = { ...last.it, text: `${last.it.text.trim()} ${it.text.trim()}` }
      // A frente fica na barra: a conversa só diz a que ela trocou sozinha, para se poder voltar.
      else if (it.k !== 'route' || it.back) rows.push({ k: 'item', it })
      continue
    }
    const { e } = it
    if (e.kind === 'pergunta') rows.push({ k: 'ask', e })
    else if (START.includes(e.kind) && e.task) {
      if (e.kind === 'analise' || !over.has(e.task)) rows.push({ k: 'start', e })
    } else if (e.kind === 'tarefa') {
      if (e.task && final.get(e.task) !== e.id) continue
      if ((e.task && analyses.has(e.task)) || (!e.open && decided.has(e.task?.split(':')[0] ?? ''))) continue
      if (last?.k === 'ends') last.es.push(e)
      else rows.push({ k: 'ends', es: [e] })
      // O lembrete, o resumo do dia e o que houve com o PR de um trabalho dizem algo na própria linha: ficam sozinhos.
    } else if (last?.k === 'events' && ![e, ...last.es].some((x) => ['lembrete', 'espera', 'resumo', 'pr'].includes(x.kind))) last.es.push(e)
    else rows.push({ k: 'events', es: [e] })
  }
  return rows
}

/** O que um aviso diz, sem a hora nem a frente que o núcleo põe na frente da linha: elas ficam no `title`. */
export function plain(e: Event): string {
  const said = e.line
    .replace(/^(\d{4}-\d\d-\d\d )?\d\d:\d\d · /, '')
    // O endereço inteiro de um PR enche a linha do aviso: fica o nome curto, como nas outras.
    .replace(/https:\/\/github\.com\/[\w.-]+\/([\w.-]+)\/(?:pull|issues)\/(\d+)/g, '$1#$2')
  const text = e.ws && said.startsWith(`${e.ws} · `) ? said.slice(e.ws.length + 3) : said
  return text.charAt(0).toUpperCase() + text.slice(1)
}

/** Os passos do rodapé de um turno, sem o tempo e o custo: nem como passo, nem entre parênteses («pesquisei (48 s ·
 * US$ 0,41)», que o corte no «·» partiria ao meio). */
export const work = (line: string): string[] =>
  line
    .replace(/ \(\d+(?:,\d+)? s · US\$ [\d.,]+(\)| · )/g, (_, end) => (end === ')' ? '' : ' ('))
    .split(/ · (?![^()]*\))/)
    .filter((x) => x && !/^(\d+(,\d+)? s|US\$ .*|(subiu|iniciou) \d.*)$/.test(x))

/** Uma linha da conversa com um trabalho, como item da principal. */
const talkItem = (id: string, m: Told, fresh: boolean): Item => {
  if (m.from === null) return { k: 'mine', text: m.text, images: [], told: m, fresh }
  // O que o próprio leme fez pelo operador: conferiu e devolveu, ou esperou e pediu de novo.
  if (m.from.startsWith('leme:')) return { k: 'note', level: 'dim', text: m.text }
  return { k: 'text', id: `${id}-${m.n}`, text: m.text, fresh }
}
/** Um item por mensagem guardada: o mesmo objeto enquanto ela não muda, e a linha dela não se desenha de novo. */
const made = new WeakMap<Told, Item>()
export const talkItems = (id: string, talk: Told[], fresh: number[]): Item[] =>
  talk.map((m) => {
    let it = made.get(m)
    if (!it || ((it.k === 'text' || it.k === 'mine') && it.fresh !== fresh.includes(m.n))) made.set(m, (it = talkItem(id, m, fresh.includes(m.n))))
    return it
  })
