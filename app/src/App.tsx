import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type ClipboardEvent, type DragEvent, type KeyboardEvent, type UIEvent } from 'react'
import { age, early, empty, keyFor, layout, needs, nextAge, nextCard, step, talkItems, waitingCards, type Chat, type Event, type Item, type Turn } from './chat'
import { connect, type AppInfo, type Core, type Link } from './core'
import Dock from './Dock'
import { ActionCard } from './ActionCard'
import { Icon, KIND_ICON } from './icons'
import { render } from './markdown'
import { notifier, type Goto } from './notify'
import { ASKS, Ask, Batch, Block, Diff, FOLD, Notice, Notices, Plan, PrList, Said, SourceTiles, Wanted, css, ended, named, toldState, useTick } from './pieces'
import type { Asking } from './protocol/Asking'
import type { Choice } from './protocol/Choice'
import type { Opened } from './protocol/Opened'
import type { Settings } from './protocol/Settings'
import type { Task } from './protocol/Task'
import type { Told } from './protocol/Told'
import SettingsView from './SettingsView'
import MemoryView from './MemoryView'
import type { Memo } from './protocol/Memo'
import type { Memory } from './protocol/Memory'
import { arrived, asking, pick, Thumb, type Picked } from './pictures'
import type { In } from './protocol/In'
import type { Pasted } from './protocol/Pasted'
import { listener } from './sound'
import type { Voice } from './protocol/Voice'
import type { VoiceStatus } from './protocol/VoiceStatus'
import VoiceModal, { voiceReady, type Need } from './VoiceModal'
import { autoVoiceListener, createSpeaker, MAX_RECORD_SECS, SAMPLE_TEXT, startRecording, type Recording } from './voice'
import Work from './Work'
import { WaitLine } from './Waiting'

/** O botão de aprovar diz a ação que o Enter faz. */
/** O que cada nível quer dizer para quem aprova. */

type VoiceAsk = { id: number; need: Need; then: { label: string; go: () => void } | null; unasked?: boolean }

/** Escrevendo num campo ou com o microfone em uso: um modal que abre sozinho roubaria o foco. */
const busy = () => {
  const at = document.activeElement
  if (at?.matches('textarea, input[type=text], input[type=search], input[type=number], input:not([type])') && (at as HTMLInputElement).value) return true
  return !!document.querySelector('[data-testid="gravando"], [data-testid="transcrevendo"]')
}

