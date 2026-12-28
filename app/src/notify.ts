// A notificação do sistema para o que precisa do operador e o que terminou (`Settings.notifications`).
// O que sai é o que o ouvinte dos sons já classificou (`sound.ts`), nunca a conversa que volta ao abrir
// ou recarregar. Por padrão, só com a janela fora de foco; com ela em foco, fica o som. Seguidas, elas
// se juntam como os avisos da conversa («3 terminaram: 2 trabalhos e 1 pesquisa») até o operador
// voltar à janela, que as recolhe: uma notificação à vista por grupo, que a seguinte do grupo
// substitui. Quem a mostra é o processo principal (o `Notification` do Electron), e o clique traz a
// janela para a frente no primeiro do grupo (`Goto`).
import { and, count, verb } from './pieces'
import type { Settings } from './protocol/Settings'
import type { Happened } from './sound'

type Group = 'precisa' | 'terminou'
/** Onde o clique leva: a pergunta (pelo id da tarefa), o cartão (pelo id dele), a tarefa, o pedido que
 * espera uma resposta ou, só na conversa, uma mensagem dela. */
export type Goto = { k: Happened['k'] | 'request' | 'mine'; id: string }
/** O que a tela pede ao processo principal. */
export type Notice = { group: Group; title: string; body: string; to: Goto }

/** Quantos nomes a notificação de um grupo lista; o resto entra só na conta. */
const NAMES = 3

const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s)
const name = (h: Happened) => (h.k === 'card' ? h.p.title : h.k === 'agenda' ? h.title : h.task.title)

/** O que uma notificação sozinha diz: o título e o texto. */
function one(h: Happened): [string, string] {
  if (h.k === 'question') return [`Precisa de você · ${h.task.title}`, h.task.summary ?? 'quer saber como seguir']
  if (h.k === 'card') return [`Espera o seu Enter · ${h.p.title}`, h.p.text]
  if (h.k === 'agenda') return [h.title, h.text]
  return [`${verb(h.task)} · ${h.task.title}`, h.task.summary ?? '']
}

/** O que se juntou num grupo: quantos, de que tipo, os primeiros nomes e o primeiro, que é onde o
 * clique leva. Nada cresce além disso, por mais que o operador fique fora. */
type Pile = { first: Happened; n: number; kinds: Map<string, number>; names: string[] }

function say(g: Group, p: Pile): [string, string] {
  if (p.n === 1) return one(p.first)
  const head = g === 'terminou' ? `${p.n} terminaram: ${and([...p.kinds].map(([k, n]) => count(n, k)))}` : `${p.n} precisam de você`
  const more = p.n > p.names.length ? ` e mais ${p.n - p.names.length}` : ''
  return [head, p.names.join(' · ') + more]
}

/** Recebe cada acontecimento do ouvinte e pede a notificação ao processo principal (`show`); com
 * `null`, pede que recolha as que estão à vista. */
export function notifier(settings: () => Settings | null, show: (n: Notice | null) => void) {
  const piles = new Map<Group, Pile>()
  const changed = new Set<Group>()
  let timer = 0
  // De volta à janela, o que se juntou já foi visto: o que saiu some do sistema, e a próxima começa de novo.
  window.addEventListener('focus', () => {
    piles.clear()
    show(null)
  })
  const flush = () => {
    timer = 0
    for (const g of changed) {
      const p = piles.get(g)
      if (!p) continue
      const [title, body] = say(g, p)
      const first = p.first
      show({ group: g, title: clip(title, 120), body: clip(body, 240), to: { k: first.k, id: first.k === 'card' ? String(first.p.id) : first.k === 'agenda' ? first.id : first.task.id } })
    }
    changed.clear()
  }
  return (h: Happened) => {
    const s = settings()?.notifications
    if (!s?.[h.k]) return
    const g: Group = h.k === 'task' ? 'terminou' : 'precisa'
    // Com a janela em foco, o operador está vendo: fica o som, ou (com a notificação ligada também
    // assim) uma notificação que não se junta às de antes.
    if (document.hasFocus()) {
      if (s.unfocused_only) return
      piles.delete(g)
    }
    const p = piles.get(g) ?? { first: h, n: 0, kinds: new Map<string, number>(), names: [] }
    p.n++
    const kind = h.k === 'card' || h.k === 'agenda' ? h.k : h.task.kind
    p.kinds.set(kind, (p.kinds.get(kind) ?? 0) + 1)
    if (p.names.length < NAMES) p.names.push(name(h))
    piles.set(g, p)
    changed.add(g)
    // O que acontece junto (o fim do turno e o cartão dele, três trabalhos no mesmo instante) sai numa
    // notificação só.
    timer ||= window.setTimeout(flush, 300)
  }
}
