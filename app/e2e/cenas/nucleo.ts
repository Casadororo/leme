// O núcleo de mentira das cenas: compara o mundo da cena em dois instantes e diz o que mudou nas mensagens do núcleo de
// verdade. O que o núcleo não tem não se inventa: a peça fica de fora, e o comparador a mostra como falta (`FORA`).
import type { Agenda } from '../../src/protocol/Agenda'
import type { Memory } from '../../src/protocol/Memory'
import type { Memo } from '../../src/protocol/Memo'
import type { Out } from '../../src/protocol/Out'
import type { Proposal } from '../../src/chat'
import type { Scheduled } from '../../src/protocol/Scheduled'
import type { Settings } from '../../src/protocol/Settings'
import type { Task as Seen } from '../../src/protocol/Task'
import type { VoiceStatus } from '../../src/protocol/VoiceStatus'
import { visible, type Fact, type Item, type Proposal as Card, type Task, type World } from './engine'

type It<K extends Item['k']> = Extract<Item, { k: K }>

/** O que a página mostra e o núcleo ainda não manda, por cena. Cada linha sai daqui quando o núcleo passar a mandar. */
export const FORA = {
  esperando: 'o núcleo não tem uma tarefa que espera outra acontecer',
  prs: 'o núcleo só conta os PRs que esperam a pessoa, e não todos os do dia',
  primeiro: 'o núcleo não fala sozinho depois do «Começar»: a primeira resposta é a da primeira mensagem',
  pasta: 'o núcleo libera a pasta de um trabalho, e não uma só de leitura: o texto do cartão da página não existe nele',
  pr: 'o núcleo não faz cartão de um PR que pede mudanças',
}

export const KIND: Record<Task['kind'], string> = { pesquisa: 'pesquisa', trabalho: 'trabalho', card: 'card', envio: 'mensagem', merge: 'merge', pasta: 'pasta', pr: 'pr' }
const STATE: Record<Task['state'], string> = {
  rodando: 'rodando',
  atenção: 'precisa de você',
  pronto: 'pronto',
  feito: 'pronto',
  parte: 'sem conclusão',
  inconclusivo: 'sem conclusão',
  falhou: 'falhou',
  cancelado: 'parado',
  esperando: '',
}
const VERBS: Record<string, [string, string, string]> = {
  envio: ['Enviar', 'Enviando…', 'Enviado'],
  card: ['Criar', 'Criando…', 'Criado'],
  trabalho: ['Subir', 'Subindo…', 'Subiu'],
  merge: ['Mergear', 'Mergeando…', 'Mergeado'],
  pasta: ['Liberar de vez', 'Liberando…', 'Começou'],
}
const TIER = { T1: 'interno, desfaz fácil', T2: 'visível a outras pessoas', T3: 'difícil de desfazer' }
const DONE = { feito: 'feita', recusado: 'recusada', expirado: 'expirada' } as const

/** O id de uma tarefa da cena no núcleo, que põe o tipo na frente. */
export const taskId = (t: Task) => `${KIND[t.kind]}:${t.id}`
const cardId = (id: string) => Number(id.replace(/\D/g, ''))

const url = (pr: string) => `https://github.com/${pr.replace('#', '/pull/')}`
const RED = 'CI vermelho: ver o que quebrou'

/** «Desde ontem às 19:07», em ms. */
const ontem = (zero: number, says: string) => {
  const [h, m] = (/(\d\d):(\d\d)/.exec(says)?.slice(1) ?? [0, 0]).map(Number)
  const d = new Date(zero)
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - 1, h, m).getTime()
}

