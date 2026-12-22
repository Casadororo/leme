// As peças do trabalho que a conversa, o painel e a conversa de uma tarefa mostram: os passos, as
// fontes, os arquivos, os PRs, o bloco vivo, o lote, a pergunta e os avisos juntos. Tudo vem pronto
// do núcleo (o estado, o plano, as fontes); aqui só se decide quanto cabe na tela (o volume) e o
// resto fica no «abrir».
import { useEffect, useRef, useState } from 'react'
import type { Event } from './chat'
import { Icon, KIND_ICON, SRC_ICON } from './icons'
import { render } from './markdown'
import type { Changed } from './protocol/Changed'
import type { Pr } from './protocol/Pr'
import type { Source } from './protocol/Source'
import type { Step } from './protocol/Step'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'

/** A ordem dos estados, a mesma do núcleo (`tasks::STATES`): o que pede o operador primeiro. */
export const ORDER = ['precisa de você', 'pronto', 'sem conclusão', 'rodando', 'falhou', 'parado']
export const ASKS = 'precisa de você'
const ENDED = ['pronto', 'sem conclusão', 'falhou', 'parado']
export const ended = (t: Task) => ENDED.includes(t.state)
export const rank = (t: Task) => ORDER.indexOf(t.state)

/** A classe de um estado, sem acento e sem espaço (`precisa de você` → `precisa-de-voce`). */
export const css = (state: string) =>
  state
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .replace(/ /g, '-')
    .toLowerCase()

const NAMES: Record<string, [string, string]> = {
  trabalho: ['trabalho', 'trabalhos'],
  pesquisa: ['pesquisa', 'pesquisas'],
  card: ['card', 'cards'],
  mensagem: ['mensagem', 'mensagens'],
  merge: ['merge', 'merges'],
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
function tally<T>(xs: T[], key: (x: T) => string): [string, number][] {
  const m = new Map<string, number>()
  for (const x of xs) m.set(key(x), (m.get(key(x)) ?? 0) + 1)
  return [...m]
}

/** Uma animação só roda à vista: fora dela (rolou para longe, outra tarefa aberta) o elemento ganha
 * `data-off` e o CSS a pausa. Um observador só para a tela inteira. */
const sight =
  typeof IntersectionObserver === 'undefined'
    ? null
    : new IntersectionObserver((es) => es.forEach((e) => e.target.toggleAttribute('data-off', !e.isIntersecting)))
export function useSight<T extends Element>() {
  const ref = useRef<T>(null)
  useEffect(() => {
    const el = ref.current
    if (!el || !sight) return
    sight.observe(el)
    return () => sight.unobserve(el)
  }, [])
  return ref
}

/** Desenha de novo a cada `ms` enquanto `on` e a janela está à vista; parado, nenhum relógio anda. */
export function useTick(on: boolean, ms = 1000) {
  const [, set] = useState(0)
  useEffect(() => {
    if (!on) return
    let t: number | undefined
    const start = () => {
      if (!document.hidden && t === undefined) t = window.setInterval(() => set((n) => n + 1), ms)
    }
    const stop = () => {
      clearInterval(t)
      t = undefined
    }
    const seen = () => (document.hidden ? stop() : start())
    start()
    document.addEventListener('visibilitychange', seen)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', seen)
    }
  }, [on, ms])
}

/** A marca do passo; o de agora gira só com a tarefa rodando (parada numa pergunta, fica um ponto). */
function Mark({ state, moving }: { state: string; moving?: boolean }) {
  return (
    <span className="mark" aria-hidden>
      {state === 'feito' && <Icon n="check" size={11} />}
      {state === 'agora' && (moving ? <i className="spin" /> : <i className="still" />)}
      {state === 'falhou' && <Icon n="x" size={11} />}
    </span>
  )
}

function StepRow({ s, of, moving }: { s: Step; of?: string; moving?: boolean }) {
  return (
    <li className={css(s.state)}>
      <Mark state={s.state} moving={moving} />
      <span className="one">
        {s.label}
        {s.note && <em className="step-note"> · {s.note}</em>}
        {of && <em className="step-of"> · {of}</em>}
      </span>
    </li>
  )
}

