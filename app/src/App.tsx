import { useEffect, useState } from 'react'
import { connect, type Link } from './core'
import type { Out } from './protocol/Out'

export default function App() {
  const [link, setLink] = useState<Link>('ligando')
  const [outs, setOuts] = useState<Out[]>([])
  useEffect(() => {
    const core = connect({
      out: (o) => setOuts((all) => [...all, o]),
      link: setLink,
      fresh: () => setOuts([]),
    })
    return core.close
  }, [])
  return (
    <main>
      <header>
        leme · <span data-testid="link">{link}</span>
      </header>
      {outs.map((o, i) => (o.t === 'note' ? <p key={i}>{o.text}</p> : null))}
    </main>
  )
}
