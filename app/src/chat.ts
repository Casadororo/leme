// A conversa na tela, feita do que o núcleo manda. Nenhuma regra de produto aqui (o núcleo já
// decidiu tudo): só onde cada coisa aparece e o que substitui o quê.
import type { Goto } from './notify'
import { ASKS } from './pieces'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { Level } from './protocol/Level'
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
import type { Waiting } from './protocol/Waiting'

type Of<T extends Out['t']> = Extract<Out, { t: T }>
export type Proposal = Of<'proposal'>
export type Decided = Of<'decided'>
export type Turn = Of<'done'>
export type Event = Of<'event'>

export type Item =
  /** `images`: os ids das imagens da mensagem, que a tela pede ao núcleo para mostrar. `told`: a
   * mensagem é para um trabalho, com o pé em que ela está. `id`: o do pedido, quando ela é um (`Asking`). */
  | { k: 'mine'; text: string; images: string[]; told?: Told; id?: string | null }
  /** `back`: a frente de onde a conversa saiu sem o operador pedir; a linha oferece voltar. */
  | { k: 'route'; ws: string; why: string; line: string; back?: string | null }
  /** `id`: o da leitura em voz alta deste bloco. `brief`: só uma frase de andamento antes de uma
   * ferramenta. */
  | { k: 'text'; id: string; text: string; brief?: boolean }
  | { k: 'done'; turn: Turn }
  /** `edited`: o operador editou o texto e ele voltou do núcleo; pede o Enter de novo. `tap`: o clique
   * que a tela já mostra, antes de o núcleo responder. `run`: o núcleo confirmou que roda (`cancel`:
   * ainda dá para cancelar). `checked`: a conferência que chegou depois do «feito». */
  | { k: 'card'; p: Proposal; decided: Decided | null; edited: boolean; tap: Choice | null; run: { cancel: boolean } | null; checked: { line: string; ok: boolean } | null }
  | { k: 'event'; e: Event }
  | { k: 'note'; level: Level; text: string }
  /** O que o operador mandou guardar na memória, pelo id do fato. */
  | { k: 'kept'; id: number; text: string }

export type Card = Extract<Item, { k: 'card' }>

/** O pensamento de um turno em andamento: a linha contada, os últimos passos em palavras e desde
 * quando (o relógio do «Pensando»). */
export type Live = { line: string; tools: string[]; since: number }

export type Chat = {
  items: Item[]
  /** Os passos de cada turno em andamento, pela frente: frentes diferentes rodam juntas. A próxima
   * linha da frente os substitui, e o texto que começa a chegar os esconde. */
  live: Record<string, Live>
  /** O texto que o cérebro de cada frente está escrevendo, até o bloco chegar inteiro (`text`) ou o
   * turno acabar. */
  partial: Record<string, string>
  /** As frentes cujo turno em andamento já deixou texto na conversa: os passos dele ficam curtos,
   * para o texto seguinte tomar o lugar deles sem a conversa pular. */
  spoke: Record<string, true>
  /** A frente do último turno mostrado: a resposta de outra frente que chega no meio vem com o nome
   * dela antes. */
  turnWs: string
  front: string
  /** As frentes ligadas à atual (`links.toml`), os chips do topo. */
  links: Linked[]
  busy: boolean
  /** As tarefas do painel da direita, pelo id: a última versão de cada uma que o núcleo mandou. */
  tasks: Record<string, Task>
  /** A tarefa aberta (`/abrir`): a coluna do chat mostra a conversa dela, com o cartão no topo. */
  task: Opened | null
  /** A conversa de cada tarefa aberta, pelo id; a principal fica em `items`. */
  sides: Record<string, Item[]>
  /** A conversa com cada trabalho aberto, pelo id, como o núcleo a guardou. */
  talks: Record<string, Told[]>
  /** As mensagens que esperam o turno da frente delas, na ordem. */
  queue: Queued[]
  /** As configurações do app, como o núcleo as guardou; antes da primeira, nenhuma. */
  settings: Settings | null
  /** As ordens agendadas e os lembretes ativos, a próxima primeiro. */
  agenda: Scheduled[]
  /** As análises nas pastas dos repositórios que não foram encerradas, a mais recente primeiro. */
  analyses: SessionRow[]
  /** Os PRs parados por causa do operador, o que mais trava primeiro. */
  waiting: Waiting[]
  /** Os pedidos que esperam uma resposta do operador, o mais antigo primeiro. */
  asking: Asking[]
  /** As regras de trabalho que valem agora, as padrão e as do operador. */
  rules: Rule[]
  /** Quando o operador decidiu, ou um cartão chegou, mudou ou ganhou as teclas: uma tecla logo depois não
   * decide nada (`early`). */
  tapAt: number
}

