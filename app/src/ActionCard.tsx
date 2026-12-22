// O cartão de uma ação que o leme prepara (um card, uma mensagem, um merge, um trabalho). Um componente só: ele não
// pergunta o tipo da ação. O que muda vem do núcleo no protocolo: o verbo («Criar»), o verbo em andamento («Criando…»),
// o feito («Criado»), o que se pode trocar e o link do que a ação criou. Nasce pequeno (o título, o destino e um resumo
// cortado do próprio texto pelo núcleo), e «ver tudo» abre o resto; decidido, vira uma linha.
import { useEffect, useState } from 'react'
import { headed, type Card } from './chat'
import { Icon, KIND_ICON } from './icons'
import { Fold } from './Mark'
import { OpenLink } from './pieces'
import type { Choice } from './protocol/Choice'

type Decide = (id: number, choice: Choice, text?: string) => void

/** Quanto o «Enviado» fica no botão antes de o cartão virar uma linha. */
const SETTLE = 1300

/** `keys`: as teclas da caixa vazia decidem este cartão (`nextCard`); com vários esperando, os outros não
 * as mostram. `age`: de quando ele é, se não é de agora. */
export function ActionCard({ c, decide, keys, age }: { c: Card; decide: Decide; keys: boolean; age: string | null }) {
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
  const busy = tap === 'retry' || (decided === null && (run !== null || tap === 'approve'))
  const refused = decided === null && tap === 'refuse'
  const status = refused ? 'recusada' : busy ? 'rodando' : (decided?.status ?? 'pendente')
  const done = status === 'feita'
  const trouble = status === 'falhou' || status === 'incerta'
  const [settled, settle] = useState(done)
  useEffect(() => {
    if (!done || settled) return
    const t = setTimeout(() => settle(true), SETTLE)
    return () => clearTimeout(t)
  }, [done, settled])
  if ((done && settled) || (!waiting && !busy && !done && !trouble)) return <Line c={c} status={status} />

  const approve = () => named && decide(p.id, 'approve', p.confirm ? typed.trim() : undefined)
  const saveSwap = () => swap?.trim() && (decide(p.id, 'board', swap.trim()), setSwap(null))
  // O nome de um card já é a primeira linha do texto dele, e o resumo vem sem ela.
  const titled = headed(p)
  const editing = waiting && (draft !== null || swap !== null)
  const expanded = waiting && (open || editing)
  // O núcleo diz quais avisos são ruins; a tela só os pinta. O que é ruim fica à vista, recolhido ou aberto.
  const checks = p.checks.filter((x) => expanded || (waiting && p.bad.includes(x)))
  const more = !p.whole || !!p.rationale || !!p.alt || !!p.detail || !!p.opens || p.checks.some((x) => !p.bad.includes(x))
  return (
    <section className={`cartao proposal k-${p.kind} ${p.tier.toLowerCase()} ${status} ${expanded ? 'aberto' : 'recolhido'}`} data-testid={`proposta-${p.id}`} data-m={`c:${p.id}`} data-home="conversa" aria-label={p.title}>
      <header>
        <span className="selo">
          <Icon n={KIND_ICON[p.kind] ?? 'envio'} size={16} />
        </span>
        <span className="dim">{titled ? p.verb : p.title}</span>
        <To to={p.to} />
        {waiting && age && (
          <span className="dim" data-testid="idade">
            {age}
          </span>
        )}
        {p.tier === 'T3' && <span className="tier">{p.tier_label}</span>}
      </header>
      {draft !== null && waiting ? (
        <textarea className="edita" aria-label="texto da proposta" data-edicao autoFocus value={draft} rows={2} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), setDraft(null))} />
      ) : expanded ? (
        <blockquote className="cartao-texto exact">{paragraphs(p.text)}</blockquote>
      ) : (
        (p.summary || titled) && (
          <div className="cartao-texto">
            {titled && <b>{p.title}</b>}
            <p className="resumo" data-testid="resumo-do-cartao">
              {p.summary}
            </p>
          </div>
        )
      )}
      {expanded && (p.rationale || p.alt || p.opens) && (
        <div className="porques">
          {p.rationale && <p className="porque why">Por quê: {p.rationale}</p>}
          {p.alt && <p className="porque alt">Outra opção: {p.alt}</p>}
          {p.opens && <p className="porque opens">Depois: botão «Abrir no {p.opens}»</p>}
        </div>
      )}
      {checks.length > 0 && (
        <ul className="provas checks">
          {checks.map((x) => (
            <li key={x} className={p.bad.includes(x) ? 'bad' : ''}>
              {/* O tamanho da mudança é uma medida, e não algo que passou. */}
              {!/^\d+ arquivos?\b/.test(x) && <Icon n={p.bad.includes(x) ? 'alerta' : 'check'} size={13} />}
              {x}
            </li>
          ))}
        </ul>
      )}
      {expanded && p.detail && (
        <details className="ids">
          <summary>detalhes</summary>
          <p>{p.detail}</p>
        </details>
      )}
      {waiting && p.warn && <p className="porque aviso warn">{p.warn}</p>}
      {waiting && p.confirm && !editing && (
        <label className="confirma">
          <span>
            Digite <b>{p.confirm}</b> para liberar
          </span>
          <input className={`campo ${named ? 'ok' : ''}`} aria-label="nome do alvo" value={typed} spellCheck={false} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && approve()} />
        </label>
      )}
      {trouble && <Trouble c={c} />}
      <div className="acoes">
        {draft !== null && waiting ? (
          <>
            <button className="primary" onClick={() => (decide(p.id, 'edit', draft), setDraft(null))}>
              Guardar o texto
            </button>
            <button className="ghost" onClick={() => setDraft(null)}>
              Descartar
            </button>
          </>
        ) : swap !== null && waiting ? (
          <>
            <input
              className="campo troca"
              aria-label={p.swap?.hint ?? 'novo valor'}
              placeholder={p.swap?.hint}
              data-edicao
              autoFocus
              value={swap}
              onChange={(e) => setSwap(e.target.value)}
              onKeyDown={(e) => (e.key === 'Enter' ? saveSwap() : e.key === 'Escape' && (e.preventDefault(), setSwap(null)))}
            />
            <button className="primary" onClick={saveSwap}>
              Trocar
            </button>
            <button className="ghost" onClick={() => setSwap(null)}>
              Descartar
            </button>
          </>
        ) : waiting && p.needs_enter ? (
          <>
            <button className="primary" disabled={!named} onClick={approve}>
              {p.verb}
              {keys && !p.confirm && <kbd>Enter</kbd>}
            </button>
            {p.swap && (
              <button title={keys ? `${p.swap.label} (${p.swap.key})` : undefined} onClick={() => (setOpen(true), setSwap(''))}>
                {p.swap.label}
              </button>
            )}
            {p.editable && (
              <button data-key="e" title={keys ? 'Editar (e)' : undefined} onClick={() => (setOpen(true), setDraft(p.text))}>
                Editar
              </button>
            )}
            <button className="ghost" title={keys ? 'Recusar (x)' : undefined} onClick={() => decide(p.id, 'refuse')}>
              Recusar
            </button>
            {more && (
              <button className="ghost" data-testid="ver-tudo" aria-expanded={expanded} onClick={() => setOpen(!open)}>
                {expanded ? 'Recolher' : 'Ver tudo'}
              </button>
            )}
            {!expanded && p.hides && (
              <span className="porque" data-testid="o-que-esconde">
                {p.hides}
              </span>
            )}
            {c.edited && <span className="porque aviso">Texto trocado: confirme de novo.</span>}
          </>
        ) : waiting ? (
          <span className="porque">Vai sem pedir confirmação.</span>
        ) : busy || done ? (
          <>
            <button className={`primary v-${status}`} disabled data-testid={busy ? 'executando' : 'decisao'}>
              <span key={status} className="entra">
                {done && <Icon n="check" size={14} />}
                {tap === 'cancel' ? 'Cancelando…' : done ? p.done : p.doing}
              </span>
              {busy && <i className="corre" />}
            </button>
            {busy && run?.cancel && tap !== 'cancel' && (
              <button className="ghost" data-testid="cancelar" onClick={() => decide(p.id, 'cancel')}>
                Cancelar
              </button>
            )}
          </>
        ) : (
          decided?.retry && (
            <button className="primary" data-testid="tentar-de-novo" onClick={() => decide(p.id, 'retry')}>
              Tentar de novo
            </button>
          )
        )}
      </div>
    </section>
  )
}