/** O plano. No bloco vivo (`focus`), só o passo de agora, quantos já foram e uma linha com os que
 * faltam; o que falhou fica à vista com o motivo. Inteiro na conversa da tarefa. */
export function Steps({ plan, focus, moving }: { plan: Step[]; focus?: boolean; moving?: boolean }) {
  if (plan.length === 0) return null
  if (!focus)
    return (
      <ol className="steps compact" data-testid="passos">
        {plan.map((s, i) => (
          <StepRow key={i} s={s} moving={moving} />
        ))}
      </ol>
    )
  const done = plan.filter((s) => s.state === 'feito').length
  const now = plan.findIndex((s) => s.state === 'agora')
  const later = plan.filter((s) => s.state === 'depois')
  return (
    <ol className="steps focus" data-testid="passos">
      {done > 0 && (
        <li className="feito">
          <Mark state="feito" />
          <span className="one">{done === plan.length ? `${done} passos feitos` : `${done} de ${plan.length} passos feitos`}</span>
        </li>
      )}
      {plan.map((s, i) => s.state === 'falhou' && <StepRow key={i} s={s} />)}
      {now >= 0 && <StepRow s={plan[now]} of={`passo ${now + 1} de ${plan.length}`} moving={moving} />}
      {later.length > 0 && (
        <li className="depois">
          <Mark state="depois" />
          <span className="one">
            {later.length} depois: {later.map((s) => s.label).join(' · ')}
          </span>
        </li>
      )}
    </ol>
  )
}

/** O plano inteiro na conversa da tarefa: aberto enquanto ela roda; acabada, ou parada numa pergunta, uma
 * linha que o abre. O passo que não chegou a acontecer diz isso, em vez de parecer que ainda vem. */
export function Plan({ plan, state }: { plan: Step[]; state: string }) {
  const running = state === 'rodando'
  if (plan.length === 0) return null
  if (running) return <Steps plan={plan} moving />
  const done = plan.filter((s) => s.state === 'feito').length
  const over = state !== ASKS
  return (
    <details className="plan" data-testid="plano">
      <summary>{done === plan.length ? `plano · ${count(done, 'passo')}` : `plano · ${done} de ${count(plan.length, 'passo')} feitos`}</summary>
      <Steps plan={over ? plan.map((s) => (s.state === 'depois' ? { ...s, note: 'não feito' } : s)) : plan} />
    </details>
  )
}

/** O pedido do trabalho em itens, que o leme confere antes de a resposta chegar: uma linha que abre a
 * lista, já aberta quando algo ficou de fora. */
export function Wanted({ list }: { list: Step[] }) {
  if (list.length === 0) return null
  const n = `${list.length} ${list.length === 1 ? 'item' : 'itens'}`
  // O que veio com uma nota («não conferi») não conta como feito: o leme não viu.
  const done = list.filter((s) => s.state === 'feito' && !s.note).length
  const left = list.some((s) => s.state === 'falhou')
  return (
    <details className="plan" data-testid="pedido" open={left}>
      <summary>{done || left ? `pedido · ${done} de ${n} feitos` : `pedido · ${n}`}</summary>
      <Steps plan={list} />
    </details>
  )
}

/** As fontes que a tarefa leu, em pílulas: até `max`, e o resto conta no «+N fontes». */
export function Sources({ list, max = 4 }: { list: Source[]; max?: number }) {
  if (list.length === 0) return null
  return (
    <div className="sources" data-testid="fontes">
      {list.slice(0, max).map((s) => (
        <span key={s.label} className={`src ${s.kind}`} title={s.note ?? s.label}>
          <Icon n={SRC_ICON[s.kind] ?? 'arquivo'} size={12} />
          {s.label}
        </span>
      ))}
      {list.length > max && <span className="src more">+{list.length - max} fontes</span>}
    </div>
  )
}

const SRC_NOTE: Record<string, string> = { arquivo: 'arquivo', pr: 'PR', issue: 'issue', historico: 'histórico', web: 'web' }