/** O que nasceu de cada mensagem, pela regra da página: ela olha a ordem em que as coisas chegam, e o núcleo sabe. */
type Fim = { fate: string; note: string; to: string[] }
function nasceu(w: World): Map<string, Fim> {
  const all = new Map<string, Fim>()
  let mine: { id: string; em: number; answered: boolean } | null = null
  const answered: string[] = []
  const add = (id: string, fate: string, to: string[], note = '') => void (all.has(id) || all.set(id, { fate, note, to }))
  for (const it of w.items) {
    const em = it.em ?? 0
    if (it.k === 'mine') {
      mine = { id: it.id, em, answered: false }
      const d = it.dest
      const t = d?.task ? w.tasks[d.task] : undefined
      if (t) add(it.id, /^virou/.test(d!.say) ? 'trabalho' : 'seguido', [taskId(t)])
      else if (d?.card) add(it.id, 'cartao', [`proposta:${cardId(d.card)}`])
      else if (d?.say.startsWith('lembrete ')) add(it.id, 'agendado', [`lembrete-${it.id}`], d.say.slice(9))
    } else if (it.k === 'text' && mine) {
      // O cartão nasce antes do fim do turno; na cena, um instante depois do texto.
      if (w.t >= it.start + it.dur + 0.5) answered.push(mine.id)
      mine.answered = true
    } else if (it.k === 'live' && mine) {
      const t = w.tasks[it.task]
      if (t?.kind === 'trabalho' || t?.kind === 'pesquisa') add(mine.id, 'trabalho', [taskId(t)])
    } else if (it.k === 'batch' && mine) add(mine.id, 'trabalho', it.tasks.map((x) => taskId(w.tasks[x])))
    else if (it.k === 'proposal' && mine?.answered && em - mine.em < 8 && it.p.kind !== 'pr' && it.p.status !== 'expirado') add(mine.id, 'cartao', [`proposta:${cardId(it.p.id)}`])
  }
  for (const id of answered) add(id, 'respondido', [])
  return all
}
const usd = (s?: string) => (s ? Number(s.replace('US$ ', '').replace(',', '.')) : null)
/** O campo que só existe no núcleo que abre a ficha: pelo espalhamento, o tipo de antes dela também o aceita. */
const of = (ws: string) => ({ ws })

export function settings(theme: Settings['theme']): Settings {
  const agenda: Agenda = { per_run_usd: 0.3, per_day_usd: 3 }
  return {
    ...{ palette: 'papel', layout: 'fio', panel_closed: false },
    theme,
    reading: 'no-fim',
    spellcheck: false,
    languages: [],
    folders: [],
    sounds: { volume: 0, reply: { on: false, tone: 'gota' }, task: { on: false, tone: 'sino' }, asks: { on: false, tone: 'acorde' } },
    voice: { tts_auto: false, tts_engine: 'local', tts_voice: '', tts_rate: 1, tts_volume: 1, stt_auto_send: false, stt_lang: 'pt' },
    day_summary: true,
    notifications: { question: false, card: false, task: false, agenda: false, unfocused_only: true },
    agenda,
    sessions: { idle_min: 15, per_session_usd: 2, per_day_usd: 10, max_alive: 3 },
  } as Settings
}

/** Quanto o motor de voz tem, na conta da tela. */
const VOICE = 480_000_000
export function voice(w: World): VoiceStatus {
  const s = w.voice?.state
  const ready = !(s === 'precisa' || s === 'baixando' || s === 'instalando')
  return {
    stt_ready: ready,
    tts_local_ready: ready,
    stt_engine: 'Parakeet v3 (offline)',
    tts_local_engine: 'Supertonic-3 pt-BR (offline)',
    downloading: s === 'baixando' || s === 'instalando',
    installing: s === 'instalando',
    message: null,
    done: Math.round((w.voice?.p ?? 0) * VOICE),
    total: VOICE,
    error: null,
  }
}

export const memory = (facts: Fact[], query: string, refs?: Memo[]): Memory => {
  const rows = facts.filter((f) => !refs || f.used)
  return {
    query,
    turn: !!refs,
    fronts: [],
    facts: rows.map((f) => ({ id: cardId(f.id), kind: 'fato', text: f.text, date: f.when, origin: f.from, source: null, link: null, seal: null, checked: null, gone: f.gone ? 'hoje' : null, back: !!f.gone })),
    facts_total: facts.length,
    entities: [],
    entities_total: 0,
    excerpts: [],
    note: null,
  }
}

