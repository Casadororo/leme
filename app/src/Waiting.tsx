// Os PRs que esperam o operador: na conversa, uma linha só que muda no lugar («2 PRs suas travadas ·
// 30 reviews pedidos · ver»), com a lista aberta por cima da caixa de mensagem, sem empurrar a
// conversa; no painel, a seção «Esperam você»: os PRs dele (até 4 e um «+N») e, numa linha só que abre,
// os reviews pedidos. O núcleo decide o que entra e a ordem (`watch::waiting`: os dele primeiro, os
// reviews pelo pedido mais novo); a tela só mostra, e some quando não há nenhum.
import { useEffect, useState } from 'react'
import { Icon } from './icons'
import type { Waiting } from './protocol/Waiting'
import './waiting.css'

/** Até quantos PRs dele o painel mostra antes do «+N». */
const SHOWN = 4

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`

/** Os reviews pedidos, que não são PRs dele. */
const reviews = (items: Waiting[]) => items.filter((w) => w.kind === 'review')
/** Os PRs dele: os travados, depois os prontos para o merge (a ordem que o núcleo deu). */
const mine = (items: Waiting[]) => items.filter((w) => w.kind !== 'review')

const asked = (n: number) => plural(n, 'review pedido', 'reviews pedidos')

/** «2 PRs suas travadas · 30 reviews pedidos · 1 pronta para o merge»: o que for zero não aparece. */
export function said(items: Waiting[]): string {
  const stuck = items.filter((w) => w.kind === 'travada').length
  const ready = items.filter((w) => w.kind === 'pronta').length
  const asks = reviews(items).length
  return [stuck && plural(stuck, 'PR sua travada', 'PRs suas travadas'), asks && asked(asks), ready && `${plural(ready, 'pronta', 'prontas')} para o merge`]
    .filter(Boolean)
    .join(' · ')
}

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
        <span className="ev-line">{said(items)}</span>
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      </p>
    </div>
  )
}

/** A seção do painel; sem nenhum PR esperando, nada aparece. Os reviews pedidos são uma linha só
 * que abre, para os PRs dele sempre caberem nas linhas visíveis. */
export function WaitPanel({ items }: { items: Waiting[] }) {
  const [all, setAll] = useState(false)
  const [open, setOpen] = useState(false)
  if (items.length === 0) return null
  const own = mine(items)
  const asks = reviews(items)
  return (
    <section className="pgroup" data-testid="grupo-esperam">
      <h4>
        Esperam você <span>{items.length}</span>
      </h4>
      <ul className="waitlist panel">
        {own.slice(0, all ? own.length : SHOWN).map((w) => (
          <Item key={w.url} w={w} />
        ))}
        {own.length > SHOWN && (
          <li>
            <button className="link more" onClick={() => setAll(!all)}>
              {all ? 'menos' : `+${own.length - SHOWN}`}
            </button>
          </li>
        )}
        {asks.length > 0 && (
          <li className="w-asked" data-testid="esperam-reviews">
            <span>{asked(asks.length)}</span>
            <button className="link" aria-expanded={open} onClick={() => setOpen(!open)}>
              {open ? 'fechar' : 'ver'}
            </button>
          </li>
        )}
        {open && asks.map((w) => <Item key={w.url} w={w} />)}
      </ul>
    </section>
  )
}
