// A ligação com o núcleo, pela ponte do preload: a tela manda cada `In` e recebe cada `Out` do
// processo principal, que é quem fala com o núcleo pelos tubos dele. Nenhuma porta, nenhum token.
import type { In } from './protocol/In'
import type { Out } from './protocol/Out'

/** O que o processo principal manda: um `Out`, ou como está a ligação (`fresh`: o núcleo vai mandar a
 * conversa desde o começo; `down`: o núcleo caiu ou reinicia). */
type Msg = Out | { t: 'fresh' } | { t: 'down' }

declare global {
  interface Window {
    leme?: { send(i: In): void; listen(fn: (m: Msg) => void): () => void }
  }
}

export type Link = 'ligando' | 'ligado' | 'religando'

export type Core = { send(i: In): void; close(): void }

/** A cada ligação, o núcleo manda a conversa desde o começo: `fresh` avisa a tela para esquecer a
 * anterior antes de recebê-la de novo. Fora do Electron não há ponte, e a tela fica em «ligando». */
export function connect(on: { out(o: Out): void; link(l: Link): void; fresh(): void }): Core {
  const bridge = window.leme
  if (!bridge) return { send() {}, close() {} }
  const close = bridge.listen((m) => {
    if (m.t === 'fresh') {
      on.fresh()
      on.link('ligado')
    } else if (m.t === 'down') on.link('religando')
    else on.out(m)
  })
  return { send: (i) => bridge.send(i), close }
}
