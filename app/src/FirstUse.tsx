// O primeiro uso: as pastas de trabalho que o núcleo achou, para a pessoa dizer quais o leme pode ler. Quem acha, grava e
// recomeça com elas é o núcleo (`first.rs`); aqui, só o que está marcado.
import { useState } from 'react'
import { Helm } from './Mark'
import { and } from './pieces'
import type { First } from './protocol/First'
import './first.css'

const DAY = 86_400_000

/** «mexida hoje», «mexida há 12 dias», «parada há 8 meses». */
export function touched(at: number | null, now: number): string {
  if (at === null) return 'escolhida por você'
  const day = (t: number) => new Date(t).setHours(0, 0, 0, 0)
  const days = Math.max(0, Math.round((day(now) - day(at)) / DAY))
  if (days < 2) return days ? 'mexida ontem' : 'mexida hoje'
  if (days < 30) return `mexida há ${days} dias`
  const [n, one, many] = days < 365 ? [Math.floor(days / 30), 'mês', 'meses'] : [Math.floor(days / 365), 'ano', 'anos']
  return `parada há ${n} ${n === 1 ? one : many}`
}

export function FirstUse({ first, off, pick, start }: { first: First; /** O núcleo está subindo de novo, já com as pastas. */ off: boolean; pick: () => void; start: (folders: string[]) => void }) {
  // Só o que a pessoa mexeu: a pasta que chega depois («Escolher outra») vem marcada pelo núcleo.
  const [marks, mark] = useState<Record<string, boolean>>({})
  const on = first.folders.filter((f) => marks[f.path] ?? f.on).map((f) => f.path)
  const none = !first.folders.length
  return (
    <section className="oi" data-testid="primeiro-uso" data-m="oi" data-home="conversa" aria-label="primeiro uso">
      <Helm size={34} />
      <h2>Oi. O que eu posso ler?</h2>
      <p>
        {none
          ? 'Não achei nenhuma pasta de trabalho. Escolha uma, ou escreva aqui embaixo e deixe as pastas para depois, nas Configurações.'
          : 'Achei estas pastas de trabalho. Só leio as marcadas, e nada vai para outra pessoa sem você ver antes.'}
      </p>
      {!none && (
        <ul>
          {first.folders.map((f) => (
            <li key={f.path} className={f.at === null ? 'entra' : ''}>
              <label>
                <input type="checkbox" checked={on.includes(f.path)} onChange={(e) => mark({ ...marks, [f.path]: e.target.checked })} />
                <code>{f.path}</code>
                <span className="dim">{touched(f.at, Date.now())}</span>
              </label>
            </li>
          ))}
        </ul>
      )}
      <div className="acoes">
        {!none && (
          <button className="primary" disabled={!on.length || off} onClick={() => start(on)}>
            {off ? 'Começando…' : `Começar com ${on.length} ${on.length === 1 ? 'pasta' : 'pastas'}`}
          </button>
        )}
        <button className={none ? 'primary' : ''} disabled={off} onClick={pick}>
          {none ? 'Escolher uma pasta' : 'Escolher outra'}
        </button>
      </div>
      {first.looked.length > 0 && <p className="onde">Procurei só em {and(first.looked)}, sem abrir nenhum arquivo.</p>}
    </section>
  )
}

/** Depois de «Começar», até a primeira mensagem: o que ele já pode ler e o que fazer agora. */
export const Began = ({ n }: { n: number }) => (
  <div className="resposta comecou" data-testid="comecou" data-m="comecou" data-home="conversa">
    <p>Pronto: já posso ler {n === 1 ? 'a pasta que você escolheu' : `as ${n} pastas que você escolheu`}.</p>
    <p>Peça o que quiser, do seu jeito. Pode mandar várias coisas seguidas.</p>
  </div>
)
