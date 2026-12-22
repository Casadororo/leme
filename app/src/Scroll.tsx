// A rolagem da ficha: começa no alto quando só há o detalhe, e no fim quando já há conversa; segue o fim enquanto a
// pessoa está nele, e quem rolou para cima fica onde está.
import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react'

export default function Scroll({ k, top, children }: { /** Outro valor: outra coisa aberta, e a rolagem recomeça. */ k: string; top: boolean; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  const follow = useRef(!top)
  const last = useRef(0)
  const end = () => box.current && (box.current.scrollTop = box.current.scrollHeight)
  useLayoutEffect(() => {
    follow.current = !top
    if (top) box.current!.scrollTop = 0
    else end()
  }, [k, top])
  useEffect(() => {
    const grow = new ResizeObserver(() => follow.current && end())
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
        if (b.scrollHeight - b.scrollTop - b.clientHeight < 30) follow.current = true
        else if (b.scrollTop < last.current) follow.current = false
        last.current = b.scrollTop
      }}
    >
      <div className="column">{children}</div>
    </div>
  )
}