/** O texto exato, com cada parágrafo no lugar dele: as linhas em branco continuam no texto (quem copia leva o que vai
 * sair), e o respiro entre os parágrafos é o da folha. */
const paragraphs = (text: string) => text.split(/(\n{2,})/).map((x, i) => (i % 2 ? x : <p key={i}>{x}</p>))

/** O destino: o lugar em destaque, e o resto (o fio, o quadro) ao lado. */
function To({ to }: { to: string }) {
  const [place, ...rest] = to.split(' · ')
  return (
    <span className="to">
      <b>{place}</b>
      {rest.length > 0 && <span className="dim"> {rest.join(' · ')}</span>}
    </span>
  )
}

/** O que falhou antes de escrever, com o motivo, ou a parada em dúvida, que nunca se refaz sozinha: a frase primeiro, e o
 * texto da própria ferramenta (um timeout, um 502) guardado embaixo. */
function Trouble({ c }: { c: Card }) {
  const [said, ...rest] = c.decided!.line.split('\n')
  return (
    <>
      <p className="porque aviso" data-testid="decisao">
        {c.decided!.status === 'falhou' && 'Não deu certo: '}
        {said}
      </p>
      {rest.length > 0 && (
        <details className="ids tool-text">
          <summary>ver tudo</summary>
          <pre data-testid="texto-da-ferramenta">{rest.join('\n')}</pre>
        </details>
      )}
    </>
  )
}

