// Configurações › Regras: como o leme trabalha num pedido. Cada regra diz se é a padrão ou a do
// operador, muda aqui ou pela conversa, e volta ao padrão. Quem guarda e confere é o núcleo
// (`rules.rs`): cada troca vai sozinha a ele, e a tela mostra a lista que ele devolve.
import { useEffect, useRef, useState } from 'react'
import type { Rule } from './protocol/Rule'
import type { RuleChange } from './protocol/RuleChange'

const MODELS: [string, string][] = [
  ['opus', 'Opus'],
  ['sonnet', 'Sonnet'],
  ['haiku', 'Haiku'],
]

const EFFORTS: [string, string][] = [
  ['low', 'Esforço baixo'],
  ['medium', 'Esforço médio'],
  ['high', 'Esforço alto'],
  ['xhigh', 'Esforço muito alto'],
  ['max', 'Esforço máximo'],
]

/** O mesmo limite do núcleo (`rules::TEXT_MAX`). */
const MAX = 600

type Change = (c: RuleChange) => void

export default function Rules({ rules, change }: { rules: Rule[]; change: Change }) {
  const [adding, setAdding] = useState(false)
  const kinds = rules.filter((r) => r.model !== null)
  const own = rules.filter((r) => r.standard === null)
  // O campo da regra nova só fecha quando ela chega à lista: a que o núcleo recusa continua escrita.
  useEffect(() => setAdding(false), [own.length])
  return (
    <>
      <p className="r-intro">Dizem como o leme faz os trabalhos que abre. Mude aqui, ou diga na conversa («a partir de agora…») e confirme o cartão.</p>
      {rules
        .filter((r) => r.model === null && r.standard !== null)
        .map((r) => (
          <TextRule key={r.id} r={r} change={change} />
        ))}
      <h3 className="r-group">Modelo por tipo de trabalho</h3>
      <p className="r-intro">Todo trabalho começa com o modelo e o esforço do tipo dele, e nunca com os que a conta tiver por padrão.</p>
      {kinds.map((r) => (
        <div className="setting" key={r.id} data-testid={`regra-${r.id}`}>
          <div className="s-info">
            <b>
              {r.name} <Whose r={r} />
            </b>
            <p>{r.text}</p>
            {r.mine && <Back r={r} change={change} label={`Voltar ao padrão (${r.standard})`} />}
          </div>
          <div className="s-ctl">
            <Pick label={`Modelo de ${r.name}`} value={r.model!} list={MODELS} pick={(model) => change({ id: r.id, model })} />
            <Pick label={`Esforço de ${r.name}`} value={r.effort!} list={EFFORTS} pick={(effort) => change({ id: r.id, effort })} />
          </div>
        </div>
      ))}
      <h3 className="r-group">Suas regras</h3>
      <p className="r-intro">Vão em todo trabalho, e também nas análises e nas pesquisas no código. A pesquisa na web não as recebe.</p>
      {own.map((r) => (
        <div className="setting wide" key={r.id} data-testid={`regra-${r.id}`}>
          <Words r={r} change={change} label="Regra sua" />
          <div className="r-head">
            <Back r={r} change={change} label="Tirar esta regra" />
            <Switch r={r} change={change} label="Ligar esta regra" />
          </div>
        </div>
      ))}
      <div className="setting wide">
        {adding ? (
          <Text
            label="Regra nova"
            text=""
            focus
            save={(text) => (text ? change({ id: '', text }) : setAdding(false))}
          />
        ) : (
          <button className="r-add" onClick={() => setAdding(true)}>
            Acrescentar uma regra
          </button>
        )}
      </div>
    </>
  )
}

function TextRule({ r, change }: { r: Rule; change: Change }) {
  return (
    <div className="setting wide" data-testid={`regra-${r.id}`}>
      <div className="r-head">
        <b>
          {r.name} <Whose r={r} />
        </b>
        <Switch r={r} change={change} label={r.name} />
      </div>
      <Words r={r} change={change} label={`Texto de ${r.name}`} />
      {r.note && <p className="r-note">{r.note}</p>}
      {r.text !== r.standard && <Back r={r} change={change} label="Voltar ao padrão" />}
    </div>
  )
}

function Switch({ r, change, label }: { r: Rule; change: Change; label: string }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={r.on} onChange={() => change({ id: r.id, on: !r.on })} />
}

/** O texto da regra. Desligada, ela o mostra sem editar: é o que volta ao ligar. Apagá-lo todo desliga, e
 * o texto não se perde. */
function Words({ r, change, label }: { r: Rule; change: Change; label: string }) {
  if (!r.on)
    return (
      <p className="r-note">
        <b>Desligada.</b> {r.text}
      </p>
    )
  return <Text key={r.text} label={label} text={r.text} from={r} save={(text) => change(text ? { id: r.id, text } : { id: r.id, on: false })} />
}

function Whose({ r }: { r: Rule }) {
  return <small className={r.mine ? 'r-whose own' : 'r-whose'}>{r.mine ? 'sua' : 'padrão'}</small>
}

function Back({ r, change, label }: { r: Rule; change: Change; label: string }) {
  return (
    <button className="r-back" onClick={() => change({ id: r.id })}>
      {label}
    </button>
  )
}

/** O texto de uma regra, que cresce com o que se escreve: vai ao núcleo quando se sai do campo ou com
 * Enter. Um texto igual não vai. O que o núcleo recusa volta ao que vale: ele devolve a lista de novo, e
 * a regra (`from`) é outro objeto com o mesmo texto. */
function Text({ label, text, save, focus, from }: { label: string; text: string; save: (t: string) => void; focus?: boolean; from?: Rule }) {
  const [draft, setDraft] = useState(text)
  const box = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    if (from && document.activeElement !== box.current) setDraft(text)
  }, [from])
  return (
    <textarea
      ref={box}
      className="r-text"
      aria-label={label}
      value={draft}
      maxLength={MAX}
      rows={1}
      autoFocus={focus}
      onChange={(e) => setDraft(e.target.value)}
      onKeyDown={(e) => {
        if (e.key !== 'Enter') return
        e.preventDefault()
        e.currentTarget.blur()
      }}
      onBlur={() => (focus || draft.trim() !== text) && save(draft.trim())}
    />
  )
}

function Pick({ label, value, list, pick }: { label: string; value: string; list: [string, string][]; pick: (v: string) => void }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => pick(e.target.value)}>
      {(list.some(([v]) => v === value) ? list : [...list, [value, value] as [string, string]]).map(([v, n]) => (
        <option key={v} value={v}>
          {n}
        </option>
      ))}
    </select>
  )
}