export default function App() {
  const [chat, dispatch] = useReducer(step, empty)
  const chatNow = useRef(chat)
  chatNow.current = chat
  const [link, setLink] = useState<Link>('abrindo')
  const [app, setApp] = useState<AppInfo | null>(null)
  const [setting, setSetting] = useState(false)
  // A tela de memória aberta (com as lembranças da resposta, se veio do «lembrou N») e a última lista
  // que o núcleo mandou para ela.
  const [remember, setRemember] = useState<{ refs: Memo[] | null } | null>(null)
  const [memory, setMemory] = useState<Memory | null>(null)
  const [voiceStatus, setVoiceStatus] = useState<VoiceStatus | null>(null)
  const [speakingId, setSpeakingId] = useState<string | null>(null)
  const [voiceError, setVoiceError] = useState<string | null>(null)
  // Por que a última tecla não decidiu o cartão, por uns segundos, no rodapé da caixa.
  const [why, setWhy] = useState<string | null>(null)
  useEffect(() => {
    if (!why) return
    const t = setTimeout(() => setWhy(null), 6000)
    return () => clearTimeout(t)
  }, [why])
  const [micToggleTick, setMicToggleTick] = useState(0)
  const core = useRef<Core | null>(null)
  const settings = useRef<Settings | null>(null)
  settings.current = chat.settings
  const onTranscript = useRef<((text: string, error: string | null) => void) | null>(null)
  const speaker = useRef<ReturnType<typeof createSpeaker> | null>(null)
  if (!speaker.current) {
    speaker.current = createSpeaker(
      (id, text, voice, rate) => core.current?.send({ t: 'speak', id, text, voice: voice || undefined, rate }),
      (id, err) => {
        setSpeakingId(id)
        if (err !== null) setVoiceError(err)
      },
      () => core.current?.send({ t: 'hush' }),
    )
  }
  // O modal do motor de voz, aberto: do que o clique precisava e o que fazer depois de instalado.
  const [voiceAsk, setVoiceAsk] = useState<VoiceAsk | null>(null)
  // O pedido cujo modal foi fechado com o download rodando: quando ele acabar, o modal volta, ou,
  // com o operador escrevendo ou gravando, uma linha com o botão.
  const voiceWait = useRef<VoiceAsk | null>(null)
  const [voiceDone, setVoiceDone] = useState<VoiceAsk | null>(null)
  const checks = useRef(new Map<number, (s: VoiceStatus) => void>())
  const checkId = useRef(0)
  const checkVoice = useCallback((answer: (s: VoiceStatus) => void) => {
    const id = ++checkId.current
    checks.current.set(id, answer)
    core.current?.send({ t: 'voicecheck', id })
  }, [])
  // O único ponto que decide se algo que usa o motor de voz pode seguir. O estado é o do disco na
  // hora do clique; sem o motor, abre o modal e `go` não roda (o microfone nem é aberto).
  const withVoice = useCallback(
    (need: Need, label: string | null, go: () => void) =>
      checkVoice((s) => {
        setVoiceDone(null)
        if (!voiceReady(s, need)) return setVoiceAsk({ id: checkId.current, need, then: label ? { label, go } : null })
        setVoiceAsk(null)
        go()
      }),
    [checkVoice],
  )
  const refreshVoice = useCallback(() => checkVoice(() => {}), [checkVoice])
  const openVoice = useCallback((ask: VoiceAsk, unasked: boolean) => {
    setVoiceDone(null)
    setVoiceAsk({ ...ask, id: ++checkId.current, unasked })
  }, [])
  useEffect(() => {
    const ask = voiceWait.current
    // Sem pronto nem falha, o download ainda nem começou no núcleo: continua esperando.
    if (!ask || !voiceStatus || voiceStatus.downloading || !(voiceReady(voiceStatus, ask.need) || voiceStatus.error)) return
    voiceWait.current = null
    if (voiceAsk) return
    if (busy()) setVoiceDone(ask)
    else openVoice(ask, true)
  }, [voiceStatus, voiceAsk, openVoice])
  const setupVoice = useCallback(() => {
    // A barra aparece no clique; o núcleo confirma logo em seguida.
    setVoiceStatus((s) => s && { ...s, downloading: true, installing: false, done: 0, error: null })
    core.current?.send({ t: 'voicesetup' })
  }, [])
  const speakReply = useCallback(
    (id: string, text: string) => {
      const v = settings.current?.voice
      if (!v) return
      const say = () => speaker.current?.speak(id, text, settings.current?.voice ?? v)
      if (speaker.current?.current() === id) speaker.current.stop()
      else if (v.tts_engine === 'local') withVoice('tts', 'Ouvir', say)
      else say()
    },
    [withVoice],
  )
  const testVoice = useCallback(
    (v: Voice) => {
      const say = () => speaker.current?.speak('teste-voz', SAMPLE_TEXT, v)
      if (v.tts_engine === 'local') withVoice('tts', 'Ouvir', say)
      else say()
    },
    [withVoice],
  )
  const stopVoice = useCallback(() => speaker.current?.stop(), [])
  // A leitura automática sem o motor não abre o modal a cada resposta: avisa uma vez só.
  const toldNoVoice = useRef(false)
  const transcribe = useCallback((wav_b64: string) => {
    const lang = settings.current?.voice.stt_lang || 'pt'
    core.current?.send({ t: 'transcribe', wav_b64, lang })
  }, [])
  // Trocas mandadas que o núcleo ainda não devolveu. Ele devolve na ordem; a devolução de uma troca
  // antiga, chegando depois de a tela já ter feito outra, desfaria a mais nova (e a seguinte partiria
  // dela): só a devolução da última vale.
  const unsaved = useRef(0)
  // O alvo do clique numa notificação, até a conversa o mostrar.
  const [want, setWant] = useState<Goto | null>(null)
  const [held, setHeld] = useState<{ id: string; text: string }[]>([])
  const live = useRef(false) // o que o núcleo manda já é novo, e não a conversa de antes
  const reopen = useRef<string | null>(null) // a tarefa que estava aberta quando o núcleo caiu
  useEffect(() => {
    const ear = listener(
      () => settings.current,
      notifier(
        () => settings.current,
        (n) => core.current?.notify(n),
      ),
    )
    const autoVoice = autoVoiceListener(
      () => settings.current,
      (id, text, v) => {
        if (v.tts_engine !== 'local') return speaker.current?.speak(id, text, v)
        checkVoice((s) => {
          if (s.tts_local_ready) return speaker.current?.speak(id, text, v)
          if (!toldNoVoice.current) setVoiceError('a leitura automática precisa baixar o motor de voz: clique em «Ouvir» numa resposta')
          toldNoVoice.current = true
        })
      },
    )
    const c = connect({
      out: (o) => {
        if (o.t === 'image') return arrived(o.id, o.data)
        if (o.t === 'memory') return setMemory(o.memory)
        if (o.t === 'voicestatus') {
          setVoiceStatus(o.status)
          if (o.asked === undefined) return
          const answer = checks.current.get(o.asked)
          checks.current.delete(o.asked)
          return answer?.(o.status)
        }
        if (o.t === 'transcript') return onTranscript.current?.(o.text, o.error ?? null)
        if (o.t === 'speech') return speaker.current?.onSpeech(o.id, o.wav_b64, o.error ?? null, o.more)
        if (o.t === 'settings' && unsaved.current > 0 && --unsaved.current > 0) return
        ear.hear(o)
        autoVoice.hear(o)
        dispatch(o)
        // A mensagem que esperava sai da espera no mesmo quadro em que entra na conversa; a que não entra (um
        // comando, uma imagem recusada), quando o núcleo diz que a tratou.
        if (o.t === 'mine' || o.t === 'got') setHeld((h) => (h.some((x) => x.id === o.id) ? h.filter((x) => x.id !== o.id) : h))
      },
      link: (l) => {
        if (l === 'religando') {
          live.current = false // o que se envia agora espera o núcleo que sobe
          reopen.current = chatNow.current.task?.id ?? reopen.current
        } else if (reopen.current) return // liga depois de reabrir a tarefa (`live`)
        setLink(l)
      },
      fresh: () => {
        live.current = false
        unsaved.current = 0
        ear.fresh()
        autoVoice.fresh()
        dispatch({ t: 'fresh' })
      },
      live: () => {
        live.current = true
        ear.live()
        autoVoice.live()
        if (!reopen.current) return
        // O texto que ficou na caixa é para ela: o pedido vai antes de a caixa voltar a enviar.
        core.current?.send({ t: 'line', text: `/abrir ${reopen.current}` })
        reopen.current = null
        setLink('ligado')
      },
      app: setApp,
      // O atalho do sistema trouxe a janela: fecha o que está aberto por cima (as configurações, a
      // imagem) e põe o cursor na caixa de mensagem, na frente em que se está.
      show: () => {
        document.querySelectorAll<HTMLDialogElement>('dialog[open]').forEach((d) => d.close())
        document.querySelector<HTMLTextAreaElement>('textarea[aria-label=mensagem]')?.focus()
      },
      goto: setWant,
    })
    core.current = c
    asking((id) => c.send({ t: 'image', id }))
    return c.close
  }, [])
  // Cada troca vai ao núcleo, que grava e devolve; a tela já mostra a nova.
  const change = useCallback((s: Settings) => {
    dispatch({ t: 'settings', settings: s })
    unsaved.current++
    core.current?.send({ t: 'settings', settings: s })
  }, [])
  const ask = useCallback((query: string, refs?: Memo[]) => core.current?.send({ t: 'memory', query, refs }), [])
  // Abrir (pelo topo, pelo Ctrl+M ou pelo «lembrou N» de uma resposta) pede a primeira lista.
  const recall = useCallback((refs: Memo[] | null) => setRemember((r) => (refs || !r ? { refs } : r)), [])
  useEffect(() => {
    if (!remember) return
    setMemory(null)
    ask('', remember.refs ?? undefined)
  }, [remember, ask])
  const invalid = useCallback((memo: Memo, back: boolean) => core.current?.send({ t: 'invalid', memo, back }), [])
  const card = useCallback((ws: string, text: string, base: string) => core.current?.send({ t: 'card', ws, text, base }), [])
  // A disposição: o Fio (o painel à direita) ou a Doca (ladrilhos acima da caixa e o painel numa gaveta). Até as
  // configurações chegarem vale a última (`aparencia.js` a pôs no <html> antes da primeira pintura).
  const arranjo = chat.settings?.layout ?? (document.documentElement.dataset.layout === 'doca' ? 'doca' : 'fio')
  useEffect(() => {
    if (chat.settings) document.documentElement.dataset.layout = chat.settings.layout
  }, [chat.settings])
  const doca = arranjo === 'doca'
  const [drawer, setDrawer] = useState(false)
  const closed = chat.settings?.panel_closed ?? false
  // As cores: o tema vai no <html>, de onde `themes.css` tira as variáveis. Até as configurações chegarem
  // vale o último que o processo principal guardou (`index.html` o põe antes da primeira pintura), e não o Papel.
  const palette = chat.settings?.palette
  useEffect(() => {
    if (!palette) return
    document.documentElement.dataset.palette = palette
  }, [palette])
  const panel = useCallback(() => (doca ? setDrawer((d) => !d) : settings.current && change({ ...settings.current, panel_closed: !settings.current.panel_closed })), [change, doca])
  // Ctrl+, abre as configurações; Ctrl+B recolhe ou abre o painel das tarefas; Ctrl+M abre a
  // memória; Ctrl+Shift+M inicia ou para a gravação por microfone.
  useEffect(() => {
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape' && drawer && !document.querySelector('dialog[open]')) return setDrawer(false)
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      if (e.key === ',') setSetting(true)
      else if (e.key.toLowerCase() === 'b') panel()
      else if ((e.code === 'KeyM' || e.key.toLowerCase() === 'm') && e.shiftKey) setMicToggleTick((n) => n + 1)
      else if (e.code === 'KeyM' || e.key.toLowerCase() === 'm') recall(null)
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [panel, recall, drawer])
  // O clique já se vê na tela (`tap`) antes de o núcleo responder; a tecla faz o mesmo.
  const decide = useCallback((id: number, choice: Choice, text?: string, enter?: boolean) => {
    if (choice === 'approve' || choice === 'refuse' || choice === 'cancel' || choice === 'retry') dispatch({ t: 'tap', id, choice, now: Date.now() })
    core.current?.send({ t: 'decide', id, choice, text, enter })
  }, [])
  // O que se envia com o núcleo abrindo espera nele: até lá, a tela mostra a mensagem, e o núcleo a devolve
  // quando a atende. Se ele cair antes disso, o processo principal a manda ao seguinte. `false` diz a quem
  // enviou que o texto fica na caixa, com o motivo no rodapé: a tecla não valeu, ou o núcleo está religando.
  const linkNow = useRef(link)
  linkNow.current = link
  const send = useCallback((text: string, images: Pasted[] = []): boolean => {
    // As teclas da caixa (Enter vazio, `x`, `e`, a troca, o nome de um T3) decidem o cartão que as mostra,
    // sempre pelo id dele: o núcleo não escolhe cartão nenhum pelo app. Como um cartão espera por quantas
    // mensagens vierem, só vale o que está à vista: fora dela, a tecla leva até ele, e a seguinte decide.
    const p = images.length ? null : nextCard(chatNow.current)
    const key = p && keyFor(p, text)
    // A mensagem espera o núcleo que sobe. A tecla de um cartão e o que se diz a um trabalho, não: a
    // conversa dele ainda vai reabrir, e até lá a mensagem iria para a principal.
    if (linkNow.current === 'religando' && (key || reopen.current)) return false
    if (p && key) {
      const now = Date.now()
      const seen = inView(`[data-testid="proposta-${p.id}"]`)
      // O que se escreve no cartão só vale depois de salvo: decidir agora mandaria o texto de antes.
      const draft = document.querySelector<HTMLElement>(`.column [data-testid="proposta-${p.id}"] [data-edicao]`)
      const why = draft ? 'salve ou cancele a edição antes' : !seen ? 'este cartão ainda espera a sua decisão: tecle de novo para decidir' : early(chatNow.current, now) ? 'o cartão acabou de aparecer: leia e tecle de novo' : null
      setWhy(why)
      if (why) {
        draft?.focus()
        if (!seen) dispatch({ t: 'hold', now })
        return !text.trim()
      }
      // Editar abre o texto no próprio cartão, como o botão.
      if (key.choice === 'edit') document.querySelector<HTMLElement>(`.column [data-testid="proposta-${p.id}"] [data-key="e"]`)?.click()
      // Sem o nome digitado, um T3 não roda: a tela não o marca, e o núcleo diz o que falta.
      else if (p.confirm && !text.trim()) core.current?.send({ t: 'decide', id: p.id, choice: 'approve', enter: true })
      else decide(p.id, key.choice, key.text, true)
      return true
    }
    if (!text.trim() && !images.length) return true
    setWhy(null)
    sent()
    // A que vai a um trabalho não se guarda para mandar de novo: noutro núcleo, ela iria para a principal.
    const id = chatNow.current.task ? undefined : crypto.randomUUID()
    if (id && !live.current) {
      const n = images.length
      setHeld((h) => [...h, { id, text: text.trim() || (n === 1 ? '1 imagem' : `${n} imagens`) }])
    }
    core.current?.send(images.length ? { t: 'line', text, images, id } : { t: 'line', text, id })
    return true
  }, [decide])
  // `false`: o núcleo está religando, e não há quem guarde a resposta ou a mudança (o rodapé da caixa diz).
  const tell = useCallback((i: In): boolean => {
    if (linkNow.current === 'religando') return false
    core.current?.send(i)
    return true
  }, [])
  const dismiss = useCallback((id: string) => tell({ t: 'dismiss', id }), [tell])
  const answer = useCallback((id: string, text: string) => tell({ t: 'answer', id, text }), [tell])
  // Edita (com texto) ou tira (sem) a mensagem que a tarefa ainda não leu.
  const retell = useCallback((id: string, n: number, text?: string) => tell({ t: 'told', id, n, text }), [tell])
  const openId = chat.task?.id
  const retellOpen = useCallback((n: number, text?: string) => !!openId && retell(openId, n, text), [openId, retell])
  const stop = useCallback(() => core.current?.send({ t: 'stop' }), [])
  // Com uma tarefa aberta, a coluna mostra a conversa dela.
  const open = chat.task
  const talk = open && chat.talks[open.id]
  const side = open && chat.sides[open.id]
  const shown = useMemo(() => (open ? [...talkItems(open.id, talk ?? []), ...(side ?? [])] : chat.items), [open, talk, side, chat.items])
  const rows = useMemo(() => layout(shown), [shown])
  // A pergunta que ainda espera é a última de cada tarefa.
  const lastAsk = useMemo(() => new Map(rows.flatMap((r) => (r.k === 'ask' && r.e.task ? [[r.e.task, r.e.id] as const] : []))), [rows])
  // O clique numa notificação leva à pergunta, ao cartão ou ao bloco da tarefa na conversa. Com a
  // conversa de outra tarefa aberta, volta antes à principal (como o «← conversa principal»), e o
  // efeito procura de novo quando ela chegar (uma vez só: na principal, `/frente` lista as frentes);
  // fora da conversa, a tarefa no painel.
  const back = useRef(false)
  useEffect(() => {
    if (!want) return
    // A conversa onde ele está: a principal, ou a da tarefa em que o cartão nasceu.
    const home = want.k === 'card' ? Object.keys(chat.sides).find((t) => chat.sides[t].some((it) => it.k === 'card' && String(it.p.id) === want.id)) : undefined
    const id = { card: `proposta-${want.id}`, question: `pergunta-${lastAsk.get(want.id)}`, request: `pedido-${want.id}` }[want.k as string] ?? `bloco-${want.id}`
    const el = document.querySelector(`.column [data-testid="${id}"]`) ?? (chat.task ? null : document.querySelector(`.work [data-testid="tarefa-${want.id}"]`))
    if (!el && chat.task?.id !== home) {
      if (!back.current) core.current?.send({ t: 'line', text: home ? `/abrir ${home}` : '/frente' })
      back.current = true
      return
    }
    back.current = false
    el?.scrollIntoView({ block: 'center' })
    // A pergunta que já não está na conversa (o app reabriu, ou ela foi limpa) está na da própria tarefa.
    if (!el && want.k === 'question') core.current?.send({ t: 'line', text: `/abrir ${want.id}` })
    setWant(null)
  }, [want, lastAsk, chat.task, chat.sides])
  // O bloco que terminou vira uma linha depois de FOLD, e o cartão que espera diz de quando é: um relógio
  // só, para o próximo que muda.
  const [, bump] = useState(0)
  const now = Date.now()
  const blocks = rows.flatMap((r) => (r.k === 'start' && r.es.length === 1 && r.es[0].task ? [chat.tasks[r.es[0].task]] : []))
  const waiting = shown.flatMap((it) => (it.k === 'card' && it.decided === null && it.p.at ? [nextAge(it.p.at, now) - now] : []))
  const next = Math.min(...waiting, ...blocks.flatMap((t) => (t?.ended_at && now - t.ended_at <= FOLD ? [t.ended_at + FOLD - now] : [])))
  useEffect(() => {
    if (!Number.isFinite(next)) return
    const t = setTimeout(() => bump((n) => n + 1), next + 100)
    return () => clearTimeout(t)
  }, [next])
  const reading = chat.settings?.reading ?? 'no-fim'
  // O que conta como uma «nova»: cada linha que se lê (a rota e a linha do fim do turno não) e cada
  // resposta sendo escrita.
  const said = rows.filter((r) => r.k !== 'item' || (r.it.k !== 'route' && r.it.k !== 'done')).length
  const { talk: column, sent, scroll, news, toEnd } = useReading(reading, shown, said + Object.keys({ ...chat.live, ...chat.partial }).length, chat.partial, chat.live)

  const keyCard = nextCard(chat)
  const tasks = Object.values(chat.tasks)
  const running = tasks.filter((t) => t.state === 'rodando').length
  const run = running ? `${running} rodando` : 'nada rodando'
  // O que espera o operador: cada clique leva ao seguinte.
  const wait = needs(chat)
  const waitText = `${wait.length} ${wait.length === 1 ? 'precisa' : 'precisam'} de você`
  const turnTo = useRef(0)
  // O pedido que espera uma resposta e já não está na conversa (ela foi limpa, ou o app reabriu) volta no
  // começo dela, que é onde o mais antigo fica.
  const asked = new Map(chat.asking.map((a) => [a.id, a]))
  const older = open ? [] : chat.asking.filter((a) => !chat.items.some((it) => it.k === 'mine' && it.id === a.id))
  return (
    <div className={`app ${closed && !doca ? 'closed' : ''} ${doca ? 'doca' : ''} ${doca && drawer ? 'with-drawer' : ''}`}>
      <header className="top">
        <span className="brand">
          <Icon n="leme" size={17} />
          leme
        </span>
        <span className="front" data-testid="front">
          {chat.task ? chat.task.title : chat.front}
        </span>
        {chat.links.map((l) => (
          <button key={l.ws} className="chip" title={l.why} data-testid={`chip-${l.ws}`} onClick={() => send(`/frente ${l.ws}`)}>
            ↔ {l.ws}
          </button>
        ))}
        {doca ? (
          <button className="work-count" data-testid="contador" aria-expanded={drawer} aria-label={`${run} · ${drawer ? 'fechar' : 'abrir'} o painel das tarefas (Ctrl+B)`} onClick={() => setDrawer(!drawer)}>
            {running > 0 && <i className="dot" />}
            {run}
          </button>
        ) : (
          (running > 0 || !wait.length) && (
            <span className="work-count" data-testid="contador">
              {running > 0 && <i className="dot" />}
              {run}
            </span>
          )
        )}
        {wait.length > 0 && (
          <button className="work-count has-att" data-testid="espera" title="Levar ao que espera" onClick={() => setWant(wait[turnTo.current++ % wait.length])}>
            <i className="dot" />
            {waitText}
          </button>
        )}
        <span className="sr-only" role="status" data-testid="aviso-contador">
          {wait.length > 0 ? waitText : ''}
        </span>
        <span className={`link ${link}`} data-testid="link">
          {link}
        </span>
        <button className="ghost gear" aria-label="Memória (Ctrl+M)" title="Memória (Ctrl+M)" onClick={() => recall(null)}>
          <Icon n="memoria" size={17} />
        </button>
        <button className="ghost gear" aria-label="Configurações (Ctrl+,)" title="Configurações (Ctrl+,)" onClick={() => setSetting(true)} disabled={!chat.settings}>
          <Icon n="engrenagem" size={17} />
        </button>
      </header>
      <main className="main">
        <div className="talk" ref={column} onScroll={scroll}>
          <div className="column">
            {open && <TaskCard task={open} live={chat.tasks[open.id]} cards={waitingCards(chat)} back={() => send('/frente')} />}
            {older.map((a) => (
              <Fragment key={a.id}>
                <div className="mine">
                  <p>{a.text}</p>
                </div>
                <Asked a={a} dismiss={dismiss} />
              </Fragment>
            ))}
            {rows.map((r, i) => {
              switch (r.k) {
                case 'item':
                  return (
                    <Entry
                      key={i}
                      it={r.it}
                      keys={r.it.k === 'card' && r.it.p === keyCard}
                      age={r.it.k === 'card' ? age(r.it.p.at, now) : null}
                      decide={decide}
                      send={send}
                      recall={recall}
                      invalid={invalid}
                      retell={retellOpen}
                      asked={r.it.k === 'mine' && r.it.id ? asked.get(r.it.id) : undefined}
                      dismiss={dismiss}
                      speakingId={speakingId}
                      speak={speakReply}
                    />
                  )
                case 'start': {
                  const ts = r.es.map((e) => (e.task && chat.tasks[e.task]) || e)
                  if (ts.length > 1) return <Batch key={i} list={ts} open={send} line={doca} />
                  const t = ts[0]
                  if (!('state' in t)) return <Notice key={i} e={t} open={send} />
                  return <Block key={i} t={t} open={send} stop={send} now={now} line={doca} />
                }
                case 'ask': {
                  const t = r.e.task ? chat.tasks[r.e.task] : undefined
                  return <Ask key={i} e={r.e} t={t} open={t?.state === ASKS && lastAsk.get(t.id) === r.e.id} answer={answer} />
                }
                case 'events':
                  return r.es.length === 1 ? <Notice key={i} e={r.es[0]} open={send} /> : <Notices key={i} list={r.es} tasks={chat.tasks} open={send} />
                case 'day':
                  return <Notice key={i} e={r.e} open={send} />
              }
            })}
            {held.map(({ id, text }) => (
              <div className="mine held" key={id}>
                <p>{text}</p>
              </div>
            ))}
            {open?.kind === 'trabalho' ? <Answering t={chat.tasks[open.id]} talk={talk ?? []} answer={answer} /> : <Going chat={chat} />}
          </div>
        </div>
        <WaitLine items={chat.waiting} />
        {doca && <Dock tasks={chat.tasks} send={send} answer={answer} all={() => setDrawer(true)} drawer={drawer} />}
        <Composer
          chat={chat}
          away={link === 'religando'}
          send={send}
          why={why}
          stop={stop}
          news={news}
          toEnd={toEnd}
          retell={retell}
          drawer={doca && drawer}
          transcribe={transcribe}
          onTranscriptRef={onTranscript}
          micToggleTick={micToggleTick}
          voiceError={voiceError}
          clearVoiceError={() => setVoiceError(null)}
          withVoice={withVoice}
          voiceDone={
            voiceDone && voiceStatus
              ? { text: voiceReady(voiceStatus, voiceDone.need) ? 'O motor de voz está instalado.' : 'Não deu para instalar o motor de voz.', open: () => openVoice(voiceDone, false) }
              : null
          }
        />
      </main>
      {(!doca || drawer) && (
        <Work tasks={chat.tasks} agenda={chat.agenda} analyses={chat.analyses} waiting={chat.waiting} send={send} answer={answer} closed={closed && !doca} drawer={doca} toggle={doca ? () => setDrawer(false) : chat.settings ? panel : undefined} />
      )}
      {remember && <MemoryView m={memory} refs={remember.refs} ask={ask} invalid={invalid} card={card} close={() => setRemember(null)} />}
      {setting && chat.settings && (
        <SettingsView
          s={chat.settings}
          app={app}
          voiceStatus={voiceStatus}
          speaking={speakingId === 'teste-voz'}
          testVoice={testVoice}
          stopVoice={stopVoice}
          withVoice={withVoice}
          refreshVoice={refreshVoice}
          patchVoice={(part) => settings.current && change({ ...settings.current, voice: { ...settings.current.voice, ...part } })}
          change={change}
          rules={chat.rules}
          changeRule={(c) => core.current?.send({ t: 'rule', change: c })}
          close={() => setSetting(false)}
        />
      )}
      {/* O aviso de fechamento do <dialog> chega um quadro depois: cada pedido tem o seu modal (`key`), e fechar só apaga o próprio pedido, nunca um mais novo. */}
      {voiceAsk && voiceStatus && (
        <VoiceModal
          key={voiceAsk.id}
          status={voiceStatus}
          {...voiceAsk}
          install={setupVoice}
          close={() => {
            // Um pedido sem «o que fazer depois» não apaga o que a pessoa queria ligar.
            voiceWait.current = voiceStatus.downloading ? (voiceAsk.then ? voiceAsk : (voiceWait.current ?? voiceAsk)) : null
            setVoiceAsk((now) => (now === voiceAsk ? null : now))
          }}
        />
      )}
    </div>
  )
}

const near = (el: HTMLElement) => el.scrollHeight - el.scrollTop - el.clientHeight < 40

/** Os três modos de leitura (`Reading`): `no-fim` segue o fim só se o operador estava nele; `sempre`
 * vai ao fim a cada coisa nova; `no-lugar` nunca anda sozinho. Fora do fim, o que chegou conta no
 * botão «N novas ↓». O texto que chega palavra por palavra é coisa nova, e a mensagem do próprio
 * operador sempre leva ao fim. `count` é quanto há na conversa (as linhas e o que está sendo escrito):
 * o que passa do que o operador viu no fim são as novas. */
function useReading(mode: string, shown: Item[], count: number, partial: Record<string, string>, live: Record<string, unknown>) {
  const talk = useRef<HTMLDivElement>(null)
  // Segue o fim: o operador está nele e não rolou para cima. Um bloco alto que o navegador só desenha
  // ao aparecer (content-visibility) cresce depois da rolagem e a afasta do fim sem ser o operador:
  // só rolar para cima deixa de seguir.
  const follow = useRef(true)
  const lastTop = useRef(0)
  // O operador mandou uma mensagem: quando ela aparecer (uma mensagem dele a mais na conversa), a
  // conversa vai ao fim, em qualquer modo.
  const mine = shown.filter((it) => it.k === 'mine').length
  const mines = useRef(mine)
  mines.current = mine
  const jump = useRef<number | null>(null)
  const seen = useRef(0)
  const counted = useRef(count)
  counted.current = count
  const modeRef = useRef(mode)
  modeRef.current = mode
  const [news, setNews] = useState(0)
  const end = useCallback(() => {
    const el = talk.current
    if (!el) return
    follow.current = true
    seen.current = counted.current
    setNews(0)
    // O que o navegador só desenha ao aparecer (content-visibility) cresce no caminho e afasta o fim:
    // vai de novo, quadro a quadro, até chegar, ou até o operador rolar para cima.
    let n = 0
    const go = () => {
      el.scrollTop = el.scrollHeight
      requestAnimationFrame(() => follow.current && !near(el) && n++ < 30 && go())
    }
    go()
  }, [])
  // Pelo tamanho, e não pela mensagem: um cartão ou os passos abertos crescem depois de chegar, e o
  // texto aparece aos poucos (`Paced`).
  useEffect(() => {
    const el = talk.current
    if (!el?.firstElementChild) return
    const grow = new ResizeObserver(() => {
      if (follow.current && modeRef.current !== 'no-lugar') el.scrollTop = el.scrollHeight
    })
    grow.observe(el.firstElementChild)
    return () => grow.disconnect()
  }, [])
  // Coisa nova: a linha que chegou, o pedaço de texto, o passo do pensamento. Seguir o fim é do
  // observador de tamanho, que roda depois de o navegador entregar a rolagem do operador: rolar aqui,
  // na hora em que a mensagem chega, desfaria a rolagem para cima que ainda não virou evento.
  useLayoutEffect(() => {
    const el = talk.current
    if (!el) return
    if (jump.current !== null && mine > jump.current) {
      jump.current = null
      return end()
    }
    if (mode === 'sempre') return end()
    if (follow.current && mode === 'no-fim') {
      seen.current = counted.current
      return
    }
    // Parado: o que chegou fica abaixo e entra no botão, se ficou fora da vista.
    if (!near(el)) setNews(Math.max(1, counted.current - seen.current))
    else seen.current = counted.current
  }, [shown, partial, live, mode, end, mine])
  const scroll = useCallback((e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget
    if (near(el)) {
      follow.current = true
      seen.current = counted.current
      setNews(0)
    } else if (el.scrollTop < lastTop.current) follow.current = false
    lastTop.current = el.scrollTop
  }, [])
  const sent = useCallback(() => {
    jump.current = mines.current
  }, [])
  return { talk, sent, scroll, news, toEnd: end }
}

/** O pensamento do turno em andamento, por frente: «Pensando», o relógio e os últimos passos em
 * palavras de trabalho, embaixo do que o turno já escreveu; quando o texto seguinte começa, ele toma o
 * lugar dos passos. Com mais de uma frente (ou uma que
 * não é a do último turno mostrado), o nome dela vem antes. */
function Going({ chat }: { chat: Chat }) {
  const going = [...new Set([...Object.keys(chat.partial), ...Object.keys(chat.live)])].sort()
  useTick(Object.keys(chat.live).length > 0)
  // Enquanto a análise de uma frente roda, a caixa dela mostra o que se faz: o «Pensando» não repete.
  const analyzing = new Set(Object.values(chat.tasks).flatMap((t) => (t.kind === 'analise' && t.state === 'rodando' ? [t.ws ?? ''] : [])))
  if (going.length === 0) {
    return chat.busy && analyzing.size === 0 ? (
      <div className="think live" data-testid="live">
        <p className="think-head">
          <Icon n="pensar" size={14} />
          Pensando…
        </p>
      </div>
    ) : null
  }
  return going.map((ws) => {
    const live = chat.live[ws]
    return (
      <div key={ws} className="going">
        {(going.length > 1 || ws !== chat.turnWs) && <p className="going-ws">→ {ws}</p>}
        {chat.partial[ws] || !live ? (
          <Paced text={chat.partial[ws] ?? ''} className="text partial" testId="partial" />
        ) : analyzing.has(ws) ? null : (
          <div className="think live" data-testid="live">
            <p className="think-head">
              <Icon n="pensar" size={14} />
              Pensando
              <span className="think-time">{Math.round((Date.now() - live.since) / 1000)} s</span>
            </p>
            <ol>
              {(live.tools.length ? live.tools.slice(chat.spoke[ws] ? -1 : -4) : [live.line]).map((t, i, all) => (
                <li key={i} className={i === all.length - 1 ? 'last' : ''}>
                  {t}
                </li>
              ))}
            </ol>
          </div>
        )}
      </div>
    )
  })
}

/** Quanto de cada resposta já apareceu, pelo começo dela: a resposta inteira, quando chega, continua a
 * revelação do texto que crescia em vez de pular para o fim. Uma resposta curta (abaixo da chave) não
 * entra: o que falta dela é pouco. */
const revealed = new Map<string, number>()
const KEY = 80
const key = (text: string) => (text.length >= KEY ? text.slice(0, KEY) : null)

/** O texto que chega mais rápido do que se lê (o cérebro escreve ~280 letras por segundo) aparece num
 * ritmo de leitura: ~65 letras por segundo, e mais rápido quando fica para trás, nunca mais de 1,5 s
 * atrás do que já chegou. */
function Paced({ text, from = 0, className = 'text', testId }: { text: string; from?: number; className?: string; testId?: string }) {
  const [shown, setShown] = useState(from)
  const latest = useRef(text)
  latest.current = text
  // O relógio só anda enquanto falta texto, e um pedaço novo não o reinicia: o cérebro (e o demo)
  // mandam pedaços mais depressa que o passo do relógio.
  const behind = shown < text.length
  useEffect(() => {
    if (!behind) return
    const t = setInterval(() => {
      setShown((n) => {
        const len = latest.current.length
        return Math.min(len, n + Math.max(2, Math.ceil((len - n) / 50)))
      })
    }, 30)
    return () => clearInterval(t)
  }, [behind])
  useEffect(() => {
    const k = key(text)
    if (k) revealed.set(k, shown)
  }, [shown, text])
  return <Markdown text={text.slice(0, shown)} className={className} testId={testId} />
}

/** Uma resposta inteira: continua de onde o texto que crescia parou, ou aparece de uma vez (a que veio
 * do histórico, ou curta), com um botão discreto para ouvir ou parar a leitura em voz alta. */
function Reply({ id, text, brief, speaking, speak }: { id: string; text: string; brief?: boolean; speaking: boolean; speak: (id: string, text: string) => void }) {
  const k = key(text)
  const from = k ? revealed.get(k) : undefined
  // A frase de andamento fica mais apagada e sem o «Ouvir»; só enquanto é lida aparece o «Parar».
  if (brief && !speaking) return <Markdown text={text} className="text remark" />
  return (
    <>
      {from === undefined || from >= text.length ? <Markdown text={text} className={brief ? 'text remark' : 'text'} /> : <Paced text={text} from={from} />}
      <div className="reply-tools">
        <button
          className={`ghost listen ${speaking ? 'on' : ''}`}
          data-testid="ouvir"
          aria-label={speaking ? 'Parar leitura' : 'Ouvir resposta'}
          aria-pressed={speaking}
          title={speaking ? 'Parar leitura' : 'Ouvir resposta'}
          onClick={() => speak(id, text)}
        >
          <Icon n={speaking ? 'parar' : 'altofalante'} size={13} />
          {speaking ? 'Parar' : 'Ouvir'}
        </button>
      </div>
    </>
  )
}

const the = (kind: string) => (kind === 'pesquisa' ? 'à pesquisa' : kind === 'trabalho' ? 'ao trabalho' : 'à tarefa')

/** A conversa de uma tarefa: o que ela é, o pedido (fechado), o plano, as fontes, os arquivos e os PRs e,
 * na que não é um trabalho, o resultado no tema de leitura. O trabalho responde: o que ele disse vem
 * embaixo, na conversa. O estado e o texto seguem o painel. */
function TaskCard({ task, live, cards, back }: { task: Opened; live?: Task; cards: number; back: () => void }) {
  const state = live?.state ?? task.state
  const job = task.kind === 'trabalho'
  return (
    <section className="opened" data-testid="tarefa-aberta">
      <button className="back" onClick={back}>
        ← conversa principal
      </button>
      {cards > 0 && (
        <p className="cards-wait" data-testid="cartoes-na-principal">
          {cards === 1 ? '1 cartão espera' : `${cards} cartões esperam`} a sua decisão na conversa principal
        </p>
      )}
      <header>
        <span className="kind-ic">
          <Icon n={KIND_ICON[task.kind] ?? 'trabalho'} size={18} />
        </span>
        <div>
          <p className="o-kind">{[task.kind, live?.ws, live?.place].filter(Boolean).join(' · ')}</p>
          <h2>{task.title}</h2>
          <p className="o-meta">
            <span className={`state-pill ${css(state)}`}>{named(task.kind, state)}</span>
            {live && [live.since, live.cost !== null ? `US$ ${live.cost.toFixed(2).replace('.', ',')}` : ''].filter(Boolean).join(' · ')}
          </p>
        </div>
      </header>
      {task.question && task.question !== task.title && (
        <details className="brief">
          <summary>o que o leme pediu {the(task.kind)}</summary>
          <p className="question">{task.question}</p>
        </details>
      )}
      {live && (
        <>
          <Wanted list={live.wanted} />
          <Plan plan={live.plan} state={state} />
          <SourceTiles list={live.sources} />
          <Diff files={live.files} />
          <PrList prs={live.prs} max={live.prs.length} />
        </>
      )}
      {!job && (state === 'rodando' ? live?.progress && <p className="o-now">{live.progress}</p> : <Markdown text={live?.text ?? task.text} className="result" testId="resultado" />)}
      {!job && live && <Said told={live.told} over={ended(live)} />}
    </section>
  )
}

/** Quanto texto cabe entre a pergunta e as opções, em caracteres, para as duas se verem juntas: a que ficou
 * mais longe se repete ali. */
const LONG = 600

/** O fim da conversa com um trabalho: o que ele faz agora (ou por que espera), «escrevendo…» enquanto ele
 * não o disse depois da última mensagem e, com ele parado numa pergunta, as opções para responder com um clique. */
function Answering({ t, talk, answer }: { t?: Task; talk: Told[]; answer: (id: string, text: string) => void }) {
  const last = talk.at(-1)
  const mine = last && last.from === null && last.error === null
  if (t?.state === 'rodando' || (mine && last.read === null)) {
    return (
      <p className="answering" data-testid="escrevendo" role="status">
        <i className="dots" aria-hidden />
        {(!(mine && last.read === null) && t?.progress) || 'escrevendo…'}
      </p>
    )
  }
  if (t?.state !== ASKS || mine) return null
  const asked = t.summary ?? ''
  const near = (said: string) => said.includes(asked) && said.length - said.lastIndexOf(asked) - asked.length < LONG
  const said = last?.from ? last.text : ''
  return (
    <div className="asked" data-testid="responda">
      {asked && !near(said) && <Markdown text={asked} className="q" />}
      {t.options.length > 0 && (
        <p className="opts">
          {t.options.map((o, i) => (
            <button key={o} className={i === 0 ? 'primary' : ''} onClick={() => answer(t.id, o)}>
              {o}
            </button>
          ))}
        </p>
      )}
    </div>
  )
}

/** O que se pode fazer com a mensagem que o trabalho ainda não recebeu (editar, tirar) e com a que não
 * chegou a ele (tentar de novo). A entregue não diz nada, como numa conversa. */
function ToldTools({ m, retell }: { m: Told; retell: (n: number, text?: string) => boolean }) {
  const [draft, setDraft] = useState<string | null>(null)
  if (m.sent !== null && m.error === null) return null
  if (draft !== null) {
    const done = (keep: boolean) => {
      if (keep && draft.trim() && !retell(m.n, draft)) return
      setDraft(null)
    }
    return (
      <div className="told-edit">
        <textarea
          aria-label="editar a mensagem"
          value={draft}
          rows={Math.min(12, draft.split('\n').length + 1)}
          autoFocus
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              done(true)
            } else if (e.key === 'Escape') done(false)
          }}
        />
        <button className="primary" onClick={() => done(true)}>
          salvar
        </button>
        <button className="ghost" onClick={() => done(false)}>
          cancelar
        </button>
      </div>
    )
  }
  return (
    <p className={`told-tools ${m.error ? 'erro' : ''}`} data-testid={`dito-${m.n}`}>
      {m.error && <span>{m.error}</span>}
      {m.error && (
        <button className="link" onClick={() => retell(m.n, m.text)}>
          tentar de novo
        </button>
      )}
      <button className="link dim" onClick={() => setDraft(m.text)}>
        editar
      </button>
      <button className="link dim" onClick={() => retell(m.n)}>
        tirar
      </button>
    </p>
  )
}