export const empty: Chat = { items: [], live: {}, partial: {}, spoke: {}, turnWs: '', front: 'geral', links: [], busy: false, tasks: {}, task: null, sides: {}, talks: {}, queue: [], settings: null, agenda: [], analyses: [], waiting: [], asking: [], rules: [], tapAt: 0 }

const replyIds = new WeakMap<object, string>()
let replies = 0

/** O id de uma resposta para a leitura em voz alta: um por `text` que o núcleo manda, o mesmo no botão
 * «Ouvir» e na leitura automática, também quando duas respostas dizem o mesmo. */
export function replyId(line: object): string {
  let id = replyIds.get(line)
  if (!id) replyIds.set(line, (id = `reply-${++replies}`))
  return id
}

/** O registro sem a frente. */
function without<T>(r: Record<string, T>, ws: string): Record<string, T> {
  if (!(ws in r)) return r
  const copy = { ...r }
  delete copy[ws]
  return copy
}

/** `fresh`: o núcleo vai mandar a conversa desde o começo (a tela religou). */
export type Action = Out | { t: 'fresh' } | { t: 'tap'; id: number; choice: Choice; now: number } | { t: 'hold'; now: number }

/** O mesmo intervalo do núcleo (`ENTER_GUARD`), com folga para a ida e a volta. */
export const ENTER_GUARD = 1200

/** O cartão que espera a decisão, com os botões à mostra. */
const waits = (it: Item): it is Card => it.k === 'card' && it.decided === null && it.run === null && it.tap === null

/** Os cartões não expiram, e pode haver vários esperando: as teclas são do primeiro que chegou depois da
 * última mensagem do operador, e ficam com ele até ele se decidir, para o que chega depois não tomar o
 * Enter dele. Se todos são de antes dela, do último, o mais perto da caixa. Só conta a conversa que está
 * aberta. */