/** As fontes do resultado em blocos, com o que cada uma é. */
export function SourceTiles({ list, open }: { list: Source[]; open?: () => void }) {
  if (list.length === 0) return null
  return (
    <>
      <div className="src-grid" data-testid="fontes">
        {list.slice(0, 4).map((s) => (
          <div key={s.label} className="src-tile" title={s.label}>
            <Icon n={SRC_ICON[s.kind] ?? 'arquivo'} size={14} />
            <b>{s.label}</b>
            <span>{s.note ?? SRC_NOTE[s.kind] ?? s.kind}</span>
          </div>
        ))}
      </div>
      {list.length > 4 && (
        <button className="link more" onClick={open}>
          +{list.length - 4} fontes · abrir
        </button>
      )}
    </>
  )
}

/** As barras de um arquivo: cinco quadrados, verdes e vermelhos na proporção do que entrou e saiu. */
function Bars({ add, del }: { add: number; del: number }) {
  const green = add + del ? Math.round((5 * add) / (add + del)) : 0
  return (
    <span className="bars" aria-hidden>
      {[0, 1, 2, 3, 4].map((i) => (
        <i key={i} className={i < green ? '' : 'd'} />
      ))}
    </span>
  )
}

/** Os arquivos que o trabalho mudou, na ordem do núcleo (os maiores primeiro, os gerados no fim): uma
 * linha que abre a lista. Os gerados (a trava das dependências, o build) não entram no total. */
export function Diff({ files }: { files: Changed[] }) {
  if (files.length === 0) return null
  const own = files.filter((f) => !f.generated)
  const counted = own.length ? own : files
  const add = counted.reduce((n, f) => n + f.add, 0)
  const del = counted.reduce((n, f) => n + f.del, 0)
  const rest = files.length - counted.length
  return (
    <details className="diff" data-testid="arquivos">
      <summary className="diff-head">
        {/* O núcleo manda no máximo 40, os maiores. */}
        {files.length >= 40 ? '40 arquivos ou mais' : count(counted.length, 'arquivo')} · <span className="add">+{add}</span> <span className="del">−{del}</span>
        {rest > 0 && ` · ${rest} ${rest === 1 ? 'gerado' : 'gerados'}`}
      </summary>
      <ul>
        {files.map((f) => (
          <li key={f.file} className={f.generated ? 'gen' : ''}>
            <code title={f.file}>{f.file}</code>
            <span className="add">+{f.add}</span>
            <span className="del">−{f.del}</span>
            <Bars add={f.add} del={f.del} />
          </li>
        ))}
      </ul>
    </details>
  )
}

/** A ordem dos PRs: o que pede ação primeiro. */
const PR_ORDER = ['CI vermelho', 'aberto', 'em revisão', 'mergeado', 'fechado']
export const prRank = (p: Pr) => (PR_ORDER.indexOf(p.state) + PR_ORDER.length + 1) % (PR_ORDER.length + 1)

/** Os PRs, uma linha cada com o estado: até `max`, o resto no «abrir». */
export function PrList({ prs, max = 3, open, more = 'abrir' }: { prs: Pr[]; max?: number; open?: () => void; more?: string }) {
  if (prs.length === 0) return null
  const sorted = [...prs].sort((a, b) => prRank(a) - prRank(b))
  return (
    <ul className="prs" data-testid="prs">
      {sorted.slice(0, max).map((p) => (
        <li key={p.name} className="prrow">
          <Icon n="merge" size={13} />
          <b>{p.name}</b>
          <span className="pr-title">{p.title}</span>
          <span className={`pr-state ${css(p.state)}`}>{p.state}</span>
        </li>
      ))}
      {prs.length > max && (
        <li>
          <button className="link more" onClick={open}>
            +{prs.length - max} PRs · {more}
          </button>
        </li>
      )}
    </ul>
  )
}

/** As opções para responder e o «responder/abrir» e «parar» de uma tarefa: os mesmos no painel, na gaveta
 * e no ladrilho da doca, e só mandam ao núcleo a linha que ele deu. `opts` mostra as opções de quem
 * precisa do operador; `actions`, os dois botões. */