/** O cartão inteiro está à vista na conversa? Se não, a conversa rola até ele. Num mais alto que a tela, o
 * que conta são os botões, no fim dele. A folga é menor que a margem de dentro do cartão: um pixel cortado
 * na borda não esconde nada, e não gasta uma tecla. */
function inView(selector: string): boolean {
  const el = document.querySelector(`.column ${selector}`)
  const talk = el?.closest('.talk')?.getBoundingClientRect()
  if (!el || !talk) return false
  const box = el.getBoundingClientRect()
  const tall = box.height > talk.height
  if (box.bottom <= talk.bottom + 8 && (tall ? box.bottom > talk.top : box.top >= talk.top - 8)) return true
  el.scrollIntoView({ block: tall ? 'end' : 'center' })
  return false
}

/** Debaixo da mensagem que espera o operador: o que o leme precisa saber dele. Com a resposta logo abaixo
 * (`replied`), a pergunta que a termina não se repete. */
function Asked({ a, replied, dismiss }: { a: Asking; replied?: boolean; dismiss: (id: string) => void }) {
  return (
    <p className="told-tools waits" data-testid={`pedido-${a.id}`} title={a.note}>
      <span>precisa de você{replied && a.note.endsWith('?') ? '' : `: ${a.note}`}</span>
      <button className="link dim" onClick={() => dismiss(a.id)}>
        já resolvi
      </button>
    </p>
  )
}

