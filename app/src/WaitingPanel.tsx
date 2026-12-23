// O painel dos PRs. Em cima, os que pedem algo do operador: os dele parados, os prontos para o merge e os reviews que
// outra pessoa pediu. Embaixo, o resto da última olhada no GitHub: em revisão, abertos e os que entraram hoje. O núcleo
// decide o que entra, o estado e a ordem (`watch::waiting`, `watch::pulls`).
import { came } from './Day'
import { PrRow } from './details'
import Panel from './Panel'
import type { Pull } from './protocol/Pull'
import type { Waiting } from './protocol/Waiting'

type Tone = 'anda' | 'espera' | 'ok' | 'mal'
type Row = { url: string; name: string; title: string; state: string; why?: string; tone: Tone }

const ASK: [string, string, Tone][] = [
  ['travada', 'Travados', 'mal'],
  ['pronta', 'Prontos para o merge', 'ok'],
  ['review', 'Reviews pedidos', 'espera'],
]
/** O grupo de cada estado, e como se diz. O vermelho que não pede ação (um rascunho) fica nos abertos. */
const REST: [string, Record<string, [string, Tone]>][] = [
  ['Em revisão', { revisao: ['em revisão', 'espera'], review: ['em revisão', 'espera'] }],
  ['Abertos', { aberto: ['aberto', 'anda'], vermelho: ['CI vermelho', 'mal'] }],
  ['Entraram hoje', { entrou: ['entrou', 'ok'] }],
]

export default function WaitingPanel({ items, prs, at, close }: { items: Waiting[]; prs: Pull[]; at: number | null; close: () => void }) {
  const asked = new Set(items.map((w) => w.url))
  const groups: [string, string, Row[]][] = [
    ...ASK.map(([kind, name, tone]): [string, string, Row[]] => [kind, name, items.filter((w) => w.kind === kind).map((w) => ({ ...w, state: w.what.split(': ')[0], why: w.what, tone }))]),
    ...REST.map(([name, states]): [string, string, Row[]] => [
      Object.keys(states)[0],
      name,
      prs.filter((p) => states[p.state] && !asked.has(p.url)).map((p) => ({ ...p, state: (p.state !== 'vermelho' && p.what) || states[p.state][0], tone: states[p.state][1] })),
    ]),
  ]
  return (
    <Panel title="Pull requests" close={close} testid="painel-prs">
      {groups.map(([kind, name, list]) =>
        list.length ? (
          <section key={kind} data-testid={`prs-${kind}`}>
            <h3>
              {name} <span>{list.length}</span>
            </h3>
            <ul className="prs">
              {list.map((r) => (
                <PrRow key={r.url} url={r.url} name={r.name} title={r.title} state={r.state} why={r.why} tone={r.tone} />
              ))}
            </ul>
          </section>
        ) : null,
      )}
      {groups.every(([, , list]) => !list.length) && <p className="vazio">Nenhum PR aberto agora.</p>}
      {at !== null && <p className="vazio">visto{came(at, Date.now())}</p>}
    </Panel>
  )
}
