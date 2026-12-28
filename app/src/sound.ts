// Os sons do leme, gerados na hora pelo Web Audio: nada de arquivo de som nem pacote novo
// (.claude/rules/dependencias.md). Curtos (até ~0,7 s) e baixos: no volume máximo, um quarto da escala.
// Quando tocam é a tela que decide, pelo que o núcleo já classificou (o fim do turno, o estado da
// tarefa, o cartão que pede o Enter, o lembrete que chegou na hora); nunca pela conversa de antes, que
// volta ao abrir ou recarregar. A notificação do sistema (`notify.ts`) ouve os mesmos acontecimentos,
// um por um.
import { ofTask, plain, type Proposal } from './chat'
import { ASKS } from './pieces'
import type { Out } from './protocol/Out'
import type { Settings } from './protocol/Settings'
import type { Task } from './protocol/Task'
import type { Tone } from './protocol/Tone'

/** Cada nota: a frequência do começo e a do fim (Hz), quando começa e quanto dura (s), a forma da onda
 * e o peso. */
type Note = [number, number, number, number, OscillatorType, number]

const TONES: Record<Tone, Note[]> = {
  gota: [[1100, 520, 0, 0.22, 'sine', 1]],
  sino: [
    [660, 660, 0, 0.7, 'sine', 1],
    [1320, 1320, 0, 0.45, 'sine', 0.35],
    [1980, 1980, 0, 0.25, 'sine', 0.12],
  ],
  bolha: [
    [380, 900, 0, 0.16, 'sine', 1],
    [520, 1200, 0.09, 0.14, 'sine', 0.6],
  ],
  acorde: [
    [660, 660, 0, 0.3, 'triangle', 0.8],
    [880, 880, 0.11, 0.42, 'triangle', 0.8],
  ],
}

let ctx: AudioContext | null = null

export function play(tone: Tone, volume: number) {
  if (volume <= 0) return
  ctx ??= new AudioContext()
  if (ctx.state === 'suspended') void ctx.resume()
  const master = ctx.createGain()
  master.gain.value = 0.25 * volume
  master.connect(ctx.destination)
  const t0 = ctx.currentTime + 0.01
  for (const [f0, f1, at, dur, type, level] of TONES[tone]) {
    const o = ctx.createOscillator()
    const g = ctx.createGain()
    const t = t0 + at
    o.type = type
    o.frequency.setValueAtTime(f0, t)
    if (f1 !== f0) o.frequency.exponentialRampToValueAtTime(f1, t + dur * 0.6)
    g.gain.setValueAtTime(0.0001, t)
    g.gain.exponentialRampToValueAtTime(level, t + 0.01)
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur)
    o.connect(g).connect(master)
    o.start(t)
    o.stop(t + dur + 0.02)
  }
}

export type Kind = 'reply' | 'task' | 'asks'

/** Um acontecimento que pede o operador ou que terminou: a pergunta de um trabalho, o cartão que
 * espera o Enter, a tarefa que terminou, e a agenda que chama (a hora de um lembrete, a novidade de
 * uma ordem agendada), com o que a notificação diz e onde o clique leva. */
export type Happened =
  | { k: 'question'; task: Task }
  | { k: 'card'; p: Proposal }
  | { k: 'task'; task: Task }
  | { k: 'agenda'; id: string; title: string; text: string }

/** O que pede mais o operador ganha: no mesmo instante, um som só. */
const RANK: Record<Kind, number> = { reply: 0, task: 1, asks: 2 }
const DONE = ['pronto', 'sem conclusão', 'falhou']

/** Ouve o que o núcleo manda e toca o som de cada acontecimento, segundo as configurações, e conta a
 * `tell` cada um que pede o operador ou terminou. Até `live()` (o fim da conversa de antes) nada toca
 * nem se conta, mas o estado das tarefas e os cartões vistos já contam: uma tarefa toca quando muda de
 * estado à vista, e um cartão editado não toca de novo. */
export function listener(settings: () => Settings | null, tell: (h: Happened) => void = () => {}, open: () => string | null = () => null) {
  let quiet = true
  // Os turnos que puseram algo na conversa: som e mensagem são a mesma coisa, e o turno que só repassa a mensagem a
  // outra frente, ou que responde numa ficha fechada, não toca.
  const spoke = new Set<string>()
  const states = new Map<string, string>()
  const cards = new Set<string>()
  let next: Kind | null = null
  let timer = 0
  const ring = (k: Kind, h?: Happened) => {
    if (quiet) return
    if (h) tell(h)
    if (!next || RANK[k] > RANK[next]) next = k
    // O fim do turno e o cartão que ele trouxe chegam juntos: espera um instante e toca o mais forte.
    timer ||= window.setTimeout(() => {
      const s = settings()
      const sound = next && s?.sounds[next]
      if (s && sound?.on) play(sound.tone, s.sounds.volume)
      next = null
      timer = 0
    }, 80)
  }
  return {
    fresh: () => (quiet = true),
    live: () => (quiet = false),
    hear(o: Out) {
      if (o.t === 'text' || o.t === 'proposal') spoke.add(o.ws ?? '')
      if (o.t === 'done') {
        const shown = (spoke.delete(o.ws) || !!o.error) && (!ofTask(o.ws) || o.ws === open())
        if (shown && !o.interrupted) ring('reply')
      } else if (o.t === 'proposal' && !cards.has(`${o.id} ${o.title}`)) {
        cards.add(`${o.id} ${o.title}`)
        if (o.needs_enter) ring('asks', { k: 'card', p: o })
      } else if (o.t === 'event' && o.kind === 'lembrete') ring('asks', { k: 'agenda', id: o.reference, title: `Lembrete · ${o.line.replace(/^.*?lembrete: /, '')}`, text: '' })
      else if (o.t === 'event' && o.kind === 'espera') ring('asks', { k: 'agenda', id: o.reference, title: plain(o), text: '' })
      else if (o.t === 'task') {
        const was = states.get(o.task.id)
        states.set(o.task.id, o.task.state)
        // A novidade de uma ordem agendada nasce pronta, sem passar por «rodando».
        if (was === undefined && o.task.agenda && o.task.state === 'pronto')
          return ring('task', { k: 'agenda', id: o.task.id, title: `Novidade · ${o.task.title}`, text: o.task.summary ?? '' })
        if (was === undefined || was === o.task.state) return
        if (o.task.state === ASKS) ring('asks', { k: 'question', task: o.task })
        else if (DONE.includes(o.task.state) && ['pesquisa', 'trabalho'].includes(o.task.kind)) ring('task', { k: 'task', task: o.task })
      }
    },
  }
}