/** Um item da conversa como veio do núcleo, desenhado de novo só quando ele muda. */
const Entry = memo(function Entry({
  it,
  keys,
  age,
  decide,
  send,
  recall,
  invalid,
  retell,
  asked,
  dismiss,
  speakingId,
  speak,
}: {
  it: Item
  /** As teclas da caixa vazia decidem este cartão. */
  keys: boolean
  /** De quando é um cartão que não é de agora. */
  age: string | null
  decide: (id: number, c: Choice, text?: string) => void
  send: (text: string) => void
  recall: (refs: Memo[]) => void
  invalid: (memo: Memo, back: boolean) => void
  retell: (n: number, text?: string) => boolean
  /** A mensagem espera uma resposta do operador. */
  asked?: Asking
  dismiss: (id: string) => void
  speakingId: string | null
  speak: (id: string, text: string) => void
}) {
  switch (it.k) {
    case 'mine':
      return (
        <>
          <div className="mine">
            {it.images.length > 0 && (
              <div className="thumbs">
                {it.images.map((id, i) => (
                  <Thumb key={id} id={id} n={i + 1} />
                ))}
              </div>
            )}
            {it.text && <p>{it.text}</p>}
          </div>
          {it.told && <ToldTools m={it.told} retell={retell} />}
          {asked && <Asked a={asked} replied dismiss={dismiss} />}
        </>
      )
    case 'route':
      // A conversa trocou de frente sem o operador pedir: a linha se destaca e oferece voltar.
      return it.back ? (
        <p className="route switched">
          {it.line}
          <button className="chip" data-testid="voltar" onClick={() => send(`/mover ${it.back}`)}>
            voltar para {it.back}
          </button>
        </p>
      ) : it.line ? (
        <p className="route">{it.line}</p>
      ) : null // a conversa de sempre não se anuncia
    case 'text':
      return <Reply id={it.id} text={it.text} brief={it.brief} speaking={speakingId === it.id} speak={speak} />
    case 'done':
      return <Think turn={it.turn} recall={recall} />
    case 'card':
      return <ActionCard c={it} decide={decide} keys={keys} age={age} />
    case 'event':
      return null
    case 'note':
      return <p className={`note ${it.level}`}>{it.text}</p>
    case 'kept':
      return <Kept id={it.id} text={it.text} invalid={invalid} />
  }
})

