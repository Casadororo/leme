// O motor das cenas da página do visual: cada cena é uma lista de eventos com hora, em segundos, e
// `replay(cena, relógio)` refaz o mundo do zero até ali, com as decisões que o próprio roteiro toma. Este arquivo, o
// `cenas.ts` e o `cenas-novas.ts` são os da página; quem os traduz para as mensagens do núcleo é o `nucleo.ts`.

export type Kind = 'pesquisa' | 'trabalho' | 'card' | 'envio' | 'merge' | 'pasta' | 'pr'
export type TaskState = 'rodando' | 'atenção' | 'pronto' | 'parte' | 'inconclusivo' | 'feito' | 'falhou' | 'esperando' | 'cancelado'
export type Step = { label: string; state: 'feito' | 'agora' | 'depois' | 'falhou'; note?: string; at?: number }
export type SourceKind = 'pr' | 'arquivo' | 'web' | 'historico' | 'slack' | 'card' | 'tabela'
export type Source = { label: string; kind: SourceKind; host?: string; at?: number }

export type Task = {
  id: string
  kind: Kind
  title: string
  /** O título que cabe num lugar pequeno; sem ele, o inteiro. */
  short?: string
  /** O pedido nas palavras de quem pediu. */
  words?: string
  frente: string
  place: string
  state: TaskState
  start: number
  end?: number
  progress?: number
  now?: string
  steps: Step[]
  sources: Source[]
  summary?: string
  result?: string
  question?: { text: string; options: string[]; answer?: string; end?: number }
  diff?: { file: string; add: number; del: number }[]
  cost?: string
  /** O que o leme pediu a quem roda: só na conversa da tarefa, recolhido. */
  brief?: string
  /** Pronto em parte: o que saiu e o que ficou, com o porquê. */
  parts?: { label: string; ok: boolean; note?: string }[]
  /** Parado sem rede: volta sozinho. */
  paused?: boolean
  /** Os PRs que a tarefa abriu ou mergeou. */
  prs?: Pr[]
}

export type Pr = { name: string; title: string; state: 'aberto' | 'em revisão' | 'CI vermelho' | 'mergeado'; frente: string }
export type Thought = { at: number; text: string }
export type Ui = { editing?: boolean; draft?: string; picking?: boolean; typed?: string; edited?: boolean }
export type Proposal = {
  id: string
  tier: 'T1' | 'T2' | 'T3'
  kind: Kind
  title: string
  to: string
  text: string
  gate: string
  why?: string
  alt?: string
  boards?: string[]
  /** Uma decisão com botões próprios (liberar uma pasta, um PR que pede ação) no lugar de aprovar ou recusar. */
  options?: string[]
  /** O que os botões de uma decisão dizem depois. */
  chosen?: string
  lines?: { who: string; text: string }[]
  /** O que o botão diz: enviar, enviando, enviado. */
  verb?: [string, string, string]
  confirm?: string
  checks?: string[]
  contaminated?: boolean
  idea?: boolean
  ui: Ui
  status: 'pendente' | 'rodando' | 'feito' | 'recusado' | 'expirado'
  result?: string
  /** Quando se decidiu e acabou, e há quantos segundos: pouco depois o cartão vira uma linha. */
  end?: number
  age?: number
}

/** `em`: a hora em que o item entrou na conversa (o motor marca). */
export type Item = { em?: number } & (
  | { k: 'mine'; id: string; text: string; tag?: string; queued?: string; images?: string[]; dest?: Dest; spoken?: boolean }
  | { k: 'route'; id: string; frente: string; why: string }
  | { k: 'think'; id: string; frente: string; start: number; end?: number; lines: Thought[]; sum?: string; cost?: string }
  | { k: 'text'; id: string; frente: string; text: string; start: number; dur: number }
  | { k: 'live'; id: string; task: string }
  /** Um pedido que subiu vários trabalhos: um bloco só na conversa, com uma linha por trabalho. */
  | { k: 'batch'; id: string; title: string; tasks: string[] }
  | { k: 'ask'; id: string; task: string }
  | { k: 'event'; id: string; task: string; line: string }
  | { k: 'taint'; id: string; from: string }
  | { k: 'proposal'; id: string; p: Proposal }
  | { k: 'divider'; id: string; text: string }
  | { k: 'note'; id: string; text: string }
  | { k: 'day'; id: string; day: Day }
  | { k: 'welcome'; id: string }
)

