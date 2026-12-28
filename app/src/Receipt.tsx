// O recibo embaixo de cada mensagem: o que ela virou, uma vez só. O destino vem do núcleo (`Out::Fate`), e em que pé ele
// está vem da tarefa ou do cartão que nasceu dela.
import { START, type Card, type Chat, type Fate, type Item, type Proposal } from './chat'
import { Icon } from './icons'
import { Mark } from './Mark'
import type { Goto } from './notify'
import { ASKS, count, kindOf, named } from './pieces'
import type { Task } from './protocol/Task'
import { look, since } from './tasks'

/** `t`: a tarefa que nasceu, com o sinal dela. `card`: o clique leva a ele. `again`: a mensagem que se pode repetir. */
export type Receipt = { say: string; icon?: string; tone?: 'ok' | 'espera' | 'erro'; t?: Task; card?: number; test?: string; again?: string; /** Os vários trabalhos da mensagem. */ jobs?: Task[] }

/** O trabalho começa sem cartão: enquanto anda, um clique na própria mensagem para. */
const stoppable = (t: Task) => t.kind === 'trabalho' && !!t.stop && t.ended_at === null

const FEMALE = ['pesquisa', 'analise', 'mensagem', 'versao']
const NAME: Record<string, string> = { analise: 'análise', versao: 'versão' }

/** O título no meio da frase: a sigla do começo fica («CI do frete»). */
const inside = (title: string) => (/^.\p{Lu}/u.test(title) ? title : title.charAt(0).toLowerCase() + title.slice(1))

/** Em que pé está a tarefa que nasceu da mensagem. */
function stands(t: Task): string {
  if (t.state === ASKS) return 'espera a sua resposta'
  if (t.state === 'rodando') return `virou ${NAME[t.kind] ?? t.kind}`
  const said = named(t.kind, t.state)
  return FEMALE.includes(t.kind) ? said.replace(/^(pront|parad)o/, '$1a') : said
}

/** O que aconteceu, no meio da frase: a mensagem diz onde saiu. */
function happened({ kind, done, to }: Proposal): string {
  const [did, place] = [done.toLowerCase(), to.split(' · ')[0]]
  if (kind === 'trabalho') return 'virou trabalho'
  // O feito de um card é uma frase com o nome da coluna, que não muda de caixa.
  if (kind === 'mexer') return done
  return kind === 'envio' ? `${did} ${place.startsWith('#') ? 'no' : 'para'} ${place}` : did
}

/** O cartão que nasceu dela, na mesma vida: decide-se, roda, fica feito. */
function carded(c: Card): Receipt | null {
  if (c.tap === 'refuse' || c.decided?.status === 'recusada') return { say: 'recusado', icon: 'x' }
  if (!c.decided) return c.run || c.tap ? { say: 'fazendo', icon: 'seta' } : { say: 'espera você', icon: 'baixo', tone: 'espera', card: c.p.id }
  if (c.decided.status === 'feita') return { say: happened(c.p), icon: 'check', tone: 'ok' }
  if (c.decided.status === 'falhou') return { say: 'não deu certo', icon: 'alerta', tone: 'erro', card: c.p.id }
  return c.decided.status === 'incerta' ? { say: 'confira no destino', icon: 'alerta', tone: 'espera', card: c.p.id } : null
}

type Known = Pick<Chat, 'fates' | 'queue' | 'tasks' | 'agenda' | 'offline'>