/** A linha do que o leme guardou, com o «desfazer», que marca o fato como «não vale mais» (o mesmo da
 * tela de memória) e risca o texto. */
// ponytail: o «desfeito» é só desta tela; reaberta, a linha volta com o «desfazer», e desfazer de novo não muda nada.
function Kept({ id, text, invalid }: { id: number; text: string; invalid: (memo: Memo, back: boolean) => void }) {
  const [undone, setUndone] = useState(false)
  return (
    <p className="note kept" data-testid="guardado">
      {undone ? (
        <>
          desfeito: <s>{text}</s>
        </>
      ) : (
        <>
          guardei na memória: {text}{' '}
          <button
            className="ghost undo"
            onClick={() => {
              invalid({ kind: 'fato', id: String(id) }, false)
              setUndone(true)
            }}
          >
            desfazer
          </button>
        </>
      )}
    </p>
  )
}

/** A resposta do cérebro em markdown, no tema de leitura (`markdown.ts`), desenhada de novo só quando
 * o texto muda. */
export const Markdown = memo(function Markdown({ text, className = 'text', testId }: { text: string; className?: string; testId?: string }) {
  return <div className={`${className} md`} data-testid={testId} dangerouslySetInnerHTML={{ __html: render(text) }} />
})

/** O pensamento de um turno que acabou, fechado numa linha («o que fez · quanto levou · quanto
 * custou»), que abre com um clique nos passos em palavras de trabalho. O «lembrou N», que o núcleo
 * põe no começo da linha quando a resposta usou a memória, abre na tela de memória o que pesou nela. */