/** O cartão decidido: o feito, com o link do que ele criou e a conferência que chega atrás, ou a linha do que não foi
 * adiante. O clique mostra o texto que saiu. */
function Line({ c, status }: { c: Card; status: string }) {
  const { p, decided, checked } = c
  const [on, setOn] = useState(false)
  const done = status === 'feita'
  return (
    <div className={`cartao-linha proposal ${status}`} data-testid={`proposta-${p.id}`} data-m={`c:${p.id}`} data-home="conversa">
      <div className="linha-com">
        <button className="linha" aria-expanded={on} onClick={() => setOn(!on)}>
          <span className={`sinal-linha ${done ? 'ok' : ''}`}>
            <Icon n={done ? 'check' : status === 'expirada' ? 'relogio' : 'x'} size={14} />
          </span>
          <b>
            <span data-testid="decisao">{done ? p.done : status === 'recusada' ? 'Recusado' : decided?.line}</span>
            {done && ` em ${p.to.split(' · ')[0]}`}
          </b>
          <span>{done ? p.summary.split('\n')[0] : `${p.title} · ${p.to}`}</span>
          <Icon n="baixo" size={14} className="abre" />
        </button>
        {decided?.link && <OpenLink l={decided.link} />}
        {done && (
          <span className={`checked ${checked ? (checked.ok ? 'ok' : 'bad') : 'wait'}`} data-testid="conferencia">
            {checked ? checked.line : decided?.check ? 'conferindo…' : decided?.line.replace(/^✓ /, '')}
          </span>
        )}
      </div>
      <Fold on={on}>
        <div className="cartao-texto">
          <p className="dim">
            {p.title} · <span className="to">{p.to}</span>
          </p>
          <div className="exact">{paragraphs(p.text)}</div>
        </div>
      </Fold>
    </div>
  )
}
