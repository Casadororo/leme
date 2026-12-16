// O painel da direita: as tarefas que o leme começou, um tipo de item só (a pesquisa, o trabalho num
// repositório, e o card, a mensagem e o merge aprovados). O núcleo decide o estado de cada uma; aqui
// só se ordena pelo que pede o operador, se conta o cabeçalho e se mostra. Um clique abre o detalhe e
// o texto longo; «responder», «abrir» e «parar» mandam ao núcleo a linha que ele deu.
import { useState } from 'react'
import type { Task } from './protocol/Task'
import './work.css'

/** A ordem do painel, a mesma do núcleo (`tasks::STATES`). */
const ORDER = ['precisa de você', 'pronto', 'rodando', 'falhou', 'parado']

/** A classe do estado, sem acento e sem espaço (`precisa de você` → `precisa-de-voce`). */
const css = (state: string) =>
  state
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .replace(/ /g, '-')

/** O cabeçalho conta só o que está rodando ou precisa do operador. */
function head(tasks: Task[]): string {
  const n = (s: string) => tasks.filter((t) => t.state === s).length
  const parts = [`${n('rodando')} rodando`, `${n('precisa de você')} precisa de você`].filter((p) => !p.startsWith('0 '))
  return parts.length ? parts.join(' · ') : 'nada rodando'
}

export default function Work({ tasks, send }: { tasks: Record<string, Task>; send: (line: string) => void }) {
  const [shown, setShown] = useState<string | null>(null)
  const rank = (t: Task) => ORDER.indexOf(t.state)
  const list = Object.values(tasks).sort((a, b) => rank(a) - rank(b) || b.started_at - a.started_at)
  return (
    <aside className="work" data-testid="tarefas">
      <header>
        <strong>Tarefas</strong>
        <span data-testid="tarefas-conta">{head(list)}</span>
      </header>
      <ul>
        {list.map((t) => {
          const on = shown === t.id
          const asks = t.state === 'precisa de você'
          return (
            <li key={t.id} className={`task ${css(t.state)}`} data-testid={`tarefa-${t.id}`}>
              <button aria-expanded={on} onClick={() => setShown(on ? null : t.id)}>
                <span className="dot" aria-hidden />
                <span className="title">{t.title}</span>
                <span className="state">{t.state}</span>
              </button>
              <p className="where">{[t.kind, t.place, t.ws, t.since].filter(Boolean).join(' · ')}</p>
              {t.progress && <p className="progress">{t.progress}</p>}
              {t.summary && <p className={asks ? 'summary question' : 'summary'}>{t.summary}</p>}
              {(t.open || t.stop) && (
                <p className="actions">
                  {t.open && (
                    <button className="open" onClick={() => send(t.open!)}>
                      {asks ? 'responder' : 'abrir'}
                    </button>
                  )}
                  {t.stop && (
                    <button className="stop" onClick={() => send(t.stop!)}>
                      parar
                    </button>
                  )}
                </p>
              )}
              {on && (
                <div className="detail">
                  {t.detail.map((d, i) => (
                    <p key={i}>{d}</p>
                  ))}
                  {t.text ? <blockquote>{t.text}</blockquote> : <p className="none">sem texto ainda</p>}
                </div>
              )}
            </li>
          )
        })}
      </ul>
    </aside>
  )
}