function Think({ turn, recall }: { turn: Turn; recall: (refs: Memo[]) => void }) {
  const [first, ...rest] = turn.line.split(' · ')
  const line =
    turn.memory.length === 0 ? (
      turn.line
    ) : (
      <>
        <button
          className="recalled"
          data-testid="lembrou"
          title="O que a memória trouxe para esta resposta"
          onClick={(e) => {
            e.preventDefault()
            e.stopPropagation()
            recall(turn.memory)
          }}
        >
          {first}
        </button>
        {rest.map((p) => ` · ${p}`).join('')}
      </>
    )
  return (
    <div className="done think">
      {turn.tools.length > 0 ? (
        <details>
          <summary>
            <Icon n="pensar" size={13} />
            {line}
          </summary>
          <ol>
            {turn.tools.map((t, i) => (
              <li key={i}>{t}</li>
            ))}
          </ol>
        </details>
      ) : (
        <p className="think-head">
          <Icon n="pensar" size={13} />
          {line}
        </p>
      )}
      {turn.interrupted && <p>(interrompido)</p>}
      {turn.error && <p className="warn">erro: {turn.error}</p>}
    </div>
  )
}

/** A mensagem: Enter envia, com ou sem turno rodando (para outra frente vai direto; para a mesma,
 * espera na fila dela, que aparece acima da caixa); vazia, decide o cartão que espera, como na TUI.
 * Shift+Enter quebra a linha; Esc limpa o que se escreve ou, com a caixa vazia, para os turnos em
 * andamento. «A fundo» manda a mensagem como pesquisa (`/fundo`). */
