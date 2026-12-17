// A doca da Doca: o trabalho que roda, em ladrilhos logo acima da caixa de mensagem. Cada ladrilho mostra o
// tipo, o título, o passo de agora, o tempo e, quando há um plano, o anel de progresso; o que precisa do
// operador vem primeiro e se destaca pela cor, parado. Mostra até 4 e um «todo o trabalho» que abre a gaveta.
// Os dados e os botões são os do painel (`Task`, `TaskButtons`): aqui só se arruma de outro jeito. Sem nada
// rodando, não existe (nenhuma altura).
import { Icon, KIND_ICON } from './icons'
import { ASKS, Ring, TaskButtons, css, ended, rank, useTick } from './pieces'
import type { Task } from './protocol/Task'

/** Quantos ladrilhos cabem antes do «todo o trabalho». */
export const TILES = 4

const KIND: Record<string, string> = { pesquisa: 'pesquisa', analise: 'análise', trabalho: 'trabalho', card: 'card', mensagem: 'mensagem', merge: 'merge' }

/** O tempo desde o começo, pelo relógio da tela: «42 s», «3 min», «1 h 05». */
export function elapsed(since: number, now: number): string {
  const s = Math.max(0, Math.round((now - since) / 1000))
  if (s < 60) return `${s} s`
  if (s < 3600) return `${Math.floor(s / 60)} min`
  return `${Math.floor(s / 3600)} h ${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}`
}

type Props = {
  tasks: Record<string, Task>
  send: (line: string) => void
  answer: (id: string, text: string) => void
  /** Abre a gaveta com todo o trabalho. */
  all: () => void
}

export default function Dock({ tasks, send, answer, all }: Props) {
  const live = Object.values(tasks)
    .filter((t) => !ended(t))
    .sort((a, b) => rank(a) - rank(b) || b.started_at - a.started_at)
  // O tempo anda de 5 em 5 s, e só com a janela à vista.
  useTick(live.length > 0, 5000)
  if (live.length === 0) return null
  const shown = live.slice(0, TILES)
  const rest = live.length - shown.length
  const now = Date.now()
  return (
    <section className="dock" aria-label="Trabalho em andamento" data-testid="doca">
      <ul className="dock-row">
        {shown.map((t) => (
          <Tile key={t.id} t={t} now={now} send={send} answer={answer} />
        ))}
        <li className="dock-end">
          <button className="dock-all" onClick={all} data-testid="doca-tudo">
            <Icon n="painel" size={14} />
            todo o trabalho
            {rest > 0 && <span>+{rest}</span>}
          </button>
        </li>
      </ul>
    </section>
  )
}

function Tile({ t, now, send, answer }: { t: Task; now: number; send: (line: string) => void; answer: (id: string, text: string) => void }) {
  const asks = t.state === ASKS
  const done = t.plan.filter((s) => s.state === 'feito').length
  const step = asks ? (t.summary ?? 'precisa de você') : (t.progress ?? 'rodando')
  const label = `${KIND[t.kind] ?? t.kind}: ${t.title}${asks ? ', precisa de você' : ''}`
  return (
    <li className={`tile ${css(t.state)}`} data-testid={`ladrilho-${t.id}`}>
      <article aria-label={label}>
        <header>
          <Icon n={KIND_ICON[t.kind] ?? 'trabalho'} size={13} />
          <span className="t-kind">{asks ? 'precisa de você' : (KIND[t.kind] ?? t.kind)}</span>
          <time className="t-time">{elapsed(t.started_at, now)}</time>
        </header>
        <div className="t-body">
          <div className="t-text">
            <b title={t.title}>{t.title}</b>
            <p className="t-step">{step}</p>
          </div>
          {t.plan.length > 0 && <Ring p={done / t.plan.length} />}
        </div>
        <div className="t-btns">
          <TaskButtons t={t} send={send} answer={answer} />
        </div>
      </article>
    </li>
  )
}