/** Onde uma mensagem foi parar: respondida, virou um trabalho, corrigiu ou juntou num que já rodava, espera a pessoa. */
export type Dest = { say: string; task?: string; card?: string; done?: boolean }
/** O resumo do dia: três listas curtas, o que pede a pessoa primeiro. */
export type Day = { title: string; wait: { title: string; what: string; task?: string }[]; done: { title: string; what: string }[]; next: { title: string; what: string }[] }
export type Fact = { id: string; text: string; from: string; when: string; gone?: boolean; used?: boolean }
export type Voice = { state: 'precisa' | 'baixando' | 'instalando' | 'pronto' | 'gravando' | 'transcrevendo'; start: number; p: number }
export type Folder = { path: string; note: string; on: boolean }

export type World = {
  t: number
  /** A hora do evento que está sendo aplicado. */
  at: number
  frente: string
  items: Item[]
  side: Item[]
  tasks: Record<string, Task>
  composer: string
  fundo: boolean
  queue: { frente: string; text: string }[]
  busy: string[]
  opened: string | null
  drawer: boolean
  expanded: string | null
  /** Os PRs do dia, de todas as tarefas: o painel mostra o resumo e uma linha por PR. */
  prs: Pr[]
  offline: boolean
  voice: Voice | null
  facts: Fact[]
  /** A tela da memória aberta pelo roteiro. */
  memory: boolean
  folders: Folder[]
  /** O que o operador encenado está para mandar com a mensagem. */
  attached: string[]
}

export type Choice = Record<string, string>
export type Ctx = { choice: (gate: string) => Choice }
export type Ev = { at: number; run?: (w: World, c: Ctx) => void; gate?: string; def?: Choice; hint?: string; op?: string; on?: string; when?: (c: Record<string, Choice>) => boolean }
export type Scene = {
  key: string
  name: string
  what: string
  init: (w: World) => void
  events: Ev[]
  end: number
  /** As horas que valem um print: [hora, nome]. */
  shots: [number, string][]
}

export const blank = (): World => ({
  t: 0,
  at: 0,
  frente: 'geral',
  items: [],
  side: [],
  tasks: {},
  composer: '',
  fundo: false,
  queue: [],
  busy: [],
  opened: null,
  drawer: false,
  expanded: null,
  prs: [],
  offline: false,
  voice: null,
  facts: [],
  memory: false,
  folders: [],
  attached: [],
})

/** O mundo da cena no segundo `clock`, com cada portão decidido como o roteiro o decide. */
export function replay(s: Scene, clock: number): World {
  const w = blank()
  w.t = clock
  s.init(w)
  for (const it of w.items) it.em = -60
  const gates: Record<string, Ev> = {}
  for (const e of s.events) if (e.gate) gates[e.gate] = e
  const c: Ctx = { choice: (g) => gates[g]?.def ?? {} }
  for (const e of s.events) {
    if (e.gate || e.at > clock) continue
    w.at = e.at
    e.run?.(w, c)
    for (const list of [w.items, w.side])
      for (const it of list) {
        it.em ??= e.at
        if (it.k === 'proposal' && it.p.end === undefined && (it.p.status === 'feito' || it.p.status === 'recusado')) Object.assign(it.p, { end: e.at, age: clock - e.at })
      }
    for (const t of Object.values(w.tasks)) if (t.question?.answer && t.question.end === undefined) t.question.end = e.at
  }
  return w
}

// ---- ajudantes para escrever os roteiros ----

export const find = <K extends Item['k']>(w: World, id: string) =>
  ([...w.items, ...w.side].find((i) => i.id === id) as Extract<Item, { k: K }> | undefined)

export const prop = (w: World, id: string) => find<'proposal'>(w, id)?.p

type Where = 'main' | 'side'
const list = (w: World, where: Where) => (where === 'side' ? w.side : w.items)

