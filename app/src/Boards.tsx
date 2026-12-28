// Trocar o quadro de um card, ou o número de uma versão: os que o núcleo oferece, a um clique, e «Outro…», que abre o campo
// para escrever.
import { useState } from 'react'
import { Icon } from './icons'
import type { Swap } from './protocol/Swap'
import './boards.css'

export function Boards({ boards, swap, choose }: { /** O de agora primeiro. */ boards: string[]; swap: Swap; choose: (board: string) => void }) {
  const [other, setOther] = useState<string | null>(null)
  return (
    <div className="quadros" role="group" aria-label={swap.key === 'v' ? 'versão' : 'quadro'}>
      {boards.map((b, i) => (
        <button key={b} className={i === 0 ? 'on' : ''} aria-pressed={i === 0} onClick={() => choose(b)}>
          {b}
        </button>
      ))}
      {other === null ? (
        <button onClick={() => setOther('')}>Outro…</button>
      ) : (
        <form
          className="livre"
          onSubmit={(e) => {
            e.preventDefault()
            if (other.trim()) choose(other.trim())
          }}
        >
          {/* `data-edicao`: enquanto se escreve aqui, a tecla da caixa não decide o cartão. */}
          <input className="campo" aria-label={swap.hint} placeholder={swap.hint} data-edicao autoFocus spellCheck={false} value={other} onChange={(e) => setOther(e.target.value)} onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), setOther(null))} />
          {other.trim() && (
            <button className="redondo" aria-label="trocar">
              <Icon n="subir" size={14} />
            </button>
          )}
        </form>
      )}
    </div>
  )
}
