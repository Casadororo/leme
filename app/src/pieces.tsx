// O que se diz de uma tarefa em toda a tela: os estados e as palavras deles, as contas («2 trabalhos») e as peças pequenas
// que a conversa, a lateral e a ficha usam. O estado vem do núcleo.
import { useEffect, useState } from 'react'
import { gist, summary } from './markdown'
import type { Pr } from './protocol/Pr'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'

/** A ordem dos estados, a mesma do núcleo (`tasks::STATES`): o que pede o operador primeiro. */
export const ORDER = ['precisa de você', 'pronto', 'sem conclusão', 'rodando', 'falhou', 'parado']
export const ASKS = 'precisa de você'
const ENDED = ['pronto', 'sem conclusão', 'falhou', 'parado']
export const ended = (t: Task) => ENDED.includes(t.state)
export const rank = (t: Task) => ORDER.indexOf(t.state)

const NAMES: Record<string, [string, string]> = {
  trabalho: ['trabalho', 'trabalhos'],
  pesquisa: ['pesquisa', 'pesquisas'],
  card: ['card', 'cards'],
  mensagem: ['mensagem', 'mensagens'],
  merge: ['merge', 'merges'],
  versao: ['versão', 'versões'],
  tarefa: ['tarefa', 'tarefas'],
  fonte: ['fonte', 'fontes'],
  arquivo: ['arquivo', 'arquivos'],
  passo: ['passo', 'passos'],
}
/** `2 trabalhos`, `1 pesquisa`. */
export const count = (n: number, kind: string) => `${n} ${(NAMES[kind] ?? [kind, kind])[n === 1 ? 0 : 1]}`
/** `a, b e c`. */
export const and = (xs: string[]) => (xs.length < 2 ? xs.join('') : `${xs.slice(0, -1).join(', ')} e ${xs.at(-1)}`)
/** O tipo da tarefa pelo id (`trabalho:123`), quando ela já saiu do painel. */
export const kindOf = (id: string) => id.split(':')[0]

/** Conta por uma chave, na ordem em que aparecem. */
export function tally<T>(xs: T[], key: (x: T) => string): [string, number][] {
  const m = new Map<string, number>()
  for (const x of xs) m.set(key(x), (m.get(key(x)) ?? 0) + 1)
  return [...m]
}

/** A janela minimizada ou escondida. `document.hidden` não o diz (main.cjs): quem diz é o `data-hidden`. */
export const away = () => document.documentElement.hasAttribute('data-hidden')

/** Desenha de novo a cada `ms` enquanto `on` e a janela está à vista. Devolve quantas vezes. */
export function useTick(on: boolean, ms = 1000) {
  const [n, set] = useState(0)
  useEffect(() => {
    if (!on) return
    const t = setInterval(() => away() || set((n) => n + 1), ms)
    return () => clearInterval(t)
  }, [on, ms])
  return n
}

/** A ordem dos PRs: o que pede ação primeiro. */
const PR_ORDER = ['CI vermelho', 'aberto', 'em revisão', 'mergeado', 'fechado']
export const prRank = (p: Pr) => (PR_ORDER.indexOf(p.state) + PR_ORDER.length + 1) % (PR_ORDER.length + 1)

/** O estado como se lê: o trabalho «sem conclusão» entregou parte do pedido. */
export const named = (kind: string, state: string) => (kind === 'trabalho' && state === 'sem conclusão' ? 'pronto em parte' : state)

/** O verbo do bloco pelo estado. */
export function verb(t: Task) {
  if (t.state === 'rodando') return t.kind === 'pesquisa' ? 'Pesquisando' : t.kind === 'analise' ? 'Analisando' : 'Trabalhando'
  return { 'precisa de você': 'Precisa de você', pronto: 'Pronto', 'sem conclusão': 'Sem conclusão', 'pronto em parte': 'Pronto em parte', falhou: 'Falhou', parado: 'Parou' }[named(t.kind, t.state)] ?? t.state
}

/** Em que pé está uma mensagem do operador à tarefa: a classe e o que a tela diz. Na fila, ela vai na
 * próxima pausa; a tarefa que acabou antes não a leu. */
export function toldState(m: Told, over: boolean): [string, string] {
  if (m.read !== null) return ['lida', 'lida']
  if (m.error) return ['erro', `não chegou: ${m.error}`]
  if (over) return ['erro', 'não foi: a tarefa acabou antes']
  return m.sent === null ? ['fila', 'vai na próxima pausa'] : ['fila', 'entregando']
}

/** O resumo de uma tarefa vem do modelo em markdown (`docs/`, **negrito**): no tema de leitura, pelo
 * mesmo `render` da resposta, que escapa o HTML. */
export function Summary({ text, className = 'summary' }: { text: string; className?: string }) {
  return <div className={`${className} md`} dangerouslySetInnerHTML={{ __html: summary(text) }} />
}

/** Uma tarefa numa linha, embaixo do nome dela: o passo de agora, a espera ou como terminou. */
/** O que o operador pediu para depois: enquanto não tem vez, uma linha no trabalho. */
export const later = (t: Task) => t.depois && `${t.state === 'pronto' || !ended(t) ? 'A seguir' : 'Ficou esperando'}: «${t.depois}»`
export const sub = (t: Task) => (t.state === 'rodando' ? (t.progress ?? 'rodando') : t.state === ASKS ? 'precisa de você' : (t.summary ? gist(t.summary) : t.state))

/** O link do que uma ação criou ou enviou: «Abrir no <lugar>», com o host ao passar o mouse (o rótulo
 * é só texto). Abre no navegador pelo caminho dos outros links. */
export function OpenLink({ l }: { l: { url: string; label: string } }) {
  let host = l.url
  try {
    host = new URL(l.url).host
  } catch {
    // o núcleo só manda http(s); o que não lê fica como veio
  }
  return (
    <a className="open-link" data-testid="abrir-link" href={l.url} target="_blank" rel="noreferrer" title={host}>
      Abrir no {l.label}
    </a>
  )
}

