// A doca da Doca: o trabalho que roda, em ladrilhos logo acima da caixa de mensagem. Cada ladrilho mostra o
// tipo, o título, o passo de agora, o tempo e, quando há um plano, o anel de progresso; o que precisa do
// operador vem primeiro e se destaca pela cor, parado. Mostra até 4 e um «todo o trabalho» que abre a gaveta.
// Os dados e os botões são os do painel (`Task`, `TaskButtons`): aqui só se arruma de outro jeito. Sem nada
// rodando, não existe (nenhuma altura).
import { useEffect, useRef } from 'react'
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
  /** A gaveta está aberta: ao abrir, a fileira volta ao começo, onde o que precisa de você está. */
  drawer: boolean
}

export default function Dock({ tasks, send, answer, all, drawer }: Props) {
  const live = Object.values(tasks)
    .filter((t) => !ended(t))
    .sort((a, b) => rank(a) - rank(b) || b.started_at - a.started_at)
  const row = useRef<HTMLUListElement>(null)
  const asking = live.filter((t) => t.state === ASKS).length
  // O que precisa de você fica sempre à vista: a fileira volta ao começo quando uma pergunta chega e quando a gaveta abre.
  useEffect(() => {
    if (row.current) row.current.scrollLeft = 0
  }, [asking, drawer])
  // O último ladrilho some na borda (e não numa barra) quando há mais para o lado.
  const empty = live.length === 0
  useEffect(() => {
    const el = row.current
    if (!el) return
    const mark = () => (el.dataset.fade = String(el.scrollLeft + el.clientWidth < el.scrollWidth - 1))
    mark()
    el.addEventListener('scroll', mark, { passive: true })
    const watch = new ResizeObserver(mark)
    watch.observe(el)
    return () => {
      el.removeEventListener('scroll', mark)
      watch.disconnect()
    }
  }, [empty, live.length])
  // O tempo anda de 5 em 5 s, e só com a janela à vista.
  useTick(live.length > 0, 5000)
  if (empty) return null
  const shown = live.slice(0, TILES)
  const rest = live.length - shown.length
  const hidden = live.slice(TILES).filter((t) => t.state === ASKS).length
  const now = Date.now()
  return (
    <section className="dock" aria-label="Trabalho em andamento" data-testid="doca">
      <div className="dock-in">
        <ul className="dock-row" ref={row}>
          {shown.map((t) => (
            <Tile key={t.id} t={t} now={now} send={send} answer={answer} />
          ))}
        </ul>
        <button className={`dock-all ${hidden > 0 ? 'urgent' : ''}`} onClick={all} data-testid="doca-tudo">
          <Icon n="painel" size={14} />
          {hidden > 0 ? `+${hidden} ${hidden === 1 ? 'precisa' : 'precisam'} de você` : 'todo o trabalho'}
          {hidden === 0 && rest > 0 && <span>+{rest}</span>}
        </button>
      </div>
    </section>
  )
}

function Tile({ t, now, send, answer }: { t: Task; now: number; send: (line: string) => void; answer: (id: string, text: string) => void }) {
  const asks = t.state === ASKS
  const done = t.plan.filter((s) => s.state === 'feito').length
  // No ladrilho a pergunta tem duas linhas e nenhuma formatação: inteira, ela está ao passar o mouse.
  const step = asks ? (t.summary?.replace(/\*\*|`/g, '') ?? 'precisa de você') : (t.progress ?? 'rodando')
  const stopLabel = `parar ${{ pesquisa: 'a pesquisa', analise: 'a análise', trabalho: 'o trabalho' }[t.kind] ?? 'a tarefa'}`
  const label = `${KIND[t.kind] ?? t.kind}: ${t.title}${asks ? ', precisa de você' : ''}`
  return (
    <li className={`tile ${css(t.state)}`} data-testid={`ladrilho-${t.id}`}>
      <article aria-label={label}>
        <header>
          <Icon n={KIND_ICON[t.kind] ?? 'trabalho'} size={13} />
          <span className="t-kind">{asks ? 'precisa de você' : (KIND[t.kind] ?? t.kind)}</span>
          <time className="t-time">{elapsed(t.started_at, now)}</time>
          {t.stop && (
            <button className="t-stop" aria-label={stopLabel} title={stopLabel} onClick={() => send(t.stop!)}>
              <Icon n="parar" size={11} />
            </button>
          )}
        </header>
        <div className="t-body">
          <div className="t-text">
            {/* O ladrilho inteiro abre a tarefa: o botão do título se estende por cima dele. */}
            <b>
              <button className="t-open" title={asks ? `${t.title}: ${step}` : t.title} disabled={!t.open} onClick={() => t.open && send(t.open)}>
                {t.title}
              </button>
            </b>
            <p className="t-step">{step}</p>
          </div>
          {t.plan.length > 0 && done > 0 && <Ring p={done / t.plan.length} size={34} />}
        </div>
        {asks && t.options.length > 0 && (
          <div className="t-btns">
            <TaskButtons t={t} send={send} answer={answer} actions={false} />
          </div>
        )}
      </article>
    </li>
  )
}
