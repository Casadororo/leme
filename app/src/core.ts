// A ligação com o núcleo, pela ponte do preload: a tela manda cada `In` e recebe cada `Out` do
// processo principal, que é quem fala com o núcleo pelos tubos dele. Nenhuma porta, nenhum token.
import type { Goto, Notice } from './notify'
import type { In } from './protocol/In'
import type { Out } from './protocol/Out'

/** O que o processo principal mostra do app na tela de configurações: a versão, a atualização, os
 * idiomas da verificação ortográfica, com o estado do dicionário de cada um, e o atalho do sistema que
 * traz o leme (`ligado`; `wayland` ou `ocupado`, e o sistema liga uma tecla a `command`; `dev`, fora do
 * pacote). */
export type AppInfo = {
  version: string
  update: Update
  languages: string[]
  dictionaries: Record<string, 'baixando' | 'falhou' | 'pronto'>
  shortcut: { keys: string; state: 'ligado' | 'wayland' | 'ocupado' | 'dev'; command: string } | null
}

/** O passo da atualização (`update.cjs`): `fora` é o app que não se atualiza (fora do pacote e no demo). `notes`
 * são as notas do release como o GitHub as manda (HTML); `checked`, a hora da última procura. */
export type Update = {
  step: 'fora' | 'parada' | 'procurando' | 'em-dia' | 'disponivel' | 'baixando' | 'pronta' | 'instalando' | 'erro'
  version?: string
  notes?: string
  percent?: number
  error?: string
  checked?: string
}
/** O que a tela pede ao atualizador, sem mais nada: nem endereço, nem caminho, nem versão. */
export type UpdateAct = 'check' | 'download' | 'install'

/** O que o processo principal manda: um `Out`, ou como está a ligação (`fresh`: o núcleo vai mandar a
 * conversa desde o começo; `live`: o que vem depois é novo, e não a conversa de antes; `down`: o
 * núcleo caiu ou reinicia; `show`: o atalho trouxe a janela, o cursor vai à caixa), ou o `AppInfo`, ou o
 * clique numa notificação (`goto`). */
type Msg = Out | { t: 'fresh' } | { t: 'live' } | { t: 'down' } | { t: 'show' } | ({ t: 'app' } & AppInfo) | { t: 'goto'; to: Goto }

declare global {
  interface Window {
    leme?: { send(i: In): void; listen(fn: (m: Msg) => void): () => void; zoom(step: number): void; notify(n: Notice | null): void; update(act: UpdateAct): void }
  }
}

export type Link = 'abrindo' | 'ligado' | 'religando'

export type Core = { send(i: In): void; notify(n: Notice | null): void; update(act: UpdateAct): void; close(): void }

/** A cada ligação, o núcleo manda a conversa desde o começo: `fresh` avisa a tela para esquecer a
 * anterior antes de recebê-la de novo. «ligado» só quando o núcleo respondeu, com as configurações (a
 * primeira coisa que ele manda): o processo dele nasce bem antes. Fora do Electron não há ponte, e a tela
 * fica em «abrindo». */
export function connect(on: { out(o: Out): void; link(l: Link): void; fresh(): void; live(): void; app(a: AppInfo): void; show(): void; goto(to: Goto): void }): Core {
  const bridge = window.leme
  if (!bridge) return { send() {}, notify() {}, update() {}, close() {} }
  const close = bridge.listen((m) => {
    if (m.t === 'fresh') on.fresh()
    else if (m.t === 'down') on.link('religando')
    else if (m.t === 'live') on.live()
    else if (m.t === 'app') on.app(m)
    else if (m.t === 'show') on.show()
    else if (m.t === 'goto') on.goto(m.to)
    else {
      if (m.t === 'settings') on.link('ligado')
      on.out(m)
    }
  })
  return { send: (i) => bridge.send(i), notify: (n) => bridge.notify(n), update: (a) => bridge.update(a), close }
}