export class Script {
  ev: Ev[] = []
  at(at: number, run: (w: World, c: Ctx) => void) {
    this.ev.push({ at, run })
    return this
  }
  op(gate: string, at: number, run: (w: World, c: Ctx) => void) {
    this.ev.push({ at, run, op: gate })
    return this
  }
  /** O que vem de uma decisão, `dt` segundos depois dela. */
  on(gate: string, dt: number, run: (w: World, c: Ctx) => void) {
    const g = this.ev.find((e) => e.gate === gate)
    if (!g) throw new Error(`portão ${gate} ainda não existe`)
    this.ev.push({ at: g.at + dt, run, on: gate })
    return this
  }
  gate(at: number, gate: string, def: Choice, hint: string, when?: Ev['when']) {
    this.ev.push({ at, gate, def, hint, when })
    return this
  }
  /** O operador escreve na caixa e envia. */
  say(at: number, id: string, text: string, o: { tag?: string; queued?: string; where?: Where; typing?: number; images?: string[]; dest?: Dest; spoken?: boolean } = {}) {
    const typing = o.typing ?? 0.9
    for (let i = 1; i <= 6; i++) this.at(at - typing + (typing * i) / 7, (w) => void (w.composer = text.slice(0, Math.ceil((text.length * i) / 6))))
    return this.at(at, (w) => {
      w.composer = ''
      w.attached = []
      list(w, o.where ?? 'main').push({ k: 'mine', id, text, tag: o.tag, queued: o.queued, images: o.images, spoken: o.spoken, dest: o.dest && { ...o.dest } })
    })
  }
  route(at: number, id: string, frente: string, why: string, where: Where = 'main') {
    return this.at(at, (w) => {
      list(w, where).push({ k: 'route', id, frente, why })
      if (!w.busy.includes(frente)) w.busy.push(frente)
    })
  }
  think(at: number, id: string, frente: string, lines: [number, string][], end: number, sum: string, cost: string, where: Where = 'main') {
    this.at(at, (w) => void list(w, where).push({ k: 'think', id, frente, start: at, lines: [] }))
    for (const [dt, text] of lines) this.at(at + dt, (w) => find<'think'>(w, id)?.lines.push({ at: at + dt, text }))
    return this.at(end, (w) => {
      const th = find<'think'>(w, id)
      if (th) Object.assign(th, { end, sum, cost })
    })
  }
  /** A resposta chega palavra por palavra. Com `after`, ela entra logo depois daquele item (duas
   * frentes respondendo juntas: cada resposta fica embaixo do seu pensamento). */
  stream(at: number, id: string, frente: string, text: string, dur: number, where: Where = 'main', after?: string) {
    this.at(at, (w) => {
      const l = list(w, where)
      const it = { k: 'text' as const, id, frente, text, start: at, dur }
      const i = after ? l.findIndex((x) => x.id === after) : -1
      if (i >= 0) l.splice(i + 1, 0, it)
      else l.push(it)
    })
    return this.at(at + dur, (w) => void (w.busy = w.busy.filter((f) => f !== frente)))
  }
  task(at: number, t: Omit<Task, 'start' | 'state' | 'steps' | 'sources'> & Partial<Task>, live = true) {
    return this.at(at, (w) => {
      // Uma cópia por quadro: o mundo se refaz do zero, e o roteiro não pode guardar o que o quadro mudou.
      w.tasks[t.id] = { state: 'rodando', steps: [], sources: [], ...structuredClone(t), start: at }
      const novo = w.tasks[t.id]
      if (novo.state === 'rodando' && novo.steps.every((x) => x.state === 'depois')) passo(novo, 0)
      if (live) w.items.push({ k: 'live', id: `live-${t.id}`, task: t.id })
    })
  }
  upd(at: number, id: string, f: (t: Task, w: World) => void) {
    return this.at(at, (w) => {
      const t = w.tasks[id]
      if (t) f(t, w)
    })
  }
  /** Passo `i` agora; os de antes, feitos. */
  stepTo(at: number, id: string, i: number, now?: string, progress?: number) {
    return this.upd(at, id, (t) => {
      passo(t, i)
      if (t.steps[i]) t.steps[i].at = at
      if (now !== undefined) t.now = now
      if (progress !== undefined) t.progress = progress
    })
  }
  src(at: number, id: string, s: Source) {
    return this.upd(at, id, (t) => void t.sources.push({ ...s, at }))
  }
  /** O cartão de proposta entra na conversa. */
  propose(at: number, p: Omit<Proposal, 'ui' | 'status'>, where: Where = 'main') {
    return this.at(at, (w) => void list(w, where).push({ k: 'proposal', id: p.id, p: { ...structuredClone(p), ui: {}, status: 'pendente' } }))
  }
  build(): Ev[] {
    return [...this.ev].sort((a, b) => a.at - b.at)
  }
}

/** Os passos de um plano, todos «depois». */
/** Passo `i` agora; os de antes, feitos. */
export const passo = (t: Task, i: number) => t.steps.forEach((s, j) => (s.state = j < i ? 'feito' : j === i ? 'agora' : 'depois'))
export const plan = (...labels: string[]): Step[] => labels.map((label) => ({ label, state: 'depois' as const }))

/** O tempo decorrido como se lê: «12 s», «1 min 04 s», «25 min», «2 h». */
export function elapsed(s: number): string {
  s = Math.max(0, Math.floor(s))
  if (s < 60) return `${s} s`
  if (s < 600) return `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`
  if (s < 3600) return `${Math.floor(s / 60)} min`
  if (s < 86400) return `${Math.floor(s / 3600)} h`
  return `${Math.floor(s / 86400)} d`
}

/** O texto que já chegou, palavra por palavra. */
export function visible(text: string, start: number, dur: number, t: number): string {
  if (t >= start + dur) return text
  const parts = text.split(/(\s+)/)
  const n = Math.max(0, Math.floor(((t - start) / dur) * parts.length))
  return parts.slice(0, n).join('')
}