export function TaskButtons({ t, send, answer, opts = true, actions = true }: { t: Task; send: (line: string) => void; answer: (id: string, text: string) => void; opts?: boolean; actions?: boolean }) {
  const asks = t.state === ASKS
  return (
    <>
      {opts && asks && t.options.length > 0 && (
        <p className="opts">
          {t.options.map((o, i) => (
            <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => answer(t.id, o)}>
              {o}
            </button>
          ))}
        </p>
      )}
      {actions && (t.open || t.stop || t.link) && (
        <p className="actions">
          {t.link && <OpenLink l={t.link} />}
          {t.open && (
            <button className="open" onClick={() => send(t.open!)}>
              {asks ? 'responder' : 'abrir'}
            </button>
          )}
          {t.stop && (
            <button className="stop" onClick={() => send(t.stop!)}>
              parar
            </button>
          )}
        </p>
      )}
    </>
  )
}

/** O anel de progresso (parado, só o arco do que já foi feito), com o número dentro. */
export function Ring({ p, size = 38 }: { p: number; size?: number }) {
  const r = (size - 4) / 2
  const c = 2 * Math.PI * r
  return (
    <span className="ring" style={{ width: size, height: size }} role="img" aria-label={`progresso ${Math.round(p * 100)}%`}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" strokeWidth="3" className="ring-track" />
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" strokeWidth="3" strokeLinecap="round" className="ring-arc" strokeDasharray={`${c * p} ${c}`} transform={`rotate(-90 ${size / 2} ${size / 2})`} />
      </svg>
      <span aria-hidden>{Math.round(p * 100)}%</span>
    </span>
  )
}

/** O estado como se lê: o trabalho «sem conclusão» entregou parte do pedido. */
export const named = (kind: string, state: string) => (kind === 'trabalho' && state === 'sem conclusão' ? 'pronto em parte' : state)

/** O verbo do bloco pelo estado. */
export function verb(t: Task) {
  if (t.state === 'rodando') return t.kind === 'pesquisa' ? 'Pesquisando' : t.kind === 'analise' ? 'Analisando' : 'Trabalhando'
  return { 'precisa de você': 'Precisa de você', pronto: 'Pronto', 'sem conclusão': 'Sem conclusão', 'pronto em parte': 'Pronto em parte', falhou: 'Falhou', parado: 'Parou' }[named(t.kind, t.state)] ?? t.state
}

const the = (t: Task) => (t.kind === 'pesquisa' ? 'da pesquisa' : t.kind === 'trabalho' ? 'do trabalho' : 'da tarefa')

/** O que custou e onde, no pé do bloco. */
function meta(t: Task) {
  const parts = [t.place, t.sources.length ? count(t.sources.length, 'fonte') : '']
  if (t.cost !== null) parts.push(`US$ ${t.cost.toFixed(2).replace('.', ',')}`)
  return parts.filter(Boolean).join(' · ')
}

/** Depois de quanto tempo um bloco terminado vira uma linha. */
export const FOLD = 5 * 60_000

/** O bloco de uma tarefa na conversa, no lugar em que ela começou: vivo enquanto roda (o passo de
 * agora, os arquivos, as fontes, os PRs, com altura máxima), o resultado quando acaba (a pesquisa
 * no cartão com as fontes em blocos) e, minutos depois, uma linha. */
