// O cartão de uma ação que o leme prepara (um card, uma mensagem, um merge, um trabalho). Um componente só: ele não
// pergunta o tipo da ação. O que muda vem do núcleo no protocolo: o verbo («Criar»), o verbo em andamento («Criando…»),
// o feito («Criado»), o que se pode trocar e o link do que a ação criou. O texto exato está sempre à vista: um comprido
// demais rola dentro do cartão, que diz que ele continua; decidido, vira uma linha.
import { Fragment, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { Boards } from './Boards'
import { headed, type Card, type Proposal } from './chat'
import { Icon, KIND_ICON } from './icons'
import { Fold } from './Mark'
import { message, notes } from './markdown'
import { OpenLink } from './pieces'
import { Moves } from './Mover'
import { Thumb } from './pictures'
import type { Choice } from './protocol/Choice'

type Decide = (id: number, choice: Choice, text?: string) => void

/** Quanto o «Enviado» fica no botão antes de o cartão virar uma linha. */
const SETTLE = 1300

/** Até que altura o texto do cartão aparece inteiro. */
const TALL = 320

/** `keys`: as teclas da caixa vazia decidem este cartão (`nextCard`); com vários esperando, os outros não
 * as mostram. `age`: de quando ele é, se não é de agora. */
export function ActionCard({ c, decide, keys, age }: { c: Card; decide: Decide; keys: boolean; age: string | null }) {
  const { p, decided, run, tap } = c
  const [open, setOpen] = useState(p.open)
  const [draft, setDraft] = useState<string | null>(null)
  // A lista do que o núcleo diz que se pode trocar (o quadro de um card).
  const [pick, setPick] = useState(false)
  // T3: o nome do alvo digitado; o botão só liga quando ele bate (o núcleo confere de novo).
  const [typed, setTyped] = useState('')
  const named = !p.confirm || typed.trim() === p.confirm
  const waiting = decided === null && run === null && tap === null
  // O botão apertado, na hora: ele mostra o andamento sem esperar o núcleo.
  const busy = tap === 'retry' || (decided === null && (run !== null || tap === 'approve'))
  const refused = decided === null && tap === 'refuse'
  const status = refused ? 'recusada' : busy ? 'rodando' : (decided?.status ?? 'pendente')
  const done = status === 'feita'
  const trouble = status === 'falhou' || status === 'incerta'
  const [settled, settle] = useState(done)
  const moves = useContext(Moves)
  useEffect(() => {
    if (!done || settled) return
    const t = setTimeout(() => (settle(true), moves()), SETTLE)
    return () => clearTimeout(t)
  }, [done, settled, moves])
  const text = useRef<HTMLQuoteElement>(null)
  const [long, setLong] = useState(false)
  const measure = useCallback(() => setLong((text.current?.scrollHeight ?? 0) > TALL + 1), [])
  useLayoutEffect(measure)
  // A ficha que abre e a janela que muda estreitam a conversa, e o texto cresce sem o cartão se redesenhar.
  const watch = useCallback(
    (el: HTMLQuoteElement) => {
      text.current = el
      const size = new ResizeObserver(measure)
      size.observe(el)
      return () => {
        size.disconnect()
        text.current = null
      }
    },
    [measure],
  )
  if ((done && settled) || (!waiting && !busy && !done && !trouble)) return <Line c={c} status={status} restore={() => decide(p.id, 'restore')} />

  const approve = () => named && decide(p.id, 'approve', p.confirm ? typed.trim() : undefined)
  // O nome de um card já é a primeira linha do texto dele.
  const titled = headed(p)
  const editing = waiting && draft !== null
  const expanded = waiting && (open || editing)
  // Por que o leme escolheu aquele quadro se lê antes de confirmar; o porquê do pedido, que foi do operador, em «ver tudo».
  const chose = !!p.swap && !!p.rationale
  const refuse = (
    <button className={p.once ? '' : 'ghost'} title={keys ? 'Recusar (x)' : undefined} onClick={() => decide(p.id, 'refuse')}>
      {p.once ? 'Não' : 'Recusar'}
    </button>
  )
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
      {pick && waiting && p.swap && !editing && <Boards boards={p.boards} swap={p.swap} choose={(b) => (b !== p.boards[0] && decide(p.id, 'board', b), setPick(false), moves())} />}
      {draft !== null && waiting ? (
        <textarea className="edita" aria-label="texto da proposta" data-edicao autoFocus value={draft} rows={2} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), setDraft(null))} />
      ) : p.kind === 'mexer' && !p.text ? null : (
        <blockquote ref={watch} className={`cartao-texto exact ${titled ? 'com-nome' : ''}`} data-testid="texto-do-cartao" style={expanded ? undefined : { maxHeight: TALL }}>
          <Text p={p} />
        </blockquote>
      )}
      {/* A foto que o operador mandou com o pedido: por ela ele vê que o leme entendeu de que tela se fala. */}
      {waiting && p.images.length > 0 && (
        <div className="fotos">
          {p.images.map((x, i) => (
            <Thumb key={x} id={x} n={i + 1} />
          ))}
        </div>
      )}
      {waiting && ((chose && !pick) || expanded) && (
        <div className="porques">
          {p.rationale && <p className="porque why">Por quê: {p.rationale}</p>}
          {expanded && p.tier !== 'T3' && <p className="porque tier">{p.tier_label}</p>}
          {expanded && p.alt && <p className="porque alt">Outra opção: {p.alt}</p>}
          {expanded && p.opens && <p className="porque opens">Depois: botão «Abrir no {p.opens}»</p>}
        </div>
      )}
      {p.checks.length > 0 && (
        <ul className="provas checks">
          {p.checks.map((x) => (
            <li key={x} className={p.bad.includes(x) ? 'bad' : ''}>
              {/* O tamanho da mudança é uma medida, e não algo que passou. */}
              {!/^\d+ arquivos?\b/.test(x) && <Icon n={p.bad.includes(x) ? 'alerta' : 'check'} size={13} />}
              {x}
            </li>
          ))}
        </ul>
      )}
      {expanded && p.scene && (
        <details className="ids">
          <summary>o que vai junto</summary>
          <p>{p.scene}</p>
        </details>
      )}
      {expanded && p.detail && (
        <details className="ids">
          <summary>detalhes</summary>
          <p>{p.detail}</p>
        </details>
      )}
      {waiting && p.warn && <p className="porque aviso warn">{p.warn}</p>}
      {waiting && p.contaminated && p.tier !== 'T1' && p.text && <p className="porque aviso">Este texto usa mensagens de outras pessoas. Confira antes de {p.verb.toLowerCase()}.</p>}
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
        {/* Cada grupo com a sua `key`: sem ela, «Guardar o texto» viraria «Só desta vez» com o foco nele, e o Enter seguinte
         * decidiria o cartão. */}
        {draft !== null && waiting ? (
          <Fragment key="edita">
            {/* O texto novo pede a confirmação de novo, no cartão já com ele. */}
            <button className="primary" disabled title="Guarde o texto antes">
              {p.verb}
            </button>
            <button onClick={() => (decide(p.id, 'edit', draft), setDraft(null))}>Guardar o texto</button>
            <button className="ghost" onClick={() => setDraft(null)}>
              Descartar
            </button>
          </Fragment>
        ) : waiting && p.needs_enter ? (
          <Fragment key="espera">
            <button className="primary" disabled={!named} onClick={approve}>
              {p.verb}
              {(p.confirm ? named : keys) && <kbd> Enter</kbd>}
            </button>
            {p.once && (
              <button title="Só para este trabalho: quando ele acabar, a pasta fecha de novo" onClick={() => decide(p.id, 'once')}>
                Só desta vez
              </button>
            )}
            {p.once && refuse}
            {p.swap && (
              <button aria-expanded={pick} title={keys ? `${p.swap.label} (${p.swap.key})` : undefined} onClick={() => (setPick(!pick), moves())}>
                {p.swap.label}
              </button>
            )}
            {p.editable && (
              <button data-key="e" title={keys ? 'Editar (e)' : undefined} onClick={() => (setOpen(true), setDraft(p.text))}>
                Editar
              </button>
            )}
            {!p.once && refuse}
            <button className="ghost" data-testid="ver-tudo" aria-expanded={expanded} onClick={() => (setOpen(!open), moves())}>
              {expanded ? 'Recolher' : 'Ver tudo'}
            </button>
            {!expanded && long && (
              <span className="porque" data-testid="o-que-esconde">
                {continues(p.hides)}
              </span>
            )}
            {c.edited && <span className="porque aviso">Texto trocado: confirme de novo.</span>}
          </Fragment>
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

/** O texto que vai sair. O do Slack e o das notas de uma versão aparecem formatados, como chegam lá; os outros, como
 * estão escritos. */
function Text({ p }: { p: Proposal }) {
  const html = useMemo(() => (p.sent ? message(p.sent) : p.kind === 'publicar' ? notes(p.text) : null), [p.sent, p.kind, p.text])
  return html ? <div className="md" dangerouslySetInnerHTML={{ __html: html }} /> : paragraphs(p.text)
}

/** O texto exato, com cada parágrafo no lugar dele: as linhas em branco continuam no texto (quem copia leva o que vai
 * sair), e o respiro entre os parágrafos é o da folha. */
const paragraphs = (text: string) => text.split(/(\n{2,})/).map((x, i) => (i % 2 ? x : <p key={i}>{x}</p>))

/** O que dizer de um texto que rola: que ele continua, e os links e as menções que ele tem, porque podem estar embaixo. */
const continues = (hides: string | null | undefined) => {
  const has = (hides ?? '').replace(/^(mais \d+ linhas?|o texto continua)(, )?/, '')
  return has ? `o texto continua e tem: ${has}` : 'o texto continua'
}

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
  const [first, ...rest] = c.decided!.line.split('\n')
  const failed = c.decided!.status === 'falhou'
  const said = failed ? first : first.charAt(0).toUpperCase() + first.slice(1)
  return (
    <>
      <p className="porque aviso" data-testid="decisao">
        {failed && 'Não deu certo: '}
        {said}
      </p>
      {rest.length > 0 && (
        <details className="ids tool-text">
          <summary>O que a ferramenta respondeu</summary>
          <pre data-testid="texto-da-ferramenta">{rest.join('\n')}</pre>
        </details>
      )}
    </>
  )
}

/** O que a linha diz do que foi feito: o quê e onde. Um tipo sem frase própria diz o feito e o começo do texto. */
function told(p: Proposal): [string, string] {
  const place = p.to.split(' · ')[0]
  switch (p.kind) {
    case 'envio':
      return [`${p.done} em ${place}`, p.text.replace(/\*/g, '')]
    case 'card':
      return [p.done, p.to]
    case 'trabalho':
    case 'liberar':
      // O destino de um trabalho é «nome · pasta»; o de uma melhoria do leme, só o nome.
      return p.scene ? [p.done, p.to] : ['Trabalho começou', `em ${p.to.split(' · ').at(-1)}`]
    case 'merge':
      return [place, 'entrou']
    case 'mexer':
      return [p.done, '']
    case 'publicar':
      return [p.done, `versão ${place}`]
    default:
      return [p.done, p.summary.split('\n')[0]]
  }
}

/** O cartão decidido: o feito, com o link do que ele criou e a conferência que chega atrás, ou a linha do que não foi
 * adiante. O clique mostra o texto que saiu. */
function Line({ c, status, restore }: { c: Card; status: string; restore: () => void }) {
  const { p, decided, checked } = c
  const [on, setOn] = useState(false)
  const moves = useContext(Moves)
  const done = status === 'feita'
  const [what, where] = done ? told(p) : [p.title, status === 'recusada' ? 'recusado' : (decided?.line ?? '')]
  return (
    <div className={`cartao-linha proposal ${status}`} data-testid={`proposta-${p.id}`} data-m={`c:${p.id}`} data-home="conversa">
      <div className="linha-com">
        <button className={`linha ${done && p.kind === 'envio' ? 'de-envio' : ''}`} data-testid="decisao" aria-expanded={on} onClick={() => (setOn(!on), moves())}>
          <span className={`sinal-linha ${done ? 'ok' : ''}`}>
            <Icon n={done ? 'check' : status === 'expirada' ? 'relogio' : 'x'} size={14} />
          </span>
          <b>{what}</b>
          <span>{where}</span>
          {done && p.kind !== 'mexer' && (
            <em className={`checked ${checked ? (checked.ok ? 'ok' : 'bad') : 'wait'}`} data-testid="conferencia">
              {checked ? checked.line : decided?.check ? 'conferindo…' : decided?.line.replace(/^✓ /, '')}
            </em>
          )}
          <Icon n="baixo" size={14} className="abre" />
        </button>
        {decided?.link && <OpenLink l={decided.link} />}
        {status === 'tirada' && (
          <button className="ghost" onClick={restore}>
            trazer de volta
          </button>
        )}
      </div>
      <Fold on={on}>
        <div className="cartao-texto">
          <p className="dim">
            {p.title} · <span className="to">{p.to}</span>
          </p>
          <div className="exact">
            <Text p={p} />
          </div>
        </div>
      </Fold>
    </div>
  )
}
