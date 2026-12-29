// A ficha: um trabalho ou uma pesquisa aberta ao lado, sem tirar a conversa da tela. O que é, o que faz agora ou a que
// conclusão chegou, os passos, as fontes, os arquivos e os PRs; embaixo, a conversa sobre ela e a caixa que fala com
// ela. O pedido, os passos dados, o modelo e o custo ficam recolhidos numa linha só, e só aqui.
import { useContext, useRef, useState, type ReactNode } from 'react'
import { Files, Now, Parts, Prs, Sources, Steps } from './details'
import { Icon } from './icons'
import { Fold, Mark } from './Mark'
import { useFocus } from './focus'
import { Moves } from './Mover'
import { NextStage, onItsWay, undecided } from './Results'
import type { Does } from './Talk'
import { ASKS, Summary, count, ended, named } from './pieces'
import type { Opened } from './protocol/Opened'
import type { Task } from './protocol/Task'
import Scroll from './Scroll'
import { look, since, took } from './tasks'
import './sheet.css'

type Props = {
  t: Task
  /** O que o núcleo abriu dela: o pedido e o resultado inteiros. Até ele chegar, a ficha mostra o que já sabe. */
  opened: Opened | null
  /** Por que não abriu, ou por que só se lê. */
  note: string | null
  /** A pergunta que espera a pessoa. */
  ask: ReactNode
  /** A conversa sobre ela. */
  talk: ReactNode
  /** Há conversa: a ficha abre no fim dela. */
  talked: boolean
  /** A caixa que fala com ela. */
  box: ReactNode
  close: () => void
  stop: (line: string) => void
  next: Does['next']
}

export default function Sheet({ t, opened, note, ask, talk, talked, box, close, stop, next }: Props) {
  const aside = useRef<HTMLElement>(null)
  useFocus(aside, true)
  const over = ended(t)
  const asks = t.state === ASKS
  // O trabalho responde na conversa embaixo; a pesquisa, com o texto dela.
  const result = over && t.kind !== 'trabalho' ? (opened?.text || t.text) : null
  const brief = opened?.question && opened.question !== t.title ? opened.question : null
  const steps = over && t.plan.length > 0
  const stage = t.next && undecided(t) && !onItsWay(t) && (
    <div className="acoes">
      <NextStage t={t} next={next} className="primary" />
    </div>
  )
  // O tempo já está no topo; o custo, a pesquisa pronta o diz nos próprios detalhes.
  const foot = [...t.detail, t.cost !== null && !t.detail.some((d) => d.includes('custou')) && `custou US$ ${t.cost.toFixed(2).replace('.', ',')}`].filter(Boolean)
  return (
    <aside className="ficha" ref={aside} tabIndex={-1} aria-label={t.title} data-testid="ficha" data-m="ficha">
      <button className="icone fecha" aria-label="Fechar" title="Fechar (Esc)" onClick={close}>
        <Icon n="x" size={16} />
      </button>
      <header className="topo-detalhe">
        <Mark look={look(t)} since={since(t)} waiting={t.waiting} size={22} />
        <div>
          <h2>{t.title}</h2>
          <p className="dim">
            {[t.place, `${over ? 'levou' : 'há'} ${took(t)}`].filter(Boolean).join(' · ')}
            <span className="sr-only">, {named(t.kind, t.state)}</span>
          </p>
        </div>
        {t.stop && !over && (
          <button className="parar" aria-label={`parar ${t.title}`} onClick={() => stop(t.stop!)}>
            <Icon n="parar" size={12} />
            Parar
          </button>
        )}
      </header>
      <Scroll k={t.id} top={!talked}>
        <article className="detalhe" data-m={`d:${t.id}`} data-home="detalhe" data-from={`t:${t.id} l:${t.id}`}>
          {note && (
            <p className="nota aviso" role="status">
              {note}
            </p>
          )}
          {!talked && ask}
          {/* O do trabalho fica na conversa embaixo, com o timão. */}
          {!over && !asks && t.kind !== 'trabalho' && t.progress && (
            <p className="forte">
              <Now text={t.progress} />
            </p>
          )}
          {over && !result && t.summary && <Summary className="forte" text={t.summary} />}
          {/* Na do trabalho, o que o leme segurou já está dito na resposta dele, embaixo. */}
          <Parts list={talked && t.kind === 'trabalho' ? t.wanted.filter((s) => !s.note?.startsWith('não estava no seu pedido')) : t.wanted} />
          {!talked && stage}
          {result && <Summary className="" text={result} />}
          {!over && <Steps plan={t.plan} />}
          {/* O resultado que já lista as fontes não as repete. */}
          {!/fontes/i.test(result ?? '') && <Sources list={t.sources} />}
          <Files list={t.files} />
          <Prs list={t.prs} />
          <Extras
            list={[
              brief && ['O que eu pedi a quem fez', <p className="brief">{brief}</p>],
              (steps || foot.length > 0) && [
                steps ? `Como foi: ${t.plan.filter((s) => s.state === 'feito').length} de ${count(t.plan.length, 'passo')}` : 'Modelo e custo',
                <>
                  {steps && <Steps plan={t.plan.map((s) => (s.state === 'depois' || s.state === 'agora' ? { ...s, state: 'depois', note: s.note ?? 'não feito' } : s))} />}
                  {foot.length > 0 && (
                    <p className="pe" data-testid="custo">
                      {foot.join(' · ')}
                    </p>
                  )}
                </>,
              ],
            ]}
          />
        </article>
        {talk}
        {/* Com conversa, a ficha acompanha o fim dela: o botão vai depois, para não sumir lá em cima. */}
        {talked && stage}
        {talked && ask}
      </Scroll>
      {box}
    </aside>
  )
}

/** O que se abre no lugar, um botão ao lado do outro e o conteúdo embaixo. */
function Extras({ list }: { list: (false | null | '' | [string, ReactNode])[] }) {
  const [on, set] = useState<Record<number, boolean>>({})
  const moves = useContext(Moves)
  return (
    <div className="extras">
      <div>
        {list.map(
          (x, i) =>
            x && (
              <button key={i} className="ghost pedido" aria-expanded={!!on[i]} onClick={() => (set({ ...on, [i]: !on[i] }), moves())}>
                <Icon n={on[i] ? 'baixo' : 'seta'} size={13} />
                {x[0]}
              </button>
            ),
        )}
      </div>
      {list.map(
        (x, i) =>
          x && (
            <Fold key={i} on={!!on[i]}>
              {x[1]}
            </Fold>
          ),
      )}
    </div>
  )
}
