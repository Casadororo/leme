// Os PRs que esperam o operador: na conversa, uma linha só que muda no lugar («3 PRs esperam você ·
// ver»), com a lista aberta por cima da caixa de mensagem, sem empurrar a conversa; no painel, a
// seção «Esperam você», até 4 e um «+N». O núcleo decide o que entra (`watch::waiting`); a tela só
// mostra, e some quando não há nenhum.
import { useEffect, useState } from 'react'
import { Icon } from './icons'
import type { Waiting } from './protocol/Waiting'
import './waiting.css'

/** Até quantos PRs o painel mostra antes do «+N». */
const SHOWN = 4

const count = (n: number) => (n === 1 ? '1 PR espera você' : `${n} PRs esperam você`)

function Item({ w }: { w: Waiting }) {
  return (
    <li>
      <a href={w.url} target="_blank" rel="noreferrer" title={w.url}>
        <span className="w-title">{w.title}</span>
        <span className="w-what">
          <b>{w.what}</b> · {w.name}
        </span>
      </a>
    </li>
  )
}

/** A linha da conversa, entre o texto e a caixa de mensagem: não é uma mensagem, então não rola com
 * elas nem toma o fim da tela. */
export function WaitLine({ items }: { items: Waiting[] }) {
  const [shown, setShown] = useState(false)
  useEffect(() => {
    if (items.length === 0) setShown(false)
  }, [items.length])
  if (items.length === 0) return null
  return (
    <div className="waitline" data-testid="esperam">
      {shown && (
        <ul className="waitlist" data-testid="esperam-lista">
          {items.map((w) => (
            <Item key={w.url} w={w} />
          ))}
        </ul>
      )}
      <p className="event">
        <Icon n="merge" size={13} />
        <span className="ev-line">{count(items.length)}</span>
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      </p>
    </div>
  )
}

/** A seção do painel; sem nenhum PR esperando, nada aparece. */
export function WaitPanel({ items }: { items: Waiting[] }) {
  const [all, setAll] = useState(false)
  if (items.length === 0) return null
  return (
    <section className="pgroup" data-testid="grupo-esperam">
      <h4>
        Esperam você <span>{items.length}</span>
      </h4>
      <ul className="waitlist panel">
        {items.slice(0, all ? items.length : SHOWN).map((w) => (
          <Item key={w.url} w={w} />
        ))}
        {items.length > SHOWN && (
          <li>
            <button className="link more" onClick={() => setAll(!all)}>
              {all ? 'menos' : `+${items.length - SHOWN}`}
            </button>
          </li>
        )}
      </ul>
    </section>
  )
}
