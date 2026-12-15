// A conversa na tela, feita do que o núcleo manda. Nenhuma regra de produto aqui (o núcleo já
// decidiu tudo): só onde cada coisa aparece e o que substitui o quê.
import type { Level } from './protocol/Level'
import type { Linked } from './protocol/Linked'
import type { Out } from './protocol/Out'
import type { Task } from './protocol/Task'

type Of<T extends Out['t']> = Extract<Out, { t: T }>
export type Proposal = Of<'proposal'>
export type Decided = Of<'decided'>
export type Turn = Of<'done'>

export type Item =
  | { k: 'mine'; text: string }
  | { k: 'route'; line: string }
  | { k: 'text'; text: string }
  | { k: 'done'; turn: Turn }
  | { k: 'card'; p: Proposal; decided: Decided | null }
  | { k: 'event'; line: string }
  | { k: 'note'; level: Level; text: string }

export type Chat = {
  items: Item[]
  /** Os passos do turno em andamento; a próxima linha os substitui. */
  live: string | null
  /** O texto que o cérebro está escrevendo, até o bloco chegar inteiro (`text`) ou o turno acabar. */
  partial: string
  front: string
  /** As frentes ligadas à atual (`links.toml`), os chips do topo. */
  links: Linked[]
  busy: boolean
  /** As tarefas do painel da direita, pelo id: a última versão de cada uma que o núcleo mandou. */
  tasks: Record<string, Task>
}

export const empty: Chat = { items: [], live: null, partial: '', front: 'geral', links: [], busy: false, tasks: {} }

/** `fresh`: o núcleo vai mandar a conversa desde o começo (a tela religou). */
export type Action = Out | { t: 'fresh' }

// ponytail: copia a lista a cada mensagem; uma conversa de dias pede uma estrutura que não copie.
export function step(c: Chat, o: Action): Chat {
  const add = (it: Item): Chat => ({ ...c, live: null, items: [...c.items, it] })
  // O último cartão com o id: depois de um `leme rebuild` os ids recomeçam, e um cartão novo não pode
  // cair em cima de um antigo que veio da execução anterior.
  const card = (id: number) => {
    for (let i = c.items.length - 1; i >= 0; i--) {
      const it = c.items[i]
      if (it.k === 'card' && it.p.id === id) return i
    }
    return -1
  }
  const put = (i: number, it: Item): Chat => ({ ...c, live: null, items: c.items.map((x, j) => (j === i ? it : x)) })
  switch (o.t) {
    case 'fresh':
      return empty
    case 'steps':
      return { ...c, live: o.line }
    case 'front':
      return { ...c, front: o.ws, links: o.links }
    case 'busy':
      return o.busy ? { ...c, busy: true } : { ...c, busy: false, live: null, partial: '' }
    case 'partial':
      return { ...c, live: null, partial: c.partial + o.text }
    case 'task':
      return { ...c, tasks: { ...c.tasks, [o.task.id]: o.task } }
    case 'taskgone': {
      const tasks = { ...c.tasks }
      delete tasks[o.id]
      return { ...c, tasks }
    }
    case 'quit':
      return c
    case 'clear':
      return { ...c, items: [], live: null, partial: '' }
    case 'mine':
      return add({ k: 'mine', text: o.text })
    case 'route':
      return add({ k: 'route', line: o.line })
    case 'text':
      return { ...add({ k: 'text', text: o.text }), partial: '' }
    case 'done':
      return { ...add({ k: 'done', turn: o }), partial: '' }
    case 'event':
      return add({ k: 'event', line: o.line })
    case 'note':
      return add({ k: 'note', level: o.level, text: o.text })
    case 'proposal': {
      // Editada, a proposta volta com o mesmo id: o cartão que espera muda no lugar e pede a decisão
      // de novo. Um decidido (ou expirado) com o mesmo id fica como está.
      const i = card(o.id)
      const it = c.items[i]
      return it?.k === 'card' && it.decided === null ? put(i, { k: 'card', p: o, decided: null }) : add({ k: 'card', p: o, decided: null })
    }
    case 'decided': {
      const i = card(o.id)
      const it = c.items[i]
      if (it?.k !== 'card') return add({ k: 'note', level: o.status === 'falhou' ? 'warn' : 'dim', text: o.line })
      return put(i, { ...it, decided: o })
    }
  }
}