export function Block({ t, open, stop, now, line }: { t: Task; open: (line: string) => void; stop: (line: string) => void; now: number; line?: boolean }) {
  const ref = useSight<HTMLElement>()
  const [unfolded, setUnfolded] = useState(false)
  const live = !ended(t)
  useTick(live && t.kind === 'analise' && !line)
  const go = () => t.open && open(t.open)
  // Na Doca (`line`), o trabalho que roda vive no ladrilho: na conversa fica uma linha, e o resultado chega depois como cartão.
  if (live && line) {
    return (
      <p className={`folded live ${css(t.state)}`} data-testid={`bloco-${t.id}`}>
        <button className="f-row" onClick={go} disabled={!t.open}>
          <Icon n={KIND_ICON[t.kind] ?? 'trabalho'} size={14} />
          <span className="verb">{verb(t)}</span>
          <span className="f-title">{t.title}</span>
          <span className="f-sum">· {t.state === ASKS ? 'espera a sua resposta' : (t.progress ?? 'rodando')}</span>
        </button>
      </p>
    )
  }
  if (t.kind === 'analise' && !live) return <AnalysisDone t={t} />
  if (!live && !unfolded && t.ended_at !== null && now - t.ended_at > FOLD) {
    return (
      <p className={`folded ${css(t.state)}`} data-testid={`bloco-${t.id}`}>
        <button className="f-row" onClick={() => setUnfolded(true)}>
          <Icon n={t.state === 'pronto' ? 'check' : t.state === 'falhou' ? 'x' : 'alerta'} size={14} />
          <span className="verb">{verb(t)}</span>
          <span className="f-title">{t.title}</span>
          {t.summary && <span className="f-sum">· {t.summary}</span>}
        </button>
        {t.link && <OpenLink l={t.link} />}
        {t.open && (
          <button className="link" onClick={go}>
            abrir
          </button>
        )}
      </p>
    )
  }
  if (t.kind === 'pesquisa' && (t.state === 'pronto' || t.state === 'sem conclusão')) {
    const open = t.state === 'sem conclusão'
    return (
      <section ref={ref} className={`result-card ${open ? 'inconclusivo' : ''}`} id={`blk-${t.id}`} data-testid={`bloco-${t.id}`}>
        <header>
          <span className="kind-ic">
            <Icon n="pesquisa" size={14} />
          </span>
          <span className="rc-kind">{open ? 'Pesquisa sem conclusão' : 'Pesquisa pronta'}</span>
          <span className="time">{t.since}</span>
        </header>
        <h3>{t.title}</h3>
        {t.summary && <Summary text={t.summary} />}
        {open && <Steps plan={t.plan.filter((s) => s.state === 'falhou')} />}
        <SourceTiles list={t.sources} open={go} />
        <footer>
          {t.open && (
            <button className="primary" onClick={go}>
              abrir a conversa da pesquisa
            </button>
          )}
          <span className="meta">{meta(t)}</span>
        </footer>
      </section>
    )
  }
  const steps = t.plan.length
  const done = t.plan.filter((s) => s.state === 'feito').length
  return (
    <section ref={ref} className={`block ${css(t.state)} ${live ? 'is-live' : ''} ${t.kind === 'analise' ? 'analysis' : ''}`} id={`blk-${t.id}`} data-testid={`bloco-${t.id}`}>
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[t.kind] ?? 'trabalho'} size={16} />
        </span>
        <span className="verb">{verb(t)}</span>
        <span className="title">{t.title}</span>
        <span className="time" data-testid="tempo">
          {t.kind === 'analise' ? clock(Math.max(0, Math.round((Date.now() - t.started_at) / 1000))) : t.since}
        </span>
      </header>
      {live && steps > 0 && (
        <div className="bar-line">
          <i style={{ width: `${Math.max(4, (100 * done) / steps)}%` }} />
        </div>
      )}
      {t.state === 'rodando' && t.progress && (
        <p className="now" data-testid="passo">
          {t.progress}
        </p>
      )}
      {t.state === ASKS && <p className="now">{t.open ? 'parado numa pergunta · responda logo abaixo ↓' : 'parado antes de começar · escolha logo abaixo ↓'}</p>}
      {/* Parado na pergunta, o que não chegou se diz nela, logo abaixo. */}
      {t.state !== ASKS && <Said told={t.kind === 'trabalho' ? t.told.filter((m) => m.error) : t.told} over={!live} />}
      {live && <Steps plan={t.plan} focus moving={t.state === 'rodando'} />}
      {!live && t.summary && <Summary text={t.summary} />}
      <Wanted list={t.wanted} />
      <Diff files={t.files} />
      <Sources list={t.sources} />
      <PrList prs={t.prs} open={go} />
      <footer>
        {t.link && <OpenLink l={t.link} />}
        {t.open && (
          <button className="link" onClick={go}>
            abrir a conversa {the(t)}
          </button>
        )}
        {live && t.stop && (
          <button className="link dim" onClick={() => stop(t.stop!)}>
            parar
          </button>
        )}
        <span className="meta">{meta(t)}</span>
      </footer>
    </section>
  )
}