export function nextCard(c: Chat): Proposal | null {
  const shown = c.task ? (c.sides[c.task.id] ?? []) : c.items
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

/** Quantos cartões esperam na conversa principal: com uma tarefa aberta, eles ficam fora da vista. */
export const waitingCards = (c: Chat): number => c.items.filter(waits).length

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

const HOUR = 3_600_000

/** Um passo da conversa. O cartão que chega ou muda, e o que ganha as teclas, abrem o intervalo em que uma
 * tecla não decide. */
export function step(c: Chat, o: Action): Chat {
  const next = apply(c, o)
  if (next.items === c.items && next.sides === c.sides && next.task === c.task) return next
  return o.t === 'proposal' || nextCard(next)?.id !== nextCard(c)?.id ? { ...next, tapAt: Date.now() } : next
}

// ponytail: copia a lista a cada mensagem; uma conversa de dias pede uma estrutura que não copie.
function apply(c: Chat, o: Action): Chat {
  // Com uma tarefa aberta, o que é da conversa dela (a mensagem, a nota, o que vem da frente dela) vai
  // para a coluna dela; o resto (eventos, cartões, outras frentes) fica na principal.
  const side = (ws?: string) => (c.task && (ws === undefined || ws === c.task.id) ? c.task.id : null)
  const add = (it: Item, ws?: string): Chat => {
    const id = side(ws)
    if (id) return { ...c, sides: { ...c.sides, [id]: [...(c.sides[id] ?? []), it] } }
    return { ...c, items: [...c.items, it] }
  }
  // O texto ou o fim de uma frente: sai o que estava ao vivo dela, e, se a conversa mostrava outra
  // frente, o nome desta vem antes.
  const answer = (ws: string, it: Item): Chat => {
    if (side(ws)) return { ...add(it, ws), live: without(c.live, ws), partial: without(c.partial, ws) }
    const items = ws && ws !== c.turnWs ? [...c.items, { k: 'route', ws, why: '', line: `→ ${ws}` } as Item, it] : [...c.items, it]
    return { ...c, items, turnWs: ws || c.turnWs, live: without(c.live, ws), partial: without(c.partial, ws) }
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
      return { ...empty, settings: c.settings, rules: c.rules }
    case 'hold':
      return { ...c, tapAt: o.now }
    case 'settings':
      return { ...c, settings: o.settings }
    case 'agenda':
      return { ...c, agenda: o.items }
    case 'sessions':
      return { ...c, analyses: o.items }
    case 'rules':
      return { ...c, rules: o.rules }
    case 'waiting':
      return { ...c, waiting: o.items }
    case 'prs':
    case 'offline':
    case 'welcome':
      return c // o painel dos PRs, a faixa de sem rede e o primeiro uso, que esta tela ainda não mostra
    case 'asking':
      return { ...c, asking: o.items }
    case 'got':
      return c // é do processo principal, que guarda a mensagem até ela chegar ao núcleo
    case 'steps':
      // Os passos entram embaixo do texto: o de antes da ferramenta já chegou inteiro e é da conversa.
      // Um bloco só de quebras de linha não vira texto: sem isto, ele tapava os passos.
      return { ...c, partial: c.partial[o.ws]?.trim() ? c.partial : without(c.partial, o.ws), live: { ...c.live, [o.ws]: { line: o.line, tools: o.tools, since: c.live[o.ws]?.since ?? Date.now() } } }
    case 'front': {
      const next = { ...c, front: o.ws, links: o.links, task: o.task ?? null }
      if (!c.task || c.task.id === next.task?.id) return next
      // Ao sair da conversa de uma tarefa, o cartão dela que ainda espera vem para a principal: numa
      // conversa fechada, nada diria que ele espera.
      const side = c.sides[c.task.id] ?? []
      if (!side.some(waits)) return next
      return { ...next, items: [...c.items, ...side.filter(waits)], sides: { ...c.sides, [c.task.id]: side.filter((it) => !waits(it)) } }
    }
    case 'busy':
      return o.busy ? { ...c, busy: true } : { ...c, busy: false, live: {}, partial: {}, spoke: {} }
    case 'partial':
      return { ...c, live: without(c.live, o.ws), partial: { ...c.partial, [o.ws]: (c.partial[o.ws] ?? '') + o.text } }
    case 'task':
      return { ...c, tasks: { ...c.tasks, [o.task.id]: o.task } }
    case 'side':
    case 'fate':
      return c // a ficha ao lado (`In::Open`) e o recibo de cada mensagem: a tela de hoje não os mostra
    case 'talk':
      return { ...c, talks: { ...c.talks, [o.id]: o.items } }
    case 'taskgone': {
      const tasks = { ...c.tasks }
      delete tasks[o.id]
      return { ...c, tasks }
    }
    case 'quit':
      return c
    case 'queue':
      return { ...c, queue: o.items }
    case 'clear':
      return { ...c, items: [], live: {}, partial: {}, spoke: {} }
    case 'mine':
      // O «← conversa principal» manda `/frente`: sair da conversa da tarefa não é uma fala nela.
      if (c.task && o.text === '/frente') return c
      return add({ k: 'mine', text: o.text, images: o.images ?? [], id: o.id }, o.ws || undefined)
    case 'image':
      return c // a imagem vai direto às miniaturas (`pictures.tsx`), não à conversa
    case 'memory':
      return c // a lista da tela de memória fica com ela (`MemoryView.tsx`), fora da conversa
    case 'transcript':
    case 'speech':
    case 'voicestatus':
      return c // tratados pela camada de voz (`voice.ts`), fora da conversa
    case 'route':
      return { ...add({ k: 'route', ws: o.ws, why: o.why, line: o.line, back: o.back ?? null }, o.ws), turnWs: o.ws }
    case 'text': {
      const next = answer(o.ws, { k: 'text', id: replyId(o), text: o.text, brief: o.brief })
      return { ...next, spoke: { ...next.spoke, [o.ws]: true } }
    }
    case 'done': {
      const next = answer(o.ws, { k: 'done', turn: o })
      return { ...next, spoke: without(next.spoke, o.ws) }
    }
    case 'event':
      return { ...c, items: [...c.items, { k: 'event', e: o }] }
    case 'note':
      return add({ k: 'note', level: o.level, text: o.text }, o.ws || undefined)
    case 'remembered':
      return add({ k: 'kept', id: o.id, text: o.text }, o.ws)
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
      // a decisão de novo. Um decidido (ou expirado) com o mesmo id fica como está. O novo entra na
      // conversa da frente que o propôs: com outra tarefa aberta, na principal.
      const at = card(o.id)
      return at && at.it.decided === null
        ? at.put({ ...at.it, p: o, edited: at.it.edited || at.it.p.text !== o.text, tap: null, run: null })
        : add({ k: 'card', p: o, decided: null, edited: false, tap: null, run: null, checked: null }, o.ws)
    }
    case 'running': {
      // Rodando, o cartão deixa de esperar: o «tentar de novo» de uma falha também passa por aqui.
      const at = card(o.id)
      return at ? at.put({ ...at.it, decided: null, checked: null, tap: null, run: { cancel: o.cancel } }) : c
    }
    case 'decided': {
      const at = card(o.id)
      return at ? at.put({ ...at.it, decided: o, tap: null, run: null }) : add({ k: 'note', level: o.status === 'falhou' ? 'warn' : 'dim', text: o.line })
    }
    case 'checked': {
      const at = card(o.id)
      return at ? at.put({ ...at.it, checked: { line: o.line, ok: o.ok } }) : c
    }
  }
}