/** O mesmo resumo que o núcleo corta do texto do cartão (`actions::summary`): até duas linhas e 180 letras. */
function short(text: string, titled: boolean): { summary: string; whole: boolean; hides: string | null } {
  const lines = text.split('\n').map((l) => l.trim()).filter(Boolean)
  const rest = titled ? lines.slice(1) : lines
  if (rest.length <= 2 && rest.join(' ').length <= 180) return { summary: rest.join(titled ? ' ' : '\n'), whole: true, hides: null }
  const head = rest.slice(0, 2).join(' ')
  const summary = head.length > 180 ? head.slice(0, head.slice(0, 180).lastIndexOf(' ')) : head
  const more = rest.length - 2
  return { summary: `${summary}…`, whole: false, hides: more > 0 ? `mais ${more} linha${more === 1 ? '' : 's'}` : null }
}

export class Nucleo {
  /** Os ids das respostas na página, na ordem em que o núcleo as manda: a tela as chama de `reply-1`, `reply-2`… */
  readonly replies: string[] = []
  /** O texto de cada uma: é por ele que se acha a resposta na tela, e não pela ordem. */
  readonly textos = new Map<string, string>()
  private last = new Map<string, string>()
  private seen = new Set<string>()
  private events = 0
  /** De que tarefa é cada pergunta, pelo id do evento dela. */
  readonly asks = new Map<number, string>()

  constructor(
    /** A hora do segundo zero da cena. */
    private readonly zero: number,
    private readonly theme: Settings['theme'],
  ) {}

  private ms = (s: number) => Math.round(this.zero + s * 1000)

  /** A abertura: o que o núcleo manda antes de qualquer conversa, a conversa de antes e a linha que a fecha. */
  open(w: World): Out[] {
    const outs: Out[] = [{ t: 'settings', settings: settings(this.theme) }, { t: 'rules', rules: [] }, { t: 'front', ws: w.frente, links: [], task: null }, ...this.state(w), ...this.talk(w), ...this.fates()]
    // A linha de abertura fecha a conversa de antes; sem uma, ela fica no começo, onde a tela a pode deixar de fora.
    const rule: Out = { t: 'note', level: 'rule', text: 'leme', ...of('') }
    if (w.items.some((i) => i.k === 'divider')) outs.push(rule)
    else outs.splice(3, 0, rule)
    return outs
  }

  /** O que mudou desde o último mundo. */
  step(w: World): Out[] {
    return [...this.state(w), ...this.talk(w), ...this.fates()]
  }

  /** «entrou às 20:15», em ms: a última vez que foram 20:15 antes da cena. */
  private hora(says: string): number | null {
    const [, h, m] = /(\d\d):(\d\d)/.exec(says) ?? []
    if (!h) return null
    const at = new Date(this.zero).setHours(Number(h), Number(m), 0, 0)
    return at > this.zero ? at - 86_400_000 : at
  }

  /** Só manda de novo o que mudou, como o núcleo. */
  private changed(key: string, o: Out): Out[] {
    const now = JSON.stringify(o)
    if (this.last.get(key) === now) return []
    this.last.set(key, now)
    return [o]
  }

