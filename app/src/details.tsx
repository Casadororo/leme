// As partes de uma tarefa que a lateral e a ficha mostram: o que ela faz agora, os passos, as fontes, os arquivos, o
// que ficou de fora do pedido e os PRs. O que passa do que cabe abre no lugar.
import { useState, type ReactNode } from 'react'
import { Icon, SRC_ICON } from './icons'
import { count, prRank } from './pieces'
import type { Changed } from './protocol/Changed'
import type { Pr } from './protocol/Pr'
import type { Source } from './protocol/Source'
import type { Step } from './protocol/Step'

/** A frase de agora: a que chega entra no lugar da anterior. */
export const Now = ({ text }: { text: string }) => (
  <span className="agora" key={text}>
    <span className="entra">{text}</span>
  </span>
)

/** Os `max` primeiros e um botão com o resto. */
function Some<T>({ list, max, className, more, row, testid }: { list: T[]; max: number; className: string; more: (n: number) => string; row: (x: T) => ReactNode; testid?: string }) {
  const [all, setAll] = useState(false)
  if (list.length === 0) return null
  // Um botão para mostrar só mais um gasta a linha em que ele caberia.
  const cut = !all && list.length > max + 1
  return (
    <>
      <ul className={className} data-testid={testid}>
        {(cut ? list.slice(0, max) : list).map(row)}
      </ul>
      {cut && (
        <button className="ghost resto" onClick={() => setAll(true)}>
          {more(list.length - max)}
        </button>
      )}
    </>
  )
}

/** O plano, passo a passo, com o desvio ou o motivo da parede embaixo do passo. */
export const Steps = ({ plan }: { plan: Step[] }) =>
  plan.length ? (
    <ol className="passos" data-testid="passos">
      {plan.map((s, i) => (
        <li key={i} className={`p-${s.state}`}>
          <i aria-hidden>{s.state === 'feito' ? <Icon n="check" size={11} /> : s.state === 'falhou' ? <Icon n="x" size={11} /> : null}</i>
          <span>
            {s.label}
            <span className="sr-only">, {s.state}</span>
          </span>
          {s.note && <em className="entra">{s.note}</em>}
        </li>
      ))}
    </ol>
  ) : null

export const Sources = ({ list, max = 8 }: { list: Source[]; max?: number }) => (
  <Some
    list={list}
    max={max}
    className="fontes"
    testid="fontes"
    more={(n) => `Mostrar mais ${count(n, 'fonte')}`}
    row={(s) => (
      <li key={s.label} title={s.note ?? s.label} className="entra">
        <Icon n={SRC_ICON[s.kind] ?? 'arquivo'} size={13} />
        <span>{s.label}</span>
      </li>
    )}
  />
)

/** Os arquivos que o trabalho mudou, na ordem do núcleo: os maiores primeiro, os que uma ferramenta gerou no fim. */
export const Files = ({ list }: { list: Changed[] }) => (
  <Some
    list={list}
    max={8}
    className="arquivos"
    testid="arquivos"
    more={(n) => `Mostrar mais ${count(n, 'arquivo')}`}
    row={(f) => (
      <li key={f.file} className="entra">
        <code title={f.file}>{f.file}</code>
        <span className="mais">+{f.add}</span>
        {f.del > 0 && <span className="menos">−{f.del}</span>}
        {f.generated && <span className="dim">gerado</span>}
      </li>
    )}
  />
)

/** O pedido em itens, como o leme o conferiu: o que veio, o que faltou e o que não deu para conferir. */
export const Parts = ({ list }: { list: Step[] }) =>
  list.length ? (
    <ul className="partes" data-testid="pedido">
      {list.map((s, i) => (
        // O que veio com uma nota («não conferi») não conta como feito: o leme não viu.
        <li key={i} className={s.state === 'falhou' ? 'falta' : s.state === 'feito' && !s.note ? 'ok' : ''}>
          <Icon n={s.state === 'feito' && !s.note ? 'check' : 'menos'} size={14} />
          <span>{s.label}</span>
          {s.note && <em>{s.note}</em>}
        </li>
      ))}
    </ul>
  ) : null

/** Uma linha de PR: o estado na cor do ponto e em palavras. `why`: o estado por extenso, ao parar o mouse. */
export const PrRow = ({ url, name, title, state, why, tone }: { url: string; name: string; title: string; state: string; why?: string; tone: 'anda' | 'espera' | 'ok' | 'mal' }) => (
  <li className={`pr pr-${tone}`}>
    <i aria-hidden />
    <a href={url} target="_blank" rel="noreferrer" title={name}>
      {/* Só o repositório e o número: o dono é o mesmo em quase todos, e a linha é estreita. */}
      {name.split('/').at(-1)}
    </a>
    <span title={title}>{title}</span>
    <em title={why}>{state}</em>
  </li>
)

const TONE: Record<string, 'anda' | 'espera' | 'ok' | 'mal'> = { mergeado: 'ok', 'CI vermelho': 'mal', 'em revisão': 'espera' }
/** Os PRs de um trabalho, o que pede ação primeiro. */
export const Prs = ({ list }: { list: Pr[] }) =>
  list.length ? (
    <ul className="prs" data-testid="prs">
      {[...list]
        .sort((a, b) => prRank(a) - prRank(b))
        .map((p) => (
          <PrRow key={p.name} url={`https://github.com/${p.name.replace('#', '/pull/')}`} name={p.name} title={p.title} state={p.state === 'mergeado' ? 'entrou' : p.state} tone={TONE[p.state] ?? 'anda'} />
        ))}
    </ul>
  ) : null
