// O sinal de uma tarefa, o mesmo na lateral, na ficha e na conversa: o que anda enche como uma pizza, o que espera
// você é âmbar, o que terminou diz como. E o timão, a marca do leme.
import { useState, type ReactNode } from 'react'
import { Icon } from './icons'
import { away } from './pieces'
import type { Look } from './tasks'

const SIGN: Partial<Record<Look, string>> = {
  espera: 'M10 5.6v5.2M10 14h.01',
  pronto: 'M6.2 10.4l2.6 2.6 5-5.6',
  falhou: 'M7 7l6 6M13 7l-6 6',
  inconclusivo: 'M6.6 10h6.8',
  cancelado: 'M6.6 10h6.8',
}

/** `share`: quanto do plano já foi (0 a 1). Sem plano, só o anel: a tela não inventa um andamento. */
export function Mark({ look, share, size = 18 }: { look: Look; share?: number | null; size?: number }) {
  if (look === 'rodando' || look === 'esperando' || look === 'parte') {
    const r = 4.6
    const c = 2 * Math.PI * r
    const p = look === 'esperando' || share == null ? 0 : Math.max(0.02, Math.min(1, share))
    return (
      <svg className={`marca m-${look}`} width={size} height={size} viewBox="0 0 20 20" aria-hidden>
        <circle cx="10" cy="10" r="8" className="trilho" />
        <circle cx="10" cy="10" r={r} className="anda" transform="rotate(-90 10 10)" strokeWidth={9.2} strokeDasharray={c} strokeDashoffset={c * (1 - p)} />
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