function Composer({
  chat,
  away,
  send,
  why,
  stop,
  news,
  toEnd,
  retell,
  drawer,
  transcribe,
  onTranscriptRef,
  micToggleTick,
  voiceError,
  voiceDone,
  clearVoiceError,
  withVoice,
}: {
  drawer: boolean
  chat: Chat
  away: boolean
  send: (t: string, images?: Pasted[]) => boolean
  why: string | null
  stop: () => void
  news: number
  toEnd: () => void
  retell: (id: string, n: number, text?: string) => void
  transcribe: (wav_b64: string) => void
  onTranscriptRef: { current: ((text: string, error: string | null) => void) | null }
  micToggleTick: number
  voiceError: string | null
  voiceDone: { text: string; open: () => void } | null
  clearVoiceError: () => void
  withVoice: (need: Need, label: string | null, go: () => void) => void
}) {
  const [text, setText] = useState('')
  const [deep, setDeep] = useState(false)
  const [pics, setPics] = useState<Picked[]>([])
  const [recState, setRecState] = useState<'idle' | 'recording' | 'transcribing'>('idle')
  const [recSecs, setRecSecs] = useState(0)
  const [recLevel, setRecLevel] = useState(0)
  const [micErr, setMicErr] = useState<string | null>(null)
  const recRef = useRef<Recording | null>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  const textRef = useRef(text)
  textRef.current = text
  const chatRef = useRef(chat)
  chatRef.current = chat

  // Na conversa de um trabalho, a caixa fala com ele, em qualquer estado, e só com texto. Na de uma
  // pesquisa que roda, diz a ela, na próxima pausa; a fila do que ela ainda não leu fica acima da caixa.
  const live = chat.task ? chat.tasks[chat.task.id] : undefined
  const job = chat.task?.kind === 'trabalho'
  const telling = live?.state === 'rodando' && live.kind === 'pesquisa'
  // O «A fundo» e as imagens são da conversa com o leme: aqui eles não vão, e esperam a volta a ela.
  const plain = job || telling

  const go = () => {
    // Enter na caixa vazia também vai: é o Enter que aprova o cartão que espera.
    if (!send(deep && !plain && !text.startsWith('/') ? `/fundo ${text}`.trimEnd() : text, job ? [] : pics.map(({ media_type, data }) => ({ media_type, data })))) return
    setText('')
    if (!job) setPics([])
    if (!plain) setDeep(false)
  }

  const cancelRec = useCallback(() => {
    recRef.current?.cancel()
    recRef.current = null
    setRecState('idle')
    setRecSecs(0)
    setRecLevel(0)
  }, [])

  const finishRec = useCallback(async () => {
    const r = recRef.current
    if (!r) return
    recRef.current = null
    setRecState('transcribing')
    setRecLevel(0)
    try {
      const { wav_b64 } = await r.stop()
      transcribe(wav_b64)
    } catch (e) {
      setRecState('idle')
      setMicErr(e instanceof Error ? e.message : 'erro ao encerrar gravação')
    }
  }, [transcribe])

  const opening = useRef(false)
  const record = useCallback(async () => {
    // Dois cliques seguidos não abrem dois microfones.
    if (recRef.current || opening.current) return
    opening.current = true
    try {
      const r = await startRecording((lvl) => setRecLevel(lvl))
      recRef.current = r
      setRecSecs(0)
      setRecState('recording')
    } catch (e) {
      setMicErr(e instanceof Error ? e.message : 'não foi possível abrir o microfone')
    } finally {
      opening.current = false
    }
  }, [])
  const beginRec = useCallback(() => {
    setMicErr(null)
    clearVoiceError()
    withVoice('stt', 'Gravar agora', () => void record())
  }, [clearVoiceError, withVoice, record])

  // Atalho Ctrl+Shift+M alterna gravação.
  const firstTick = useRef(true)
  useEffect(() => {
    if (firstTick.current) {
      firstTick.current = false
      return
    }
    if (recState === 'idle') beginRec()
    else if (recState === 'recording') void finishRec()
  }, [micToggleTick]) // eslint-disable-line react-hooks/exhaustive-deps

  // Cronômetro enquanto grava (para sozinho no teto de 8 min) e Esc global cancela gravação.
  useEffect(() => {
    if (recState !== 'recording') return
    const t = window.setInterval(() => {
      setRecSecs((s) => {
        if (s + 1 >= MAX_RECORD_SECS) {
          void finishRec()
          return s
        }
        return s + 1
      })
    }, 1000)
    const onEsc = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        cancelRec()
      }
    }
    window.addEventListener('keydown', onEsc, true)
    return () => {
      window.clearInterval(t)
      window.removeEventListener('keydown', onEsc, true)
    }
  }, [recState, cancelRec, finishRec])

  // Libera o microfone se o componente desmontar.
  useEffect(() => () => recRef.current?.cancel(), [])

  // Recebe a transcrição do núcleo: coloca na caixa para revisão, ou envia direto se `stt_auto_send`
  // estiver ligado. A fala que é uma tecla do cartão que espera nunca o decide sozinha: fica na caixa.
  useEffect(() => {
    onTranscriptRef.current = (spoken, err) => {
      setRecState('idle')
      if (err) {
        setMicErr(err)
        return
      }
      const clean = spoken.trim()
      if (!clean) {
        setMicErr('não ouvi fala no áudio')
        return
      }
      setMicErr(null)
      const c = chatRef.current
      const card = nextCard(c)
      const autoSend = c.settings?.voice.stt_auto_send === true && !(card && keyFor(card, clean)) && !textRef.current.trim()
      if (autoSend && send(deep && !plain && !clean.startsWith('/') ? `/fundo ${clean}` : clean) !== false) {
        if (!plain) setDeep(false)
      } else {
        setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${clean}` : clean))
        requestAnimationFrame(() => inputRef.current?.focus())
      }
    }
    return () => {
      onTranscriptRef.current = null
    }
  }, [onTranscriptRef, send, deep, plain])
  // Ctrl+V, arrastar e soltar, ou o botão: cada imagem entra reduzida, na ordem em que veio.
  const add = async (files: ArrayLike<File>) => {
    if (job) return // o trabalho só recebe texto
    const got = (await Promise.all(Array.from(files).map(pick))).filter((p): p is Picked => p !== null)
    if (got.length) setPics((ps) => [...ps, ...got].slice(0, 8))
  }
  const paste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(e.clipboardData.files).filter((f) => f.type.startsWith('image/'))
    if (!files.length) return
    e.preventDefault()
    void add(files)
  }
  const drop = (e: DragEvent<HTMLDivElement>) => {
    const files = Array.from(e.dataTransfer.files).filter((f) => f.type.startsWith('image/'))
    if (!files.length) return
    e.preventDefault()
    void add(files)
  }
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      // A tecla presa não decide: o primeiro Enter pode ter só levado até o cartão.
      if (e.repeat) return
      go()
    } else if (e.key === 'Escape') {
      // Um Esc, uma coisa: com gravação aberta ele cancela a gravação; com a gaveta aberta ele só a fecha.
      if (recState === 'recording') {
        e.preventDefault()
        return cancelRec()
      }
      if (drawer) return
      if (chat.busy && !text) stop()
      else setText('')
    }
  }
  const q = chat.queue
  const hint = job ? 'Mensagem para o trabalho' : telling ? 'Dizer à pesquisa · vai na próxima pausa' : 'Mensagem para o leme'
  return (
    <footer className="composer">
      {news > 0 && (
        <button className="news" data-testid="novas" onClick={toEnd}>
          {news} {news === 1 ? 'nova' : 'novas'} ↓
        </button>
      )}
      {q.length > 0 && (
        <p className="queue" data-testid="fila">
          <Icon n="fila" size={13} />
          {q.length} na fila · «{q[0].text}» vai na próxima pausa da resposta em andamento, ou logo que ela terminar
        </p>
      )}
      {live && !job && <ToldQueue t={live} retell={retell} />}
      <div className="box" onDragOver={(e) => e.preventDefault()} onDrop={drop}>
        {pics.length > 0 && !job && (
          <div className="thumbs" data-testid="na-caixa">
            {pics.map((p, i) => (
              <span key={p.url.slice(-40) + i} className="thumb">
                <img src={p.url} alt="" />
                <button className="drop" aria-label={`Tirar a imagem ${i + 1}`} onClick={() => setPics((ps) => ps.filter((_, j) => j !== i))}>
                  <Icon n="x" size={11} />
                </button>
              </span>
            ))}
          </div>
        )}
        {recState === 'recording' && (
          <div className="rec-bar" data-testid="gravando">
            <span className="rec-dot" aria-hidden="true" />
            <span className="rec-time">
              Gravando {Math.floor(recSecs / 60)}:{String(recSecs % 60).padStart(2, '0')}
            </span>
            <span className="rec-meter" aria-hidden="true">
              <i style={{ width: `${Math.max(8, Math.round(recLevel * 100))}%` }} />
            </span>
            <button className="primary rec-act" data-testid="transcrever" onClick={() => void finishRec()}>
              Transcrever
            </button>
            <button className="ghost rec-act" data-testid="cancelar-gravacao" onClick={cancelRec}>
              Cancelar <kbd>Esc</kbd>
            </button>
          </div>
        )}
        {recState === 'transcribing' && (
          <div className="rec-bar" data-testid="transcrevendo">
            <span className="spin" aria-hidden="true" />
            <span>Transcrevendo…</span>
          </div>
        )}
        {voiceDone && (
          <p className="voice-done" data-testid="voz-acabou">
            {voiceDone.text}
            <button className="ghost rec-act" onClick={voiceDone.open}>
              Abrir
            </button>
          </p>
        )}
        {(micErr || voiceError) && (
          <p className="voice-err" data-testid="erro-voz">
            {micErr ?? voiceError}
          </p>
        )}
        <textarea ref={inputRef} aria-label="mensagem" placeholder={hint} value={text} rows={1} onChange={(e) => setText(e.target.value)} onKeyDown={key} onPaste={paste} autoFocus />
        <div className="tools">
          {!job && <button className="ghost attach" aria-label="Anexar imagem" title="Anexar imagem (ou cole com Ctrl+V, ou arraste)" onClick={() => file.current?.click()}>
            <Icon n="imagem" size={15} />
          </button>}
          <button
            className={`ghost mic ${recState === 'recording' ? 'on' : ''}`}
            data-testid="mic"
            aria-label={recState === 'recording' ? 'Parar gravação' : 'Falar pelo microfone'}
            aria-pressed={recState === 'recording'}
            title={recState === 'recording' ? 'Parar e transcrever (Ctrl+Shift+M)' : 'Falar pelo microfone (Ctrl+Shift+M)'}
            disabled={recState === 'transcribing'}
            onClick={() => (recState === 'recording' ? void finishRec() : beginRec())}
          >
            <Icon n={recState === 'recording' ? 'parar' : 'microfone'} size={15} />
          </button>
          <input
            ref={file}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            multiple
            hidden
            data-testid="anexar"
            onChange={(e) => {
              void add(e.target.files ?? [])
              e.target.value = ''
            }}
          />
          {!plain && (
            <button className={`toggle ${deep ? 'on' : ''}`} aria-pressed={deep} onClick={() => setDeep(!deep)}>
              <Icon n="fundo" size={13} />A fundo
            </button>
          )}
          {/* No lugar da dica, e não numa linha a mais: a caixa mais alta tiraria o cartão da vista. */}
          <span className={`keys ${!away && why ? 'why' : ''}`} role="status" title={(!away && why) || undefined} data-testid="tecla">
            {away ? (chat.task ? 'reabrindo, envie em instantes' : 'reabrindo, o que você enviar espera por ele') : (why ?? 'Enter envia · Shift+Enter quebra a linha · o chat nunca trava')}
          </span>
          {chat.busy && (
            <button className="ghost" onClick={stop}>
              Parar <kbd>Esc</kbd>
            </button>
          )}
          <button className="primary send" aria-label="Enviar" onClick={go} disabled={!text.trim() && (job || !pics.length)}>
            <Icon n="envio" size={15} />
          </button>
        </div>
      </div>
    </footer>
  )
}

/** Até quantas mensagens à tarefa a fila mostra; o resto vira «+N». */
const TOLD_SHOWN = 4

/** O que o operador disse à tarefa e ela ainda não leu, acima da caixa: cada mensagem com o pé em que
 * está e, enquanto não foi entregue, «editar» e «tirar». Lida, ela sai daqui e fica na linha «você
 * disse» do bloco e do cartão. */
function ToldQueue({ t, retell }: { t: Task; retell: (id: string, n: number, text?: string) => void }) {
  const unread = t.told.filter((m) => m.read === null)
  if (!unread.length) return null
  const shown = unread.slice(-TOLD_SHOWN)
  return (
    <ul className="told" data-testid="dizer-fila">
      {unread.length > shown.length && <li className="t-more">+{unread.length - shown.length} antes</li>}
      {shown.map((m) => (
        <ToldRow key={m.n} m={m} over={ended(t)} save={(text) => retell(t.id, m.n, text)} />
      ))}
    </ul>
  )
}

function ToldRow({ m, over, save }: { m: Told; over: boolean; save: (text?: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  const [cls, say] = toldState(m, over)
  const open = !over && (m.sent === null || m.error !== null)
  if (draft !== null) {
    const done = (keep: boolean) => {
      if (keep && draft.trim()) save(draft)
      setDraft(null)
    }
    return (
      <li className="told-row editing">
        <input
          aria-label="editar a mensagem"
          value={draft}
          autoFocus
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') done(true)
            else if (e.key === 'Escape') done(false)
          }}
        />
        <button className="primary" onClick={() => done(true)}>
          salvar
        </button>
        <button className="ghost" onClick={() => done(false)}>
          cancelar
        </button>
      </li>
    )
  }
  return (
    <li className={`told-row ${cls}`} data-testid={`dito-${m.n}`}>
      <Icon n="fila" size={13} />
      <span className="t-text">{m.text}</span>
      <span className="t-state">{say}</span>
      {open && (
        <>
          <button className="link" onClick={() => setDraft(m.text)}>
            editar
          </button>
          <button className="link dim" onClick={() => save()}>
            tirar
          </button>
        </>
      )}
    </li>
  )
}