function of(f: Fate, c: Known, cards: Map<string, Card>): Receipt | null {
  const mine = f.to.flatMap((id) => c.tasks[id] ?? [])
  const card = f.to.flatMap((id) => cards.get(id) ?? []).at(-1)
  switch (f.fate) {
    case 'trabalho': {
      const born = f.to.filter((id) => !id.startsWith('proposta:'))
      if (born.length > 1) {
        const kinds = new Set(born.map(kindOf))
        return { say: `virou ${count(born.length, kinds.size === 1 ? [...kinds][0] : 'tarefa')}`, icon: 'seta', jobs: mine }
      }
      const t = mine[0]
      return t ? { say: stands(t), t } : { say: `virou ${NAME[kindOf(born[0] ?? '')] ?? (kindOf(born[0] ?? '') || 'trabalho')}`, icon: 'seta' }
    }
    case 'cartao':
    case 'espera':
      return card ? carded(card) : null
    case 'seguido':
      return mine[0] ? { say: `juntou no ${inside(mine[0].title)}`, t: mine[0] } : { say: 'juntou no trabalho', icon: 'seta' }
    case 'agendado':
      return { say: `${c.agenda.find((o) => f.to.includes(o.id))?.kind ?? 'lembrete'} ${f.note}`, icon: 'sino', tone: 'ok' }
    case 'falhou':
      return { say: f.note || 'não deu certo', icon: 'alerta', tone: 'erro', again: f.id }
    case 'parado':
      return { say: f.note || 'interrompida', icon: 'parar' }
    case 'respondido':
      return { say: 'respondida', icon: 'check', tone: 'ok' }
  }
  return null // o que o operador dispensou não diz mais nada
}

/** A mensagem `i` está empilhada com outra: nenhuma resposta entre ela e a de antes, ou a de depois. */
function piled(items: Item[], i: number): boolean {
  const hidden = (it?: Item) => it && ((it.k === 'route' && !it.back) || (it.k === 'event' && START.includes(it.e.kind)))
  const near = (step: number) => {
    let j = i + step
    // O que não aparece na conversa não separa nada.
    while (hidden(items[j])) j += step
    return items[j]?.k === 'mine'
  }
  return near(-1) || near(1)
}

/** O recibo de cada mensagem da conversa. «respondida» só com mensagens empilhadas, uma embaixo da outra: com a resposta
 * logo embaixo, sozinha, o recibo não diria nada. */
export function receipts(items: Item[], c: Known): Map<string, Receipt> {
  const cards = new Map(items.flatMap((it) => (it.k === 'card' ? [[`proposta:${it.p.id}`, it] as const] : [])))
  const queued = new Set(c.queue.map((q) => q.id))
  const out = new Map<string, Receipt>()
  items.forEach((it, i) => {
    if (it.k !== 'mine' || !it.id) return
    if (queued.has(it.id)) return void out.set(it.id, { say: c.offline ? 'guardada até a rede voltar' : 'na fila, respondo em seguida', icon: 'relogio', test: 'fila' })
    const f = c.fates[it.id]
    if (!f) return
    const r = f.fate === 'respondido' && !piled(items, i) ? null : of(f, c, cards)
    if (r) out.set(it.id, r)
  })
  return out
}

export function Stub({ r, open, go, again }: { r: Receipt; open: (line: string) => void; go: (to: Goto) => void; again: (id: string) => void }) {
  const { t, card } = r
  const body = (
    <>
      {t ? <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={14} /> : r.icon && <Icon n={r.icon} size={13} />}
      <span key={r.say} className="entra">
        {r.say}
      </span>
    </>
  )
  const what = { className: `recibo ${r.tone ?? ''}`, 'data-testid': r.test ?? 'recibo' }
  if (t?.open || card !== undefined) {
    const stub = (
      <button {...what} title={t?.title} onClick={() => (t?.open ? open(t.open) : go({ k: 'card', id: String(card) }))}>
        {body}
      </button>
    )
    if (!t || !stoppable(t)) return stub
    return (
      <span className="recibo com-parar">
        {stub}
        <button className="link" aria-label={`parar o trabalho ${t.title}`} onClick={() => open(t.stop!)}>
          Parar
        </button>
      </span>
    )
  }
  return (
    <span {...what}>
      {body}
      {r.jobs?.filter(stoppable).map((j) => (
        <button key={j.id} className="link" aria-label={`parar o trabalho ${j.title}`} onClick={() => open(j.stop!)}>
          Parar «{j.title}»
        </button>
      ))}
      {r.again && (
        <button className="link" onClick={() => again(r.again!)}>
          Tentar de novo
        </button>
      )}
    </span>
  )
}