const clock = (secs: number) => (secs < 90 ? `${secs} s` : `${Math.round(secs / 60)} min`)
const dollars = (c: number) => `US$ ${c.toFixed(2).replace('.', ',')}`

/** A análise que acabou, numa linha: «análise no loja · 57 s · US$ 1,06». */
function AnalysisDone({ t }: { t: Task }) {
  const secs = Math.round(((t.ended_at ?? t.started_at) - t.started_at) / 1000)
  // Por que acabou, em palavras: o limite que parou o pedido, ou «parada» (o operador) e «falhou».
  const why = t.summary ?? (t.state === 'parado' ? 'parada' : t.state === 'falhou' ? 'falhou' : '')
  const parts = [why, clock(secs), t.cost !== null ? dollars(t.cost) : ''].filter(Boolean)
  return (
    <p className={`folded analysis ${css(t.state)}`} data-testid={`bloco-${t.id}`}>
      <span className="f-row">
        <Icon n={t.state === 'falhou' ? 'x' : t.state === 'pronto' ? 'check' : 'alerta'} size={14} />
        <span className="f-sum">{`análise «${t.title}» no ${t.place} · ${parts.join(' · ')}`}</span>
      </span>
    </p>
  )
}

/** Em que pé está uma mensagem do operador à tarefa: a classe e o que a tela diz. Na fila, ela vai na
 * próxima pausa; a tarefa que acabou antes não a leu. */
export function toldState(m: Told, over: boolean): [string, string] {
  if (m.read !== null) return ['lida', 'lida']
  if (m.error) return ['erro', `não chegou: ${m.error}`]
  if (over) return ['erro', 'não foi: a tarefa acabou antes']
  return m.sent === null ? ['fila', 'vai na próxima pausa'] : ['fila', 'entregando']
}

/** O que o operador disse à tarefa, numa linha: a última mensagem, em que pé ela está e quantas mais.
 * A fila inteira, que se edita, fica acima da caixa da conversa da tarefa. */
export function Said({ told, over }: { told: Told[]; over: boolean }) {
  const last = told.at(-1)
  if (!last) return null
  const [cls, say] = toldState(last, over)
  return (
    <p className={`said ${cls}`} data-testid="dito">
      <Icon n="envio" size={12} />
      <span className="s-text">você disse «{last.text}»</span>
      <span className="s-state">· {say}</span>
      {told.length > 1 && <span className="s-more">· +{told.length - 1}</span>}
    </p>
  )
}

/** O que a linha de uma tarefa diz depois do título: o passo de agora, a pergunta ou o resultado. */
/** O resumo de uma tarefa vem do modelo em markdown (`docs/`, **negrito**): no tema de leitura, pelo
 * mesmo `render` da resposta, que escapa o HTML. */
export function Summary({ text, className = 'summary' }: { text: string; className?: string }) {
  return <div className={`${className} md`} dangerouslySetInnerHTML={{ __html: render(text) }} />
}

export const sub = (t: Task) => (t.state === 'rodando' ? (t.progress ?? 'rodando') : t.state === ASKS ? 'precisa de você' : (t.summary ?? t.state))

/** Vários trabalhos que um pedido começou: um bloco só, uma linha por trabalho (até 4) e o resto no
 * painel. */