  private state(w: World): Out[] {
    const outs: Out[] = []
    this.born = nasceu(w)
    // O que só espera, ou espera um cartão, o núcleo não conta como tarefa: é o cartão que aparece.
    for (const t of Object.values(w.tasks)) if (t.state !== 'esperando' && (t.state !== 'atenção' || t.question)) outs.push(...this.changed(`task ${t.id}`, { t: 'task', task: this.task(t, w.t) }))
    // O primeiro uso: a oferta como nasceu (quem marca e desmarca é a tela), até a pessoa começar.
    const oi = w.items.some((i) => i.k === 'welcome')
    const mexida = (note: string) => new Date(this.zero).setMonth(new Date(this.zero).getMonth() - Number(/(\d+) meses/.exec(note)?.[1] ?? 0)) - (note.includes('ontem') ? 86_400_000 : 0)
    if (oi) outs.push(...this.changed('welcome', { t: 'welcome', first: { folders: w.folders.map((f) => ({ path: f.path, name: f.path.split('/').at(-1)!, at: mexida(f.note), on: this.zero - mexida(f.note) < 30 * 86_400_000 })), looked: ['~/Documents'] } }))
    const later = w.items.flatMap((i): { id: string; title: string; what: string; from: string | null }[] => {
      if (i.k === 'day') return i.day.next.map((n, x) => ({ id: `lembrete-${x + 1}`, ...n, from: null }))
      return i.k === 'mine' && i.dest?.say.startsWith('lembrete ') ? [{ id: `lembrete-${i.id}`, title: i.text.replace(/^me lembra de (.*) às .*$/, '$1'), what: i.dest.say.slice(9), from: i.id }] : []
    })
    outs.push(...this.changed('agenda', { t: 'agenda', items: later.map((n): Scheduled => ({ id: n.id, kind: 'lembrete', title: n.title, ws: null, when: n.what, next: '', last: null, running: false, cancel: `/cancelar ${n.id}`, from: n.from })) }))
    const STATES: Record<string, string> = { 'CI vermelho': 'vermelho', 'em revisão': 'revisao', aberto: 'aberto', mergeado: 'entrou' }
    const own = (name: string) => Object.values(w.tasks).find((t) => t.prs?.some((p) => p.name === name))
    outs.push(...this.changed('prs', { t: 'prs', items: w.prs.map((p) => ({ name: p.name, title: p.title, url: url(p.name), state: STATES[p.state], what: p.state === 'CI vermelho' ? RED : '', task: own(p.name) ? taskId(own(p.name)!) : null, at: this.ms(0) })), at: this.ms(0) }))
    outs.push(...this.changed('offline', { t: 'offline', on: w.offline }))
    // O que «Saiu» sem ser um PR: uma pesquisa que terminou ontem à noite, e que por isso já não está em «Hoje».
    for (const d of w.items.flatMap((i) => (i.k === 'day' ? i.day.done : [])).filter((d) => !/#\d/.test(d.what))) {
      const end = (new Date(this.zero).setHours(20, 30, 0, 0) - 86_400_000 - this.zero) / 1000
      outs.push(...this.changed(`task ${d.title}`, { t: 'task', task: this.task({ id: 'ontem', kind: 'pesquisa', title: d.title, words: d.title, frente: 'geral', place: '', state: 'pronto', start: end - 60, end, progress: 1, steps: [], sources: [], summary: d.what }, w.t) }))
    }
    outs.push(...this.changed('voice', { t: 'voicestatus', status: voice(w) }))
    outs.push(...this.changed('queue', { t: 'queue', items: [...w.queue.map((q) => ({ id: w.items.find((i): i is It<'mine'> => i.k === 'mine' && i.text === q.text)?.id ?? null, ws: q.frente, text: q.text })), ...w.items.flatMap((i) => (i.k === 'mine' && i.queued === 'rede' ? [{ id: i.id, ws: w.frente, text: i.text }] : []))] }))
    const red = w.prs.filter((p) => p.state === 'CI vermelho').map((p) => ({ name: p.name, title: p.title, what: RED, url: url(p.name), kind: 'travada' }))
    const review = w.items.flatMap((i) => (i.k === 'proposal' && i.p.kind === 'pr' && i.p.status === 'pendente' ? [i.p.to.split(' · ')] : []))
    const day = w.items.flatMap((i) => (i.k === 'day' ? i.day.wait.filter((x) => !x.task).map((x) => [x.title, 'Cupom com data de validade']) : []))
    outs.push(...this.changed('waiting', { t: 'waiting', items: [...red, ...[...review, ...day].map(([name, title]) => ({ name, title, what: 'mudanças pedidas: responder ao review', url: url(name), kind: 'travada' }))] }))
    return outs
  }

  /** Para onde foi cada mensagem: sai depois do que nasceu dela. */
  private fates = () => [...this.born].flatMap(([id, f]) => this.changed(`fate ${id}`, { t: 'fate', id, ...f }))

  private born = new Map<string, Fim>()
  /** A mensagem de que isto nasceu. */
  private from = (id: string) => Array.from(this.born).find(([, f]) => f.to.includes(id))?.[0] ?? null

  private task(t: Task, now: number): Seen {
    const over = t.end !== undefined
    const asks = t.question && !t.question.answer
    const id = taskId(t)
    const work = t.kind === 'trabalho' || t.kind === 'pesquisa'
    return {
      id,
      kind: KIND[t.kind],
      title: t.short ?? t.title,
      ws: t.frente,
      state: STATE[t.state],
      place: t.place,
      started_at: this.ms(t.start),
      ended_at: over ? this.ms(t.end!) : null,
      done_at: over ? this.ms(t.end!) : null,
      since: `há ${Math.max(0, Math.round((now - t.start) / 60))} min`,
      progress: over || asks ? null : (t.now ?? null),
      summary: asks ? t.question!.text : (t.summary ?? null),
      detail: work ? ['Sonnet high'] : [],
      text: t.result ?? null,
      open: work ? `/abrir ${id}` : null,
      link: null,
      stop: work && !over ? `/parar ${id}` : null,
      plan: t.steps.map((s) => ({ label: s.label, state: s.state, note: s.note ?? null })),
      wanted: (t.parts ?? []).map((p) => ({ label: p.label, state: p.ok ? 'feito' : 'falhou', note: p.note ?? null })),
      sources: t.sources.map((s) => ({ label: s.label, kind: s.kind, note: s.host ?? null })),
      files: (t.diff ?? []).map((d) => ({ ...d, generated: false })),
      prs: (t.prs ?? []).map((p) => ({ name: p.name, title: p.title, state: p.state })),
      options: asks ? t.question!.options : [],
      cost: usd(t.cost),
      told: [],
      from: this.from(id),
      proposal: null,
      rest: t.state === 'parte' && t.parts ? `Complete o que faltou: ${t.parts.filter((p) => !p.ok).map((p) => p.label).join('; ')}.` : null,
      left: null,
    }
  }

  private talk(w: World): Out[] {
    const outs: Out[] = []
    const side = w.opened ? taskId(w.tasks[w.opened]) : ''
    // O núcleo não fala sozinho: o que a página diz antes da primeira mensagem não sai (`FORA.primeiro`).
    const said = w.items.findIndex((i) => i.k === 'mine')
    const items = w.items.filter((it, i) => (it.k !== 'think' && it.k !== 'text') || (said >= 0 && i > said))
    for (const it of items) outs.push(...this.item(it, w, ''))
    for (const it of w.side) outs.push(...this.item(it, w, side))
    // Um turno está aberto do primeiro passo até o fim do texto dele.
    const open = [...items, ...w.side].some((it) => (it.k === 'think' ? !this.seen.has(`end ${it.id}`) : it.k === 'text' && w.t < it.start + it.dur))
    const busy = this.changed('busy', { t: 'busy', busy: open })
    return open ? [...busy, ...outs] : [...outs, ...busy]
  }

  /** O turno aberto de cada frente: o pensamento que a resposta fecha. */
  private turns = new Map<string, It<'think'>>()

  /** Os ids das respostas que ainda se escrevem na página, na ordem em que a tela as mostra (pela frente). */
  get writing(): string[] {
    return [...this.turns].sort(([a], [b]) => (a < b ? -1 : 1)).map(([, th]) => th.id)
  }

  private once(key: string, outs: () => Out[]): Out[] {
    if (this.seen.has(key)) return []
    this.seen.add(key)
    return outs()
  }

  private event(kind: string, t: Task, line: string): Out {
    return { t: 'event', id: ++this.events, at: 0, ws: t.frente, kind, reference: t.title, line, open: `/abrir ${taskId(t)}`, link: null, task: taskId(t), detail: [], items: [], since: null }
  }

  /** A mensagem que o turno responde: a última antes dele que ainda não tem resposta. */
  private answers(it: Item & { id: string }, w: World, side: string, ws: string): Out[] {
    return this.once(`answers ${it.id}`, () => {
      const list = side ? w.side : w.items
      const mine = list.slice(0, list.findIndex((i) => 'id' in i && i.id === it.id)).filter((i): i is It<'mine'> => i.k === 'mine' && !i.queued).at(-1)?.id
      const id = mine && !this.answered.has(mine) ? mine : null
      if (id) this.answered.add(id)
      return [{ t: 'answers', ws, id, again: false }]
    })
  }
  private answered = new Set<string>()

  private item(it: Item, w: World, side: string): Out[] {
    const front = 'frente' in it ? side || it.frente : ''
    switch (it.k) {
      case 'mine':
        return this.once(it.id, () => [{ t: 'mine', text: it.text, images: it.images ?? [], id: it.id, ...of(side) }])
      case 'route':
        return side
          ? []
          : this.once(it.id, () => [
              { t: 'route', ws: it.frente, why: it.why, line: '', back: null },
              { t: 'front', ws: it.frente, links: [], task: null },
            ])
      case 'think': {
        if (this.seen.has(`end ${it.id}`)) return []
        this.turns.set(front, it)
        const to = this.answers(it, w, side, front)
        if (to.length) return [...to, ...this.item(it, w, side)]
        return it.lines.length ? this.changed(`think ${it.id}`, { t: 'steps', ws: front, tools: it.lines.map((l) => l.text), line: '' }) : []
      }
      case 'text': {
        if (this.seen.has(it.id)) return []
        const to = this.turns.has(front) ? [] : this.answers(it, w, side, front)
        if (to.length) return [...to, ...this.item(it, w, side)]
        const key = `text ${it.id}`
        const now = visible(it.text, it.start, it.dur, w.t)
        const before = this.last.get(key) ?? ''
        const more: Out[] = now.length > before.length ? [{ t: 'partial', ws: front, text: now.slice(before.length) }] : []
        this.last.set(key, now)
        if (w.t < it.start + it.dur) return more
        this.seen.add(it.id)
        const th = this.turns.get(front)
        this.turns.delete(front)
        if (th) this.seen.add(`end ${th.id}`)
        this.replies.push(th?.id ?? it.id)
        this.textos.set(th?.id ?? it.id, it.text)
        const remembered = Number(/lembrou (\d+)/.exec(th?.sum ?? '')?.[1] ?? 0)
        const secs = (th?.end ?? it.start) - (th?.start ?? it.start)
        // A resposta de antes de abrir não cresceu na tela: chega inteira.
        return [
          ...(it.em === -60 ? [] : more),
          { t: 'text', ws: front, text: it.text, brief: false },
          {
            t: 'done',
            ws: front,
            tools: th?.lines.map((l) => l.text) ?? [],
            line: th?.sum ?? '',
            work: th?.sum ?? '',
            secs,
            cost: usd(th?.cost) ?? 0,
            deep: [],
            memory: Array.from({ length: remembered }, (_, i): Memo => ({ kind: 'fato', id: String(i + 1) })),
            interrupted: false,
            contaminated: false,
            error: null,
          },
        ]
      }
      case 'live':
        return this.once(it.id, () => [this.event(KIND[w.tasks[it.task].kind], w.tasks[it.task], 'começou')])
      case 'batch':
        return this.once(it.id, () => it.tasks.map((id) => this.event('trabalho', w.tasks[id], 'começou')))
      case 'ask':
        return this.once(it.id, () => {
          this.asks.set(this.events + 1, it.task)
          return [this.event('pergunta', w.tasks[it.task], `precisa de você: ${w.tasks[it.task].question!.text}`)]
        })
      case 'event':
        return w.tasks[it.task] ? this.once(it.id, () => [this.event('tarefa', w.tasks[it.task], it.line)]) : []
      case 'proposal':
        return it.p.kind === 'pr' ? [] : this.card(it.p, it.em ?? 0, w.frente)
      case 'note': {
        const kept = /^Guardei: (.*)$/s.exec(it.text)?.[1]
        return this.once(it.id, () => [kept ? { t: 'remembered', ws: side, id: cardId(it.id), text: kept } : { t: 'note', level: 'dim', text: it.text, ...of(side) }])
      }
      case 'day':
        return this.once(it.id, () => {
          // Do resumo o núcleo só sabe os PRs, e desde quando; as perguntas e a agenda a tela já tem.
          const items = [...it.day.wait, ...it.day.done].flatMap((d) => {
            const pr = /acme\/\w+#\d+/.exec(`${d.title} ${d.what}`)?.[0]
            return pr ? [{ name: pr, title: d.title === pr ? 'Cupom com data de validade' : d.title, url: url(pr), what: [d.title === pr ? 'mudanças pedidas' : 'mergeado'], at: this.hora(d.what) }] : []
          })
          const n = (what: string, one: string, many: string) => {
            const x = items.filter((i) => i.what.includes(what)).length
            return x ? [`${x} ${x === 1 ? one : many}`] : []
          }
          const line = `${it.day.title.toLowerCase()}: ${[...n('mudanças pedidas', 'PR com mudanças pedidas', 'PRs com mudanças pedidas'), ...n('mergeado', 'PR mergeado', 'PRs mergeados')].join(' · ')}`
          return [{ t: 'event', id: ++this.events, at: this.ms(it.em ?? 0), ws: null, kind: 'resumo', reference: '', line, open: null, link: null, task: null, detail: items.map((i) => `${i.name} «${i.title}» · ${i.what.join(' · ')}`), items, since: ontem(this.zero, it.day.title) }]
        })
      // O aviso de texto de outras pessoas não aparece na tela, e a divisa é a linha de abertura (`open`).
      case 'taint':
      case 'divider':
      case 'welcome':
        return []
    }
  }

  private card(p: Card, em: number, ws: string): Out[] {
    const id = cardId(p.id)
    const [verb, doing, done] = p.verb ?? VERBS[p.kind]
    const titled = p.kind === 'card'
    const { summary, whole, hides } = short(p.text, titled)
    const card: Proposal = {
      t: 'proposal',
      id,
      from: this.from(`proposta:${id}`),
      ws,
      at: this.ms(em),
      kind: p.kind === 'pasta' ? 'liberar' : p.kind,
      title: titled ? p.text.split('\n')[0] : p.title,
      tier: p.tier,
      to: p.to,
      text: p.text,
      sent: p.kind === 'envio' ? p.text : null,
      rationale: p.why ?? '',
      contaminated: !!p.contaminated,
      needs_enter: true,
      lines: [],
      confirm: p.confirm ?? null,
      alt: p.alt ?? null,
      checks: p.checks ?? [],
      detail: null,
      verb,
      doing,
      done,
      summary,
      whole,
      warn: p.kind === 'pasta' ? `Liberar deixa o leme trabalhar em ${p.to}: ele lê, muda e roda o que está nessa pasta, e as configurações do projeto passam a valer. Libere só uma pasta sua ou em que você confia.` : null,
      // O de agora primeiro, como o núcleo.
      boards: p.boards ? [p.to, ...p.boards.filter((b) => b !== p.to)] : [],
      // Só o cartão de liberar a pasta oferece «Só desta vez».
      once: p.kind === 'pasta',
      swap: titled ? { label: 'Trocar quadro', key: 'q', hint: 'slug do quadro' } : null,
      editable: p.kind !== 'merge',
      cancelable: p.kind === 'envio' || titled,
      tier_label: p.kind === 'pasta' ? 'muda a sua configuração' : TIER[p.tier],
      bad: [],
      hides,
      opens: null,
      open: p.tier === 'T3',
    }
    const outs = p.status === 'pendente' || !this.seen.has(p.id) ? this.changed(`card ${p.id}`, card) : []
    this.seen.add(p.id)
    if (p.status === 'pendente') return outs
    if (p.status === 'rodando') return [...outs, ...this.changed(`run ${p.id}`, { t: 'running', id, cancel: card.cancelable })]
    const status = DONE[p.status]
    const check = status === 'feita' && p.kind !== 'trabalho' && p.kind !== 'pasta'
    outs.push(...this.changed(`end ${p.id}`, { t: 'decided', id, status, line: p.result ?? '', link: null, retry: false, check }))
    if (check) outs.push(...this.changed(`check ${p.id}`, { t: 'checked', id, line: 'conferido', ok: true }))
    return outs
  }
}
