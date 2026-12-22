// O cartão de uma ação que o leme prepara (um card, uma mensagem, um merge, um trabalho). Um
// componente só: ele não pergunta o tipo da ação. O que muda vem do núcleo no protocolo: o verbo
// («Criar»), o verbo em andamento («Criando…»), o feito («Criado»), o que se pode trocar e o link do
// que a ação criou. Nasce pequeno (o título, o destino e um resumo de até 2 linhas, cortado do próprio
// texto pelo núcleo); «ver tudo» abre o resto.
import { useState } from 'react'
import { Icon, KIND_ICON } from './icons'
import { OpenLink } from './pieces'
import type { Choice } from './protocol/Choice'
import type { Card } from './chat'

/** `keys`: as teclas da caixa vazia decidem este cartão (`nextCard`); com vários esperando, os outros não
 * as mostram. `age`: de quando ele é, se não é de agora. */
export function ActionCard({ c, decide, keys, age }: { c: Card; decide: (id: number, choice: Choice, text?: string) => void; keys: boolean; age: string | null }) {
  const { p, decided, run, tap } = c
  const [open, setOpen] = useState(p.open)
  const [draft, setDraft] = useState<string | null>(null)
  // Troca do que o núcleo diz que se pode trocar (o quadro de um card): o valor novo, digitado.
  const [swap, setSwap] = useState<string | null>(null)
  // T3: o nome do alvo digitado; o botão só liga quando ele bate (o núcleo confere de novo).
  const [typed, setTyped] = useState('')
  const named = !p.confirm || typed.trim() === p.confirm
  const waiting = decided === null && run === null && tap === null
  // O botão apertado, na hora: o cartão recolhe e mostra o andamento sem esperar o núcleo.
  const busy = decided === null && (run !== null || tap === 'approve')
  const cancelling = tap === 'cancel'
  const refused = decided === null && tap === 'refuse'
  const retrying = tap === 'retry'
  const status = refused ? 'recusada' : busy || retrying ? 'rodando' : (decided?.status ?? 'pendente')
  const approve = () => named && decide(p.id, 'approve', p.confirm ? typed.trim() : undefined)
  const saveSwap = () => swap?.trim() && (decide(p.id, 'board', swap.trim()), setSwap(null))
  const editing = waiting && (draft !== null || swap !== null)
  const expanded = waiting && (open || editing)
  // O núcleo diz quais avisos são ruins; a tela só os pinta.
  const warns = p.bad
  const ok = p.checks.filter((x) => !p.bad.includes(x))
  const more = !p.whole || !!p.rationale || !!p.alt || !!p.detail || !!p.opens || ok.length > 0
  return (
    <article className={`proposal ${p.tier.toLowerCase()} ${status} ${expanded ? 'aberto' : 'recolhido'}`} data-testid={`proposta-${p.id}`}>
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[p.kind] ?? 'envio'} size={14} />
        </span>
        <strong>{p.title}</strong>
        {waiting && age && (
          <span className="age" data-testid="idade">
            {age}
          </span>
        )}
        <span className="tier">{p.tier_label}</span>
      </header>
      <p className="to-line">
        <span className="dt">para</span> <span className="to">{p.to}</span>
      </p>
      {!expanded && p.summary && (
        <p className="summary" data-testid="resumo-do-cartao">
          {p.summary}
        </p>
      )}
      {expanded && (
        <>
          <dl>
            {p.rationale && (
              <>
                <dt>por quê</dt>
                <dd className="why">{p.rationale}</dd>
              </>
            )}
            {p.alt && (
              <>
                <dt>outra opção</dt>
                <dd className="alt">{p.alt}</dd>
              </>
            )}
            {p.opens && (
              <>
                <dt>depois</dt>
                <dd className="opens">botão «Abrir no {p.opens}»</dd>
              </>
            )}
          </dl>
          {ok.length > 0 && (
            <ul className="checks">
              {ok.map((x) => (
                <li key={x}>
                  <Icon n="check" size={13} />
                  {x}
                </li>
              ))}
            </ul>
          )}
          {draft === null ? (
            <blockquote className="exact">{p.text}</blockquote>
          ) : (
            <textarea className="exact" aria-label="texto da proposta" data-edicao autoFocus value={draft} rows={2} onChange={(e) => setDraft(e.target.value)} />
          )}
          {p.detail && (
            <details className="ids">
              <summary>detalhes</summary>
              <p>{p.detail}</p>
            </details>
          )}
        </>
      )}
      {/* O que é ruim fica à vista, recolhido ou aberto. */}
      {waiting && warns.length > 0 && (
        <ul className="checks">
          {warns.map((x) => (
            <li key={x} className="bad">
              <Icon n="alerta" size={13} />
              {x}
            </li>
          ))}
        </ul>
      )}
      {waiting && p.warn && <p className="warn">⚠ {p.warn}</p>}
      <footer>
        {refused && (
          <span className="result recusada" data-testid="decisao">
            Recusado
          </span>
        )}
        {decided !== null && !busy && !retrying && <Done c={c} decide={decide} />}
        {(busy || retrying) && (
          <>
            <button className="primary working" disabled data-testid="executando">
              <span className="spin" aria-hidden />
              {cancelling ? 'Cancelando…' : p.doing}
            </button>
            {run?.cancel && !cancelling && (
              <button className="ghost" data-testid="cancelar" onClick={() => decide(p.id, 'cancel')}>
                Cancelar
              </button>
            )}
          </>
        )}
        {waiting && draft !== null && (
          <>
            <button className="primary" onClick={() => (decide(p.id, 'edit', draft), setDraft(null))}>
              Salvar
            </button>
            <button onClick={() => setDraft(null)}>Cancelar</button>
          </>
        )}
        {waiting && swap !== null && (
          <>
            <input
              className="confirm"
              aria-label={p.swap?.hint ?? 'novo valor'}
              placeholder={p.swap?.hint}
              data-edicao
              autoFocus
              value={swap}
              onChange={(e) => setSwap(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && saveSwap()}
            />
            <button className="primary" onClick={saveSwap}>
              Trocar
            </button>
            <button onClick={() => setSwap(null)}>Cancelar</button>
          </>
        )}
        {waiting && draft === null && swap === null && p.needs_enter && (
          <>
            {p.confirm && (
              <input
                className="confirm"
                aria-label="nome do alvo"
                placeholder={`digite ${p.confirm}`}
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && approve()}
              />
            )}
            <button className="primary" disabled={!named} onClick={approve}>
              {p.verb} {keys && <kbd>Enter</kbd>}
            </button>
            {more && (
              <button className="ghost" data-testid="ver-tudo" aria-expanded={expanded} onClick={() => setOpen(!open)}>
                {expanded ? 'recolher' : 'ver tudo'}
              </button>
            )}
            {!expanded && p.hides && (
              <span className="hides" data-testid="o-que-esconde">
                {p.hides}
              </span>
            )}
            {p.editable && (
              <button
                data-key="e"
                onClick={() => {
                  setOpen(true)
                  setDraft(p.text)
                }}
              >
                Editar {keys && <kbd>e</kbd>}
              </button>
            )}
            {p.swap && (
              <button
                onClick={() => {
                  setOpen(true)
                  setSwap('')
                }}
              >
                {p.swap.label} {keys && <kbd>{p.swap.key}</kbd>}
              </button>
            )}
            <button className="ghost" onClick={() => decide(p.id, 'refuse')}>
              Recusar {keys && <kbd>x</kbd>}
            </button>
            {c.edited && <span className="edited">editado · pede o Enter de novo</span>}
            {p.confirm && <span className="hint">Enter sozinho não aprova</span>}
          </>
        )}
        {waiting && !p.needs_enter && <span className="hint">roda direto</span>}
      </footer>
    </article>
  )
}