export function Batch({ list, open, line }: { list: (Task | Event)[]; open: (line: string) => void; line?: boolean }) {
  const ref = useSight<HTMLElement>()
  const tasks = list.filter((x): x is Task => 'state' in x)
  const kinds = new Set(list.map((x) => x.kind))
  const kind = kinds.size === 1 ? [...kinds][0] : 'tarefa'
  const rows = [...tasks].sort((a, b) => rank(a) - rank(b) || a.started_at - b.started_at)
  const states = tally(rows, (t) => t.state).sort((a, b) => ORDER.indexOf(a[0]) - ORDER.indexOf(b[0]))
  // Na Doca os ladrilhos já mostram cada um: o lote que roda vira uma linha («4 trabalhos · título · 4 rodando»).
  if (line && rows.some((t) => !ended(t))) {
    return (
      <p className="folded live" data-testid="lote">
        <span className="f-row">
          <Icon n={KIND_ICON[kind] ?? 'trabalho'} size={14} />
          <span className="verb">{count(list.length, kind)}</span>
          <span className="f-title">{rows[0]?.title}</span>
          <span className="f-sum">· {states.map(([st, n]) => `${n} ${st}`).join(' · ')}</span>
        </span>
      </p>
    )
  }
  return (
    <section ref={ref} className="block batch" data-testid="lote">
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[kind] ?? 'trabalho'} size={16} />
        </span>
        <span className="verb">{count(list.length, kind)}</span>
        <span className="b-tally">{states.map(([s, n]) => `${n} ${s}`).join(' · ')}</span>
      </header>
      <ul className="b-rows">
        {rows.slice(0, 4).map((t) => (
          <li key={t.id} className={css(t.state)}>
            <span className="sdot" />
            <b>{t.title}</b>
            <span>{sub(t)}</span>
            {t.open && (
              <button className="link" onClick={() => open(t.open!)}>
                abrir
              </button>
            )}
          </li>
        ))}
      </ul>
      {list.length > 4 && <p className="b-more">+{list.length - 4} no painel</p>}
    </section>
  )
}

/** As respostas que o operador deu, pelo id do evento da pergunta: a pergunta respondida mostra o que
 * foi dito. */
const answered = new Map<number, { text: string; at: number }>()
/** Uma resposta de que o núcleo não deu notícia em tanto tempo não chegou a ele: a pergunta reabre. */
const NO_NEWS = 20_000

/** A pergunta de um trabalho, na conversa: a pergunta inteira, as opções que ele deu e a caixa para
 * responder com as próprias palavras. Respondida (ou já não esperando), vira o registro do que se
 * disse; a resposta que não chegou a reabre, com o motivo. */
export function Ask({ e, t, open, answer }: { e: Event; t?: Task; open: boolean; answer: (id: string, text: string) => boolean }) {
  const [text, setText] = useState('')
  const [sent, setSent] = useState(answered.get(e.id))
  // Aberta, a pergunta é a de agora, como as opções: nunca o texto de uma com as respostas de outra.
  const question = (open && t?.summary) || e.line.split('precisa de você: ').slice(1).join('precisa de você: ') || e.line
  const lost = t?.told.filter((m) => m.error).at(-1)
  // Na fila do núcleo, ou a caminho: vai chegar, demore o que demorar, e outra iria junto com ela.
  const going = t?.told.filter((m) => !m.error).at(-1)
  useEffect(() => {
    if (!sent || !open || going) return
    const again = () => {
      answered.delete(e.id)
      setSent(undefined)
    }
    if (lost && lost.at >= sent.at) return again()
    const wait = setTimeout(again, Math.max(0, sent.at + NO_NEWS - Date.now()))
    return () => clearTimeout(wait)
  }, [sent, lost, going, open, e.id])
  const reply = (s: string) => {
    if (!t || !s.trim()) return
    const mine = { text: s.trim(), at: Date.now() }
    if (!answer(t.id, mine.text)) return
    answered.set(e.id, mine)
    setSent(mine)
  }
  const waiting = open && !sent && !going
  // Fechada, a que está a caminho já é outra conversa, e não a resposta a ela.
  const said = sent?.text ?? (open ? going?.text : undefined)
  return (
    <section className={`ask ${waiting ? '' : 'answered'}`} data-testid={`pergunta-${e.id}`}>
      <header>
        <Icon n="alerta" size={14} />
        <b>{waiting ? 'Precisa de você' : 'Você respondeu'}</b>
        <span>
          · {t?.kind ?? 'trabalho'} «{t?.title ?? e.reference}»{t?.place ? ` · ${t.place}` : ''}
        </span>
      </header>
      <Summary className="q" text={question} />
      {waiting && lost && (
        <p className="lost" role="status">
          «{lost.text}» não chegou: {lost.error}
        </p>
      )}
      {waiting ? (
        <div className="opts">
          {(t?.options ?? []).map((o, i) => (
            <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => reply(o)}>
              {o}
            </button>
          ))}
          {/* Sem conversa para abrir (parou antes de começar), não há a quem escrever: só as opções. */}
          {t?.open && (
            <input
              aria-label="resposta"
              placeholder="ou responda com as suas palavras"
              value={text}
              onChange={(x) => setText(x.target.value)}
              onKeyDown={(x) => x.key === 'Enter' && reply(text)}
            />
          )}
        </div>
      ) : (
        <p className="a">
          <Icon n="check" size={13} />
          {said ? `${said} · ` : ''}
          {open ? 'entregando…' : t?.state === 'parado' ? 'o trabalho parou' : 'o trabalho continuou'}
        </p>
      )}
    </section>
  )
}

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
    <a className="link open-link" data-testid="abrir-link" href={l.url} target="_blank" rel="noreferrer" title={host}>
      Abrir no {l.label}
    </a>
  )
}

