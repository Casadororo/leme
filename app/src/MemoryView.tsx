// A tela «Memória», no desenho das configurações: as seções à esquerda (as frentes com o cartão, os
// fatos com o selo, as entidades e, aberta pelo «lembrou N», o que pesou numa resposta) e uma busca
// no topo. Quem lista, busca, confere e grava é o núcleo (`memory.rs`): a tela pede e mostra o que
// ele devolve. Abre pelo ícone do topo ou Ctrl+M e fecha com Esc.
import { useEffect, useRef, useState } from 'react'
import { Icon } from './icons'
import { useBackdrop } from './SettingsView'
import { render } from './markdown'
import type { Excerpt } from './protocol/Excerpt'
import type { FactRow } from './protocol/FactRow'
import type { FrontCard } from './protocol/FrontCard'
import type { Memo } from './protocol/Memo'
import type { Memory } from './protocol/Memory'
import './memory.css'

const SECTIONS = ['Frentes', 'Fatos', 'Entidades'] as const
const TURN = 'Desta resposta'
type Section = (typeof SECTIONS)[number] | typeof TURN

type Props = {
  m: Memory | null
  /** As lembranças da resposta cujo «lembrou N» abriu a tela; sem elas, a tela abre nas frentes. */
  refs: Memo[] | null
  ask: (query: string, refs?: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  card: (ws: string, text: string, base: string) => void
  close: () => void
}

type Mark = (id: string, dirty: boolean) => void

export default function MemoryView({ m, refs, ask, invalid, card, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [at, setAt] = useState<Section>(refs ? TURN : 'Frentes')
  const [query, setQuery] = useState('')
  // Os cartões abertos para edição e ainda sem salvar: fechar a tela não os perde calado.
  const unsaved = useRef(new Set<string>())
  const [held, setHeld] = useState(false)
  // Fecha pelo diálogo (que devolve o foco a quem o abriu) e pelo estado do app, que não espera o
  // evento `close`: um Ctrl+M logo depois ainda acharia a tela aberta.
  const leave = () => {
    if (unsaved.current.size > 0) return setHeld(true)
    dialog.current?.close()
    close()
  }
  const mark = (id: string, dirty: boolean) => {
    if (dirty) unsaved.current.add(id)
    else unsaved.current.delete(id)
    if (unsaved.current.size === 0) setHeld(false)
  }
  const backdrop = useBackdrop(leave)
  useEffect(() => {
    dialog.current?.showModal()
  }, [])
  // A busca vai ao núcleo um pouco depois de parar de digitar.
  const typed = useRef<ReturnType<typeof setTimeout>>(undefined)
  const search = (q: string) => {
    if (unsaved.current.size > 0) return setHeld(true)
    setQuery(q)
    clearTimeout(typed.current)
    typed.current = setTimeout(() => ask(q), 250)
  }
  const go = (s: Section) => {
    if (unsaved.current.size > 0) return setHeld(true)
    setAt(s)
    setQuery('')
    ask('', s === TURN ? (refs ?? undefined) : undefined)
  }
  const searching = query.trim() !== ''
  // A lista que chegou é a que esta seção pediu? Até a nova chegar, a tela espera.
  const ready = m !== null && m.turn === (at === TURN && !searching) && m.query === query.trim()
  const title = searching ? `Busca: «${query.trim()}»` : at
  return (
    // O Esc e o X fecham pelo estado do app, e não pelo diálogo: fechado só no navegador, um Ctrl+M
    // logo depois ainda acharia a tela aberta.
    <dialog
      ref={dialog}
      className="settings memory"
      aria-label="Memória"
      data-testid="memoria"
      onCancel={(e) => (e.preventDefault(), leave())}
      // O Esc segura o `cancel` uma vez só por gesto: no segundo, o Chrome fecha mesmo. Se há cartão por
      // salvar, a tela reabre.
      onClose={() => (unsaved.current.size > 0 ? (dialog.current?.showModal(), setHeld(true)) : close())}
      {...backdrop}
    >
      <nav>
        <p className="s-title">Memória</p>
        <input
          type="search"
          className="m-search"
          aria-label="Buscar na memória"
          placeholder="Buscar: texto, pr:215, tabela:…"
          value={query}
          onChange={(e) => search(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && (clearTimeout(typed.current), ask(query))}
        />
        {refs && (
          <button aria-current={at === TURN && !searching ? 'page' : undefined} onClick={() => go(TURN)}>
            {TURN}
          </button>
        )}
        {SECTIONS.map((x) => (
          <button key={x} aria-current={x === at && !searching ? 'page' : undefined} onClick={() => go(x)}>
            {x}
          </button>
        ))}
      </nav>
      <section className="s-body" data-testid={`memoria-${searching ? 'busca' : at}`}>
        <header>
          <h2>{title}</h2>
          <button className="ghost s-close" aria-label="Fechar" onClick={leave}>
            <Icon n="x" size={16} />
          </button>
        </header>
        {held && (
          <p className="m-note held" role="status">
            Há um cartão editado sem salvar. Salve ou cancele a edição antes de fechar.
          </p>
        )}
        {m?.note && (
          <p className="m-note" role="status">
            {m.note}
          </p>
        )}
        {!ready ? (
          <p className="m-empty">…</p>
        ) : searching ? (
          <Found m={m} invalid={invalid} card={card} pick={search} mark={mark} />
        ) : at === TURN ? (
          <>
            <p className="m-lead">O que a memória trouxe para esta resposta. O que não vale mais sai das próximas, e fica no histórico.</p>
            <Facts list={m.facts} invalid={invalid} />
            <Excerpts list={m.excerpts} invalid={invalid} />
            {m.facts.length + m.excerpts.length === 0 && <p className="m-empty">Nada desta resposta está mais na memória.</p>}
          </>
        ) : at === 'Frentes' ? (
          <Fronts list={m.fronts} note={m.note} card={card} mark={mark} />
        ) : at === 'Fatos' ? (
          <>
            <Count shown={m.facts.length} total={m.facts_total} what="fatos" />
            <Facts list={m.facts} invalid={invalid} />
            {m.facts.length === 0 && <p className="m-empty">Nenhum fato ainda: eles nascem dos merges e do que você confirma.</p>}
          </>
        ) : (
          <>
            <Count shown={m.entities.length} total={m.entities_total} what="entidades" />
            <Entities m={m} pick={search} />
          </>
        )}
      </section>
    </dialog>
  )
}

/** «mostrando 50 de 91», quando a lista bateu no teto. */
function Count({ shown, total, what }: { shown: number; total: number; what: string }) {
  if (total <= shown) return null
  return (
    <p className="m-lead">
      Mostrando {shown} de {total} {what}: busque para achar os outros.
    </p>
  )
}

/** O resultado da busca: os fatos, os trechos, as entidades e as frentes que casam. */
function Found({ m, invalid, card, pick, mark }: { m: Memory; invalid: Props['invalid']; card: Props['card']; pick: (q: string) => void; mark: Mark }) {
  const none = m.facts.length + m.excerpts.length + m.entities.length + m.fronts.length === 0
  if (none) return <p className="m-empty">Nada na memória com isso.</p>
  return (
    <>
      {m.facts.length > 0 && <h3>Fatos</h3>}
      <Count shown={m.facts.length} total={m.facts_total} what="fatos" />
      <Facts list={m.facts} invalid={invalid} />
      {m.excerpts.length > 0 && <h3>Trechos</h3>}
      <Excerpts list={m.excerpts} invalid={invalid} />
      {m.entities.length > 0 && <h3>Entidades</h3>}
      <Entities m={m} pick={pick} />
      {m.fronts.length > 0 && <h3>Frentes</h3>}
      <Fronts list={m.fronts} note={m.note} card={card} mark={mark} />
    </>
  )
}

/** O selo da conferência: verde quando confere, âmbar quando o arquivo mudou; sem selo, a fonte não
 * se confere (ou ainda não foi). */
function Seal({ f }: { f: FactRow }) {
  if (!f.seal) return <span className="seal none">sem selo</span>
  return (
    <span className={`seal ${f.seal.includes('⚠') ? 'warn' : 'ok'}`} title={f.checked ? `conferido em ${f.checked}` : undefined}>
      {f.seal}
    </span>
  )
}

function Facts({ list, invalid }: { list: FactRow[]; invalid: Props['invalid'] }) {
  if (list.length === 0) return null
  return (
    <ul className="m-list">
      {list.map((f) => {
        const memo = { kind: 'fato', id: String(f.id) }
        return (
          <li key={f.id} className={`m-item ${f.gone ? 'gone' : ''}`} data-testid={`fato-${f.id}`}>
            <p className="m-text">{f.text}</p>
            <p className="m-meta">
              <span>{f.kind}</span>
              <span>{f.date}</span>
              <span>{f.origin}</span>
              {f.source &&
                (f.link ? (
                  <a href={f.link} target="_blank" rel="noreferrer" className="m-src">
                    {f.source}
                  </a>
                ) : (
                  <span className="m-src">{f.source}</span>
                ))}
            </p>
            <div className="m-state">
              {f.gone ? <span className="m-gone">não vale mais desde {f.gone}</span> : <Seal f={f} />}
              {!f.gone ? (
                <button className="ghost m-act" onClick={() => invalid(memo, false)}>
                  Não vale mais
                </button>
              ) : (
                f.back && (
                  <button className="ghost m-act" onClick={() => invalid(memo, true)}>
                    Vale de novo
                  </button>
                )
              )}
            </div>
          </li>
        )
      })}
    </ul>
  )
}

function Excerpts({ list, invalid }: { list: Excerpt[]; invalid: Props['invalid'] }) {
  if (list.length === 0) return null
  return (
    <ul className="m-list">
      {list.map((e) => {
        const memo = { kind: 'trecho', id: e.id }
        return (
          <li key={e.id} className={`m-item excerpt ${e.gone ? 'gone' : ''}`} data-testid={`trecho-${e.id}`}>
            <p className="m-text">{e.text}</p>
            <p className="m-meta">
              <span>trecho</span>
              <span>{e.date}</span>
              <span>{e.origin}</span>
              {e.repo && <span className="m-src">{e.repo}</span>}
            </p>
            <div className="m-state">
              {e.gone && <span className="m-gone">não vale mais desde {e.gone}</span>}
              <button className="ghost m-act" onClick={() => invalid(memo, !!e.gone)}>
                {e.gone ? 'Vale de novo' : 'Não vale mais'}
              </button>
            </div>
          </li>
        )
      })}
    </ul>
  )
}

/** As entidades: a chave, quantas vezes apareceu, quando por último e quantos fatos tem; o clique
 * busca por ela. */
function Entities({ m, pick }: { m: Memory; pick: (q: string) => void }) {
  if (m.entities.length === 0) return null
  return (
    <ul className="m-list m-ents">
      {m.entities.map((e) => (
        <li key={e.id}>
          <button className="m-ent" onClick={() => pick(e.id)}>
            <code>{e.id}</code>
            <span>
              {e.uses} {e.uses === 1 ? 'menção' : 'menções'} · última {e.last}
              {e.facts > 0 && ` · ${e.facts} ${e.facts === 1 ? 'fato' : 'fatos'}`}
            </span>
          </button>
        </li>
      ))}
    </ul>
  )
}

function Fronts({ list, note, card, mark }: { list: FrontCard[]; note: string | null; card: Props['card']; mark: Mark }) {
  return (
    <ul className="m-list">
      {list.map((f) => (
        <Front key={f.id} f={f} note={note} card={card} mark={mark} />
      ))}
    </ul>
  )
}

/** Uma frente: o nome, o estado e o cartão, que abre para ler e se edita ali. O cartão que mudou fora
 * da tela no meio da edição não se perde: o núcleo recusa e avisa, o texto fica na caixa, e salvar de
 * novo grava por cima da versão nova. */
function Front({ f, note, card, mark }: { f: FrontCard; note: string | null; card: Props['card']; mark: Mark }) {
  const [draft, setDraft] = useState<string | null>(null)
  const [base, setBase] = useState(f.card)
  const [open, setOpen] = useState(false)
  // O cartão que voltou igual ao texto da caixa foi gravado; com o aviso, a caixa fica, e o próximo
  // «Salvar» parte da versão de agora.
  useEffect(() => {
    if (draft === null) return
    if (f.card === draft) setDraft(null)
    else if (note) setBase(f.card)
  }, [f.card, note])
  // Sem salvar: o texto da caixa difere do que se abriu. Ao sair da tela (ou da seção), deixa de contar.
  useEffect(() => {
    mark(f.id, draft !== null && draft !== base)
    return () => mark(f.id, false)
  }, [draft, base])
  const edit = () => {
    setBase(f.card)
    setDraft(f.card)
    setOpen(true)
  }
  return (
    <li className="m-item m-front" data-testid={`frente-${f.id}`}>
      <details open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>
          <b>{f.name}</b>
          <span className="m-meta">
            <span>{f.state}</span>
            <span>{f.ago}</span>
          </span>
        </summary>
        {draft === null ? (
          <>
            {f.card.trim() ? <div className="m-card md" dangerouslySetInnerHTML={{ __html: render(f.card) }} /> : <p className="m-empty">Sem cartão ainda.</p>}
            <button className="ghost m-act" onClick={edit}>
              <Icon n="editar" size={13} /> Editar o cartão
            </button>
          </>
        ) : (
          <div className="m-edit">
            <textarea aria-label={`Cartão de ${f.name}`} value={draft} onChange={(e) => setDraft(e.target.value)} rows={14} spellCheck />
            <div className="m-edit-bar">
              <button className="ghost" onClick={() => setDraft(null)}>
                Cancelar
              </button>
              <button className="primary" disabled={draft === base} onClick={() => card(f.id, draft, base)}>
                Salvar
              </button>
            </div>
          </div>
        )}
      </details>
    </li>
  )
}