/** O evento do começo de uma tarefa: a conversa põe o bloco dela nesse lugar. */
export const START = ['trabalho', 'pesquisa', 'analise']

/** Uma linha da conversa: um item como veio, ou os eventos que a tela junta (o bloco de uma tarefa,
 * o lote de várias, a pergunta, os avisos seguidos), ou o resumo do dia, que fica sozinho. */
export type Row = { k: 'item'; it: Item } | { k: 'start'; es: Event[] } | { k: 'ask'; e: Event } | { k: 'events'; es: Event[] } | { k: 'day'; e: Event }

/** O que a conversa mostra dos eventos: o começo de uma tarefa vira o bloco dela (e o fim dela some,
 * porque o bloco já o mostra), começos seguidos viram um lote, avisos seguidos viram uma linha só.
 * Frases de andamento seguidas viram um parágrafo só. */
export function layout(items: Item[]): Row[] {
  const started = new Set(items.flatMap((it) => (it.k === 'event' && START.includes(it.e.kind) && it.e.task ? [it.e.task] : [])))
  // O fim de uma ação cujo cartão está à vista na conversa não se repete: o cartão já tem o link.
  const shownLinks = new Set(items.flatMap((it) => (it.k === 'card' && it.decided?.link ? [it.decided.link.url] : [])))
  const rows: Row[] = []
  const add = (e: Event) => {
    const last = rows.at(-1)
    if (e.kind === 'pergunta') rows.push({ k: 'ask', e })
    else if (e.kind === 'resumo') rows.push({ k: 'day', e })
    else {
      const k = START.includes(e.kind) && e.task ? 'start' : 'events'
      // O lembrete, a análise e o que houve com o PR de um trabalho dizem algo na própria linha: ficam sozinhos.
      const alone = (x: Event) => ['lembrete', 'analise', 'pr'].includes(x.kind)
      if (last?.k === k && !alone(e) && !last.es.some(alone)) last.es.push(e)
      else rows.push({ k, es: [e] })
    }
  }
  // A tarefa que o cérebro começa no meio da resposta chega antes do texto dela: o bloco espera o
  // fim do turno daquela frente e entra logo depois da resposta que o começou.
  const open = new Set<string>()
  const held = new Map<string, Event[]>()
  const flush = (ws: string) => {
    held.get(ws)?.forEach(add)
    held.delete(ws)
  }
  for (const it of items) {
    // Uma rota nova da frente fecha o turno anterior dela, mesmo sem o fim (uma execução cortada).
    if (it.k === 'route') {
      flush(it.ws)
      open.add(it.ws)
    }
    if (it.k !== 'event') {
      const last = rows.at(-1)
      if (it.k === 'text' && it.brief && last?.k === 'item' && last.it.k === 'text' && last.it.brief) last.it = { ...last.it, text: `${last.it.text.trim()} ${it.text.trim()}` }
      else rows.push({ k: 'item', it })
      if (it.k === 'done') {
        open.delete(it.turn.ws)
        flush(it.turn.ws)
      }
      continue
    }
    const e = it.e
    if (e.kind === 'tarefa' && e.task && started.has(e.task)) continue
    if (e.kind === 'tarefa' && e.link && shownLinks.has(e.link.url)) continue
    // A análise roda dentro do turno: a caixa dela entra na hora, antes da resposta.
    if (START.includes(e.kind) && e.kind !== 'analise' && e.ws && open.has(e.ws)) held.set(e.ws, [...(held.get(e.ws) ?? []), e])
    else add(e)
  }
  for (const ws of [...held.keys()]) flush(ws)
  return rows
}

/** A conversa com um trabalho, nos mesmos itens da principal. */
export const talkItems = (id: string, talk: Told[]): Item[] =>
  talk.map((m) => {
    if (m.from === null) return { k: 'mine', text: m.text, images: [], told: m }
    // O que o próprio leme fez pelo operador: conferiu e devolveu, ou esperou e pediu de novo.
    if (m.from.startsWith('leme:')) return { k: 'note', level: 'dim', text: m.text }
    return { k: 'text', id: `${id}-${m.n}`, text: m.text }
  })
