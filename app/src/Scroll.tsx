// A rolagem da ficha: começa no alto quando só há o detalhe, e no fim quando já há conversa; segue o fim enquanto a
// pessoa está nele, e quem rolou para cima fica onde está.
import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react'
import { near, toEnd } from './reading'

export default function Scroll({ k, top, children }: { /** Outro valor: outra coisa aberta, e a rolagem recomeça. */ k: string; top: boolean; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  const follow = useRef(!top)
  const last = useRef(0)
  useLayoutEffect(() => {
    follow.current = !top
    if (top) box.current!.scrollTop = 0
    else toEnd(box.current!)
  }, [k, top])
  // Antes de o `Mover` medir onde as peças ficaram.
  useLayoutEffect(() => {
    if (follow.current && box.current!.scrollTop >= last.current - 1) toEnd(box.current!)
  })
  useEffect(() => {
    const grow = new ResizeObserver(() => follow.current && toEnd(box.current!, true))
    grow.observe(box.current!)
    grow.observe(box.current!.firstElementChild!)
    return () => grow.disconnect()
  }, [])
  return (
    <div
      className="talk"
      ref={box}
      data-rola
      tabIndex={-1}
      onScroll={(e) => {
        const b = e.currentTarget
        if (near(b)) follow.current = true
        else if (b.scrollTop < last.current) follow.current = false
        last.current = b.scrollTop
      }}
    >
      <div className="column">{children}</div>
    </div>
  )
}
