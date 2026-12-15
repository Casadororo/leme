// O painel da direita: as tarefas que o núcleo manda, um tipo de item só (uma sessão do Claude
// Code, um agente, a pesquisa, o card). O núcleo decide o estado de cada uma; aqui só se ordena pelo
// que pede o operador, se conta o cabeçalho e se mostra. Um clique abre o detalhe e o texto longo.
import { useState } from 'react'
import type { Task } from './protocol/Task'
import './work.css'

/** A ordem do painel, a mesma do núcleo (`tasks::STATES`). */
const ORDER = ['atenção', 'pronto', 'rodando', 'esperando', 'falhou', 'feito', 'cancelado', 'inativo']

/** A classe do estado, sem acento (`atenção` → `atencao`). */
const css = (state: string) => state.normalize('NFD').replace(/\p{Diacritic}/gu, '')

/** O cabeçalho conta só o que está rodando ou pede atenção. */
function head(tasks: Task[]): string {
  const n = (s: string) => tasks.filter((t) => t.state === s).length
  const parts = [`${n('rodando')} rodando`, `${n('atenção')} atenção`].filter((p) => !p.startsWith('0 '))
  return parts.length ? parts.join(' · ') : 'nada rodando'
}

export default function Work({ tasks, open }: { tasks: Record<string, Task>; open: (line: string) => void }) {
  const [shown, setShown] = useState<string | null>(null)
  const rank = (t: Task) => ORDER.indexOf(t.state)
  const list = Object.values(tasks).sort((a, b) => rank(a) - rank(b) || b.started_at - a.started_at)
  return (
    <aside className="work" data-testid="trabalho">
      <header>
        <strong>Trabalho</strong>
        <span data-testid="trabalho-conta">{head(list)}</span>
      </header>
      <ul>
        {list.map((t) => {
          const on = shown === t.id
          return (
            <li key={t.id} className={`task ${css(t.state)}`} data-testid={`tarefa-${t.id}`}>
              <button aria-expanded={on} onClick={() => setShown(on ? null : t.id)}>
                <span className="dot" aria-hidden />
                <span className="title">{t.title}</span>
                <span className="state">{t.state}</span>
              </button>
              <p className="where">{[t.place, t.ws, t.since].filter(Boolean).join(' · ')}</p>
              {t.progress && <p className="progress">{t.progress}</p>}
              {t.summary && <p className="summary">{t.summary}</p>}
              {t.open && (
                <button className="open" onClick={() => open(t.open!)}>
                  abrir
                </button>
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