/** O fim da ação: o feito com o link do que ela criou e a conferência que chega atrás, a falha com o
 * motivo e o «tentar de novo», a parada em dúvida (que nunca se refaz sozinha), ou a linha do que não
 * foi adiante. */
function Done({ c, decide }: { c: Card; decide: (id: number, choice: Choice, text?: string) => void }) {
  const { p, decided, checked } = c
  if (!decided) return null
  if (decided.status === 'feita') {
    const l = decided.link
    return (
      <>
        <span className="result feita" data-testid="decisao">
          <Icon n="check" size={14} />
          {p.done}
        </span>
        {l && <OpenLink l={l} />}
        <span className={`checked ${checked ? (checked.ok ? 'ok' : 'bad') : 'wait'}`} data-testid="conferencia">
          {checked ? checked.line : decided.check ? 'conferindo…' : decided.line.replace(/^✓ /, '')}
        </span>
      </>
    )
  }
  if (decided.status === 'falhou') {
    return (
      <>
        <span className="result falhou" data-testid="decisao">
          <Icon n="alerta" size={14} />
          Não deu certo: {decided.line}
        </span>
        {decided.retry && (
          <button className="primary" data-testid="tentar-de-novo" onClick={() => decide(p.id, 'retry')}>
            Tentar de novo
          </button>
        )}
      </>
    )
  }
  if (decided.status === 'incerta') {
    // A frase primeiro; o texto da própria ferramenta (um timeout, um 502) fica em «ver tudo».
    const [said, ...rest] = decided.line.split('\n')
    return (
      <>
        <span className="result incerta" data-testid="decisao">
          <Icon n="alerta" size={14} />
          {said}
        </span>
        {rest.length > 0 && (
          <details className="tool-text">
            <summary>ver tudo</summary>
            <pre data-testid="texto-da-ferramenta">{rest.join('\n')}</pre>
          </details>
        )}
      </>
    )
  }
  return (
    <span className={`result ${decided.status}`} data-testid="decisao">
      {decided.status === 'recusada' ? 'Recusado' : decided.line}
    </span>
  )
}
