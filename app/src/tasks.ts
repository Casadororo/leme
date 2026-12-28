// O que a lateral e a ficha dizem de uma tarefa, tirado do que o núcleo mandou: o sinal, quanto do plano já foi, há
// quanto tempo, e quais aparecem. Nenhuma regra de produto: o estado é o do núcleo.
import { headed, needs, type Chat } from './chat'
import type { Goto } from './notify'
import { ASKS, ended } from './pieces'
import type { Task } from './protocol/Task'

export type Look = 'rodando' | 'esperando' | 'espera' | 'pronto' | 'parte' | 'inconclusivo' | 'falhou' | 'cancelado'

/** O sinal de um estado. O trabalho «sem conclusão» entregou parte do pedido; a pesquisa, não achou resposta. */
export function look(t: Task): Look {
  if (t.state === ASKS) return 'espera'
  if (t.state === 'sem conclusão') return t.kind === 'trabalho' ? 'parte' : 'inconclusivo'
  if (t.state === 'rodando' || t.state === 'pronto' || t.state === 'falhou') return t.state
  return 'cancelado'
}

/** Os passos feitos sobre o total, ou, do trabalho que entregou parte, os itens do pedido. Sem plano, nada: o núcleo
 * não sabe quanto falta. Se o plano cresce, a conta recua com ele. */
export function share(t: Task): number | null {
  const list = ended(t) && t.wanted.length ? t.wanted : t.plan
  return list.length ? list.filter((s) => s.state === 'feito').length / list.length : null
}

/** «42 s», «3 min», «1 h 05». */
export function elapsed(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000))
  if (s < 60) return `${s} s`
  if (s < 3600) return `${Math.floor(s / 60)} min`
  return `${Math.floor(s / 3600)} h ${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}`
}

/** Quanto durou, ou há quanto tempo roda. Com o leme fechado, `ended_at` é a hora em que ele abriu e viu. */
export const took = (t: Task) => elapsed((ended(t) ? (t.done_at ?? t.ended_at ?? Date.now()) : Date.now()) - t.started_at)

/** «Hoje», na lateral: o que terminou nas últimas 16 h. */
export const DAY = 16 * 3_600_000

/** A análise tem a linha dela (`SessionRow`): a tarefa de cada pedido a ela não aparece de novo. */
const own = (tasks: Record<string, Task>) => Object.values(tasks).filter((t) => t.kind !== 'analise')
/** Um card, uma mensagem ou um merge que roda é o cartão da conversa que o mostra. A versão que está saindo, não: o cartão
 * acaba no Enter, e os pacotes levam minutos. */
export const running = (tasks: Record<string, Task>) =>
  own(tasks)
    .filter((t) => t.state === 'rodando' && ['trabalho', 'pesquisa', 'versao'].includes(t.kind))
    .sort((a, b) => a.started_at - b.started_at)
export const over = (tasks: Record<string, Task>, now: number) =>
  own(tasks)
    .filter((t) => t.ended_at !== null && now - t.ended_at < DAY)
    .sort((a, b) => b.ended_at! - a.ended_at!)

/** Quantas terminadas cabem na lateral sem rolar, com o que já ocupa a barra em cima delas. Poucas rodando ficam
 * abertas, com os passos à vista, e tomam o lugar de seis linhas cada. */
export const room = (height: number, wide: boolean, run: number, wait: number, asks: number) =>
  Math.max(3, Math.floor((height - 380) / (wide ? 48 : 32)) - (few(run) ? run * 6 : run) - Math.ceil(wait * 1.5) - asks * 2)
export const few = (run: number) => run <= 2

/** As terminadas à vista: as mais novas e, sempre, a que não terminou bem. */
export const fit = (done: Task[], cap: number) => done.filter((t, i) => i < cap || t.state !== 'pronto')

/** O que espera o operador, com o nome e o que é, na ordem da lateral: as perguntas, os cartões e os pedidos sem
 * resposta. */
export type Need = { to: Goto; title: string; what: string; t?: Task }
export function asked(c: Chat): Need[] {
  const cards = new Map([c.items, ...Object.values(c.sides)].flat().flatMap((it) => (it.k === 'card' ? [[String(it.p.id), it.p] as const] : [])))
  const order = { question: 0, card: 1, request: 2 } as Record<Goto['k'], number>
  return needs(c)
    .flatMap((to): Need[] => {
      if (to.k === 'question') return c.tasks[to.id] ? [{ to, title: c.tasks[to.id].title, what: 'pergunta', t: c.tasks[to.id] }] : []
      const p = to.k === 'card' && cards.get(to.id)
      if (p) return [{ to, title: headed(p) ? p.verb : p.title, what: p.to.split(' · ')[0] }]
      const a = c.asking.find((x) => x.id === to.id)
      return a ? [{ to, title: a.text, what: a.note }] : []
    })
    .sort((a, b) => order[a.to.k] - order[b.to.k])
}
