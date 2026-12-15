// O painel da direita: as sessões do Claude Code que o núcleo lê do `claude agents --json`, com o
// estado de cada uma. O núcleo decide os estados, a ordem e o cabeçalho; aqui só se mostra, e um
// clique abre o nome, a pasta, o tempo e a última mensagem.
import { useState } from 'react'
import type { Sessions } from './chat'
import './work.css'

/** A classe do estado, sem acento (`atenção` → `atencao`). */
const css = (state: string) => state.normalize('NFD').replace(/\p{Diacritic}/gu, '')

export default function Work({ sessions }: { sessions: Sessions | null }) {
  const [open, setOpen] = useState<string | null>(null)
  return (
    <aside className="work" data-testid="trabalho">
      <header>
        <strong>Sessões</strong>
        <span data-testid="sessoes-conta">{sessions?.head ?? 'lendo…'}</span>
      </header>
      {sessions?.error && <p className="warn">não li as sessões: {sessions.error}</p>}
      <ul>
        {sessions?.agents.map((a) => {
          const key = a.session || a.id
          const shown = open === key
          return (
            <li key={key} className={`agent ${css(a.state)}`} data-testid={`sessao-${a.id}`}>
              <button aria-expanded={shown} onClick={() => setOpen(shown ? null : key)}>
                <span className="dot" aria-hidden />
                <span className="name">{a.name}</span>
                <span className="state">{a.state}</span>
              </button>
              <p className="where">
                {a.place} · {a.since}
              </p>
              {shown && (
                <div className="detail">
                  <p>
                    pasta <code>{a.cwd}</code>
                  </p>
                  <p>
                    começou {a.since} · {a.kind === 'interactive' ? 'no terminal' : 'em background'} · {a.raw} · <code>{a.id}</code>
                  </p>
                  {a.last ? <blockquote>{a.last}</blockquote> : <p className="none">sem mensagem do Claude ainda</p>}
                </div>
              )}
            </li>
          )
        })}
      </ul>
    </aside>
  )
}