/** Um aviso da conversa (o fim de uma tarefa que não tem bloco aqui, um merge, o que mudou nos PRs),
 * com o «abrir», ou o «ver» que mostra o detalhe (um PR por linha). */
export function Notice({ e, open }: { e: Event; open: (line: string) => void }) {
  const [shown, setShown] = useState(false)
  const line = (
    <p className={`event ${e.kind}`}>
      <Icon n={e.kind === 'tarefa' ? 'check' : e.kind === 'lembrete' ? 'relogio' : e.kind === 'github' || e.kind === 'resumo' ? 'merge' : 'seta'} size={13} />
      <span className="ev-line">{e.line}</span>
      {e.open && (
        <button className="link" onClick={() => open(e.open!)}>
          abrir
        </button>
      )}
      {e.link && <OpenLink l={e.link} />}
      {e.detail.length > 0 && (
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      )}
    </p>
  )
  if (!e.detail.length) return line
  return (
    <div className="evgroup" data-testid={`aviso-${e.kind}`}>
      {line}
      {shown && (
        <ul className="evlist">
          {e.detail.map((d) => (
            <li key={d}>
              <span>{d}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/** Avisos seguidos numa linha só («3 terminaram: 2 trabalhos e 1 pesquisa · ver»), que abre na lista. */
export function Notices({ list, tasks, open }: { list: Event[]; tasks: Record<string, Task>; open: (line: string) => void }) {
  const [shown, setShown] = useState(false)
  const ends = list.every((e) => e.kind === 'tarefa')
  const kinds = tally(list, (e) => (e.task ? (tasks[e.task]?.kind ?? kindOf(e.task)) : e.kind))
  const head = ends ? `${list.length} terminaram: ${and(kinds.map(([k, n]) => count(n, k)))}` : `${list.length} avisos`
  return (
    <div className="evgroup" data-testid="avisos">
      <p className="event">
        <Icon n="check" size={13} />
        <b>{head}</b>
        <span className="evnames">{list.map((e) => (e.task && tasks[e.task]?.title) || '').filter(Boolean).join(' · ')}</span>
        <button className="link" aria-expanded={shown} onClick={() => setShown(!shown)}>
          {shown ? 'fechar' : 'ver'}
        </button>
      </p>
      {shown && (
        <ul className="evlist">
          {list.map((e) => {
            const t = e.task ? tasks[e.task] : undefined
            const item = (
              <li key={e.id}>
                <Icon n={KIND_ICON[t?.kind ?? ''] ?? 'check'} size={13} />
                {t ? (
                  <>
                    <b>{t.title}</b>
                    <span>{t.summary ?? named(t.kind, t.state)}</span>
                  </>
                ) : (
                  <span>{e.line}</span>
                )}
                {e.open && (
                  <button className="link" onClick={() => open(e.open!)}>
                    abrir
                  </button>
                )}
                {e.link && <OpenLink l={e.link} />}
              </li>
            )
            // O detalhe de um aviso (os PRs que mudaram) vem logo abaixo dele, recuado.
            return [
              item,
              ...e.detail.map((d) => (
                <li key={`${e.id}:${d}`} className="sub">
                  <span>{d}</span>
                </li>
              )),
            ]
          })}
        </ul>
      )}
    </div>
  )
}
