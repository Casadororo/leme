// Os PRs que pedem algo do operador: os dele parados primeiro, os prontos para o merge e os reviews que outra pessoa
// pediu. O núcleo decide o que entra e a ordem (`watch::waiting`), e olha o GitHub de tempos em tempos.
import { PrRow } from './details'
import Panel from './Panel'
import type { Waiting } from './protocol/Waiting'

const GROUPS: [string, string, 'mal' | 'ok' | 'espera'][] = [
  ['travada', 'Travados', 'mal'],
  ['pronta', 'Prontos para o merge', 'ok'],
  ['review', 'Reviews pedidos', 'espera'],
]

export default function WaitingPanel({ items, close }: { items: Waiting[]; close: () => void }) {
  return (
    <Panel title="Pull requests" close={close} testid="painel-prs">
      {GROUPS.map(([kind, name, tone]) => {
        const list = items.filter((w) => w.kind === kind)
        return list.length ? (
          <section key={kind} data-testid={`prs-${kind}`}>
            <h3>
              {name} <span>{list.length}</span>
            </h3>
            <ul className="prs">
              {list.map((w) => (
                <PrRow key={w.url} url={w.url} name={w.name} title={w.title} state={w.what.split(': ')[0]} why={w.what} tone={tone} />
              ))}
            </ul>
          </section>
        ) : null
      })}
      {items.length === 0 && <p className="vazio">Nenhum PR espera você agora.</p>}
    </Panel>
  )
}
