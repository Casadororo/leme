// O sinal de uma tarefa, o mesmo na lateral, na ficha e na conversa: o que anda é um relógio do que já passou, o que
// espera você é âmbar, o que terminou diz como. Nenhum sinal estima quanto falta. E o timão, a marca do leme.
import { useState, type ReactNode } from 'react'
import { Icon } from './icons'
import { away, useTick } from './pieces'
import { elapsed, type Look } from './tasks'

const SIGN: Partial<Record<Look, string>> = {
  espera: 'M10 5.6v5.2M10 14h.01',
  pronto: 'M6.2 10.4l2.6 2.6 5-5.6',
  parte: 'M6.6 10h6.8',
  falhou: 'M7 7l6 6M13 7l-6 6',
  inconclusivo: 'M6.6 10h6.8',
  cancelado: 'M6.6 10h6.8',
}

/** Uma volta do relógio. Cada uma tem a sua cor, por cima da anterior, e depois da terceira ele fica na última. */
const LAP = 15 * 60_000
const LAPS = 3

/** `since`: quando o operador pediu a última coisa a ela. `waiting`: ela espera algo de fora. */
export function Mark({ look, since, waiting, size = 18 }: { look: Look; since?: number; waiting?: boolean; size?: number }) {
  if (look === 'rodando') return <Clock since={since} waiting={waiting} size={size} />
  if (look === 'esperando') {
    return (
      <svg className="marca m-esperando" width={size} height={size} viewBox="0 0 20 20" aria-hidden>
        <circle cx="10" cy="10" r="8" className="aro" />
      </svg>
    )
  }
  return (
    <svg className={`marca m-${look}`} width={size} height={size} viewBox="0 0 20 20" aria-hidden>
      <circle cx="10" cy="10" r="8.6" className="fundo" />
      <path d={SIGN[look]} className="sinal" />
    </svg>
  )
}

/** O relógio: o disco enche com o tempo desde o pedido, e o brilho corre pela borda enquanto o trabalho anda. Esperando
 * algo de fora, o brilho para e a borda fica tracejada. O brilho gira só com `transform`, que o compositor faz sozinho. */
function Clock({ since, waiting, size }: { since?: number; waiting?: boolean; size: number }) {
  useTick(since !== undefined, 10_000)
  const t = since === undefined ? 0 : Math.max(0, Date.now() - since)
  const done = Math.floor(t / LAP)
  const lap = Math.min(done, LAPS - 1)
  const part = done >= LAPS ? 1 : (t % LAP) / LAP
  // O disco é a fatia: um traço da largura do raio inteiro.
  const r = 2.8
  const c = 2 * Math.PI * r
  const title = since === undefined ? undefined : `há ${elapsed(t)} neste pedido`
  return (
    <span className={`marca relogio volta-${lap} ${waiting ? 'm-esperando' : ''}`} style={{ width: size, height: size }} title={title} data-testid="relogio" data-volta={lap} data-cheio={part.toFixed(2)} aria-hidden>
      <svg width={size} height={size} viewBox="0 0 20 20">
        {lap > 0 && <circle cx="10" cy="10" r={2 * r} className={`disco volta-${lap - 1}`} />}
        <circle cx="10" cy="10" r={r} className="anda" transform="rotate(-90 10 10)" strokeWidth={2 * r} strokeDasharray={c} strokeDashoffset={c * (1 - part)} />
        <circle cx="10" cy="10" r="8.4" className="aro" />
      </svg>
      {!waiting && <i className="brilho" />}
    </span>
  )
}

/** O timão: anda um raio a cada passo do pensamento e, com `on`, vai e volta como na mão de quem conduz. Ao parar, termina
 * a volta em vez de saltar. */
export function Helm({ n = 0, size = 18, on = false }: { n?: number; size?: number; on?: boolean }) {
  const [turns, setTurns] = useState(on)
  // Escondida ou com o movimento reduzido, não há volta a terminar. O `calm` do Mover não vem para cá: os testes leem
  // este arquivo fora da janela.
  if (on !== turns && (on || away() || matchMedia('(prefers-reduced-motion: reduce)').matches)) setTurns(on)
  return (
    <span className={`timao ${turns ? 'gira' : ''}`} style={{ transform: `rotate(${n * 45}deg)` }} onAnimationIteration={() => on || setTurns(false)}>
      <Icon n="leme" size={size} />
    </span>
  )
}

/** Abre e fecha com a altura animada pelo CSS. Fechado, o que está dentro não recebe foco nem leitura. */
export const Fold = ({ on, children }: { on: boolean; children: ReactNode }) => (
  <div className={`dobra ${on ? 'on' : ''}`} inert={!on}>
    <div>{children}</div>
  </div>
)
