// A ligação com o núcleo: um WebSocket em 127.0.0.1 com o token, que religa quando o núcleo reinicia.
import type { In } from './protocol/In'
import type { Out } from './protocol/Out'

type Where = { port: number; token: string }

declare global {
  interface Window {
    leme?: { core(): Promise<Where> }
  }
}

/** No Electron, o preload diz onde está o núcleo; no navegador (só o Vite), a URL: `?port=…&token=…`. */
function where(): Promise<Where> {
  if (window.leme) return window.leme.core()
  const q = new URLSearchParams(location.search)
  return Promise.resolve({ port: Number(q.get('port')), token: q.get('token') ?? '' })
}

export type Link = 'ligando' | 'ligado' | 'religando'

export type Core = { send(i: In): void; close(): void }

/** A cada ligação, o núcleo manda a conversa desde o começo: `fresh` avisa a tela para esquecer a
 * anterior antes de recebê-la de novo. */
export function connect(on: { out(o: Out): void; link(l: Link): void; fresh(): void }): Core {
  let ws: WebSocket | null = null
  let alive = true
  const open = async () => {
    const { port, token } = await where()
    if (!alive) return
    ws = new WebSocket(`ws://127.0.0.1:${port}/?token=${encodeURIComponent(token)}`)
    ws.onopen = () => {
      on.fresh()
      on.link('ligado')
    }
    ws.onmessage = (e) => on.out(JSON.parse(e.data))
    ws.onclose = () => {
      if (!alive) return
      on.link('religando')
      setTimeout(open, 300)
    }
  }
  void open()
  return {
    send(i) {
      if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify(i))
    },
    close() {
      alive = false
      ws?.close()
    },
  }
}
