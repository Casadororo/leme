// O painel da memória: a busca em cima, o que pesou numa resposta (aberto pelo «lembrou N»), o que mais o leme sabe e,
// fechadas, as frentes com o cartão delas e as entidades. Quem lista, busca, confere e grava é o núcleo (`memory.rs`):
// o painel pede e mostra o que ele devolve.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import type { Known } from './chat'
import { Icon } from './icons'
import { render } from './markdown'
import Panel from './Panel'
import type { EntityRow } from './protocol/EntityRow'
import type { Excerpt } from './protocol/Excerpt'
import type { FactRow } from './protocol/FactRow'
import type { FrontCard } from './protocol/FrontCard'
import type { Memo } from './protocol/Memo'
import type { Memory } from './protocol/Memory'
import './memory.css'

type Props = {
  known: Known
  /** As lembranças da resposta cujo «lembrou N» abriu o painel. */
  refs: Memo[] | null
  ask: (query: string, refs?: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  card: (ws: string, text: string, base: string) => void
  close: () => void
  /** Quem fecha o painel por fora (Esc, Ctrl+M) pergunta aqui antes: com um cartão editado sem salvar, ele fica e diz por quê. */
  held: RefObject<(() => boolean) | null>
}

type Mark = (id: string, dirty: boolean) => void

/** A data solta num texto, como no resto do app: dia/mês/ano. A de dentro de um nome ou de um endereço fica como é. */
const dated = (s: string) => s.replace(/(?<=^|[\s("“«–—])((?:19|20)\d\d)-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])(?![\w/-]|[.:?&=]\w)/g, '$3/$2/$1')

/** O texto de uma lembrança: o código com cara de código, sem as crases, e as datas do jeito de sempre. */
const said = (s: string) => s.split(/`([^`]+)`/).map((x, i) => (i % 2 ? <code key={i}>{x}</code> : dated(x.replaceAll('`', ''))))

export default function MemoryView({ known, refs, ask, invalid, card, close, held }: Props) {
  const [query, setQuery] = useState('')
  const unsaved = useRef(new Set<string>())
  const [warn, setWarn] = useState(false)
  const { last: m, all, turn } = known
  const holds = () => {
    if (unsaved.current.size === 0) return false
    setWarn(true)
    return true
  }
  useEffect(() => {
    held.current = holds
    return () => {
      held.current = null
    }
  }, [])
  const mark = (id: string, dirty: boolean) => {
    if (dirty) unsaved.current.add(id)
    else unsaved.current.delete(id)
    if (unsaved.current.size === 0) setWarn(false)
  }
  /** As duas listas de novo. A do turno por último: é ela que o núcleo atualiza quando os selos chegam. */
  const both = () => {
    ask('')
    if (refs) ask('', refs)
  }
  useEffect(both, [refs])
  // A busca vai ao núcleo um pouco depois de parar de digitar.
  const typed = useRef<ReturnType<typeof setTimeout>>(undefined)
  const go = (q: string) => (clearTimeout(typed.current), q.trim() ? ask(q) : both())
  const search = (q: string) => {
    if (holds()) return
    setQuery(q)
    clearTimeout(typed.current)
    typed.current = setTimeout(() => go(q), 250)
  }
  const pick = (q: string) => {
    if (holds()) return
    setQuery(q)
    go(q)
  }
  const searching = query.trim() !== ''
  const drop = (memo: Memo, back: boolean) => {
    invalid(memo, back)
    if (!searching && refs) both()
  }
  const found = searching && m && !m.turn && m.query === query.trim() ? m : null
  const weighed = refs ? turn : null
  const rest = all?.facts.filter((f) => !weighed?.facts.some((x) => x.id === f.id)) ?? []
  const note = m?.note ?? null
  return (
    <Panel
      title="Memória"
      testid="memoria"
      close={() => !holds() && close()}
      head={
        <input
          type="search"
          className="campo"
          aria-label="Buscar na memória"
          placeholder="Buscar: texto, pr:215, tabela:…"
          value={query}
          onChange={(e) => search(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && go(query)}
        />
      }
    >
      {warn && (
        <p className="nota aviso presa" role="status">
          Há um cartão editado sem salvar. Salve ou cancele a edição antes de sair.
        </p>
      )}
      {note && (
        <p className="nota aviso" role="status">
          {note}
        </p>
      )}
      {searching ? (
        !found ? (
          <p className="vazio">…</p>
        ) : (
          <Found m={found} drop={drop} card={card} pick={pick} mark={mark} />
        )
      ) : !all || (refs && !turn) ? (
        <p className="vazio">…</p>
      ) : (
        <>
          {weighed && (
            <>
              <h3>Pesou nesta resposta</h3>
              <Facts facts={weighed.facts} excerpts={weighed.excerpts} drop={drop} />
              {weighed.facts.length + weighed.excerpts.length === 0 && <p className="vazio">Nada desta resposta está mais na memória.</p>}
            </>
          )}
          <h3>{weighed ? 'Também sei' : 'O que eu sei'}</h3>
          <Facts facts={rest} excerpts={[]} drop={drop} />
          <Count shown={all.facts.length} total={all.facts_total} what="fatos" />
          {all.facts.length === 0 && <p className="vazio">Nenhum fato ainda: eles nascem dos merges e do que você confirma.</p>}
          <Group name="Frentes" n={all.fronts.length}>
            <Fronts list={all.fronts} note={note} card={card} mark={mark} />
          </Group>
          <Group name="Entidades" n={all.entities_total}>
            <Entities list={all.entities} pick={pick} />
            <Count shown={all.entities.length} total={all.entities_total} what="entidades" />
          </Group>
        </>
      )}
    </Panel>
  )
}

/** Uma lista fechada, com quantas coisas ela tem. */
function Group({ name, n, children }: { name: string; n: number; children: ReactNode }) {
  if (n === 0) return null
  return (
    <details className="grupo">
      <summary>
        <h3>
          {name} <span>{n}</span>
        </h3>
        <Icon n="baixo" size={13} />
      </summary>
      {children}
    </details>
  )
}

/** «mostrando 50 de 91», quando a lista bateu no teto. */
const Count = ({ shown, total, what }: { shown: number; total: number; what: string }) =>
  total > shown ? (
    <p className="vazio">
      Mostrando {shown} de {total} {what}: busque para achar os outros.
    </p>
  ) : null

/** O resultado da busca: os fatos, os trechos, as entidades e as frentes que casam. */
function Found({ m, drop, card, pick, mark }: { m: Memory; drop: Props['invalid']; card: Props['card']; pick: (q: string) => void; mark: Mark }) {
  if (m.facts.length + m.excerpts.length + m.entities.length + m.fronts.length === 0) return <p className="vazio">Nada na memória com isso.</p>
  return (
    <>
      {m.facts.length > 0 && <h3>Fatos</h3>}
      <Facts facts={m.facts} excerpts={[]} drop={drop} />
      <Count shown={m.facts.length} total={m.facts_total} what="fatos" />
      {m.excerpts.length > 0 && <h3>Trechos de conversa</h3>}
      <Facts facts={[]} excerpts={m.excerpts} drop={drop} />
      {m.entities.length > 0 && <h3>Entidades</h3>}
      <Entities list={m.entities} pick={pick} />
      {m.fronts.length > 0 && <h3>Frentes</h3>}
      <Fronts list={m.fronts} note={m.note} card={card} mark={mark} />
    </>
  )
}

/** Os fatos e os trechos, um embaixo do outro: o texto, de onde veio e o botão que o tira ou o traz de volta. O que não
 * vale mais fica na lista, riscado. */
function Facts({ facts, excerpts, drop }: { facts: FactRow[]; excerpts: Excerpt[]; drop: Props['invalid'] }) {
  if (facts.length + excerpts.length === 0) return null
  const act = (memo: Memo, gone: boolean) => (
    <button className="ghost" onClick={() => drop(memo, gone)}>
      {gone ? 'Voltar a valer' : 'Não vale mais'}
    </button>
  )
  return (
    <ul className="fatos">
      {facts.map((f) => (
        <li key={f.id} className={f.gone ? 'fora' : ''} data-testid={`fato-${f.id}`}>
          <span className="fato">{said(f.text)}</span>
          <span className="dim">
            {f.gone ? (
              `não vale mais desde ${f.gone}`
            ) : (
              <>
                {f.origin}, {f.date}
                {f.seal && (
                  <span className={f.seal.includes('⚠') ? 'velho' : 'ok'} title={f.checked ? `conferido em ${dated(f.checked)}` : undefined}>
                    {dated(f.seal)}
                  </span>
                )}
              </>
            )}
            {f.source &&
              (f.link ? (
                <a href={f.link} target="_blank" rel="noreferrer">
                  {f.source}
                </a>
              ) : (
                <span className="fonte" title={f.source}>
                  {f.source}
                </span>
              ))}
          </span>
          {(!f.gone || f.back) && act({ kind: 'fato', id: String(f.id) }, !!f.gone)}
        </li>
      ))}
      {excerpts.map((e) => (
        <li key={e.id} className={e.gone ? 'fora' : ''} data-testid={`trecho-${e.id}`}>
          <span className="fato">{said(e.text)}</span>
          <span className="dim">{e.gone ? `não vale mais desde ${e.gone}` : [`${e.origin}, ${e.date}`, e.repo].filter(Boolean).join(' · ')}</span>
          {act({ kind: 'trecho', id: e.id }, !!e.gone)}
        </li>
      ))}
    </ul>
  )
}

/** As entidades: a chave, quantas vezes apareceu e quando por último; o clique busca por ela. */
const Entities = ({ list, pick }: { list: EntityRow[]; pick: (q: string) => void }) => (
  <ul className="entidades">
    {list.map((e) => (
      <li key={e.id}>
        <button className="ghost" onClick={() => pick(e.id)}>
          <code>{e.id}</code>
          <span>
            {e.uses} {e.uses === 1 ? 'menção' : 'menções'} · {e.last}
            {e.facts > 0 && ` · ${e.facts} ${e.facts === 1 ? 'fato' : 'fatos'}`}
          </span>
        </button>
      </li>
    ))}
  </ul>
)

const Fronts = ({ list, note, card, mark }: { list: FrontCard[]; note: string | null; card: Props['card']; mark: Mark }) => (
  <ul className="frentes">
    {list.map((f) => (
      <Front key={f.id} f={f} note={note} card={card} mark={mark} />
    ))}
  </ul>
)

/** Uma frente: o nome, o estado e o cartão, que abre para ler e se edita ali. O cartão que mudou fora da tela no meio da
 * edição não se perde: o núcleo recusa e avisa, o texto fica na caixa, e salvar de novo grava por cima da versão nova. */
function Front({ f, note, card, mark }: { f: FrontCard; note: string | null; card: Props['card']; mark: Mark }) {
  const [draft, setDraft] = useState<string | null>(null)
  const [base, setBase] = useState(f.card)
  const [open, setOpen] = useState(false)
  // O cartão que voltou igual ao texto da caixa foi gravado; com o aviso, a caixa fica, e o próximo «Salvar» parte da
  // versão de agora.
  useEffect(() => {
    if (draft === null) return
    if (f.card === draft) setDraft(null)
    else if (note) setBase(f.card)
  }, [f.card, note])
  // Sem salvar: o texto da caixa difere do que se abriu. Ao sair do painel, deixa de contar.
  useEffect(() => {
    mark(f.id, draft !== null && draft !== base)
    return () => mark(f.id, false)
  }, [draft, base])
  return (
    <li data-testid={`frente-${f.id}`}>
      <details open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>
          <b>{f.name}</b>
          <span className="dim">
            {f.state} · {f.ago}
          </span>
        </summary>
        {draft === null ? (
          <>
            {f.card.trim() ? <div className="cartao-frente md" dangerouslySetInnerHTML={{ __html: render(f.card, dated) }} /> : <p className="vazio">Sem cartão ainda.</p>}
            <button
              className="ghost"
              onClick={() => {
                setBase(f.card)
                setDraft(f.card)
              }}
            >
              <Icon n="editar" size={13} />
              Editar o cartão
            </button>
          </>
        ) : (
          <div className="edita">
            <textarea aria-label={`Cartão de ${f.name}`} value={draft} onChange={(e) => setDraft(e.target.value)} rows={14} spellCheck autoFocus />
            <div className="acoes">
              <button className="primary" disabled={draft === base} onClick={() => card(f.id, draft, base)}>
                Salvar
              </button>
              <button className="ghost" onClick={() => setDraft(null)}>
                Cancelar
              </button>
            </div>
          </div>
        )}
      </details>
    </li>
  )
}
