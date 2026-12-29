// A janela do leme: a barra do seu trabalho, a folha da conversa, a ficha ao lado dela e os painéis por cima. Aqui se
// liga o núcleo à tela (o que chega vai ao estado, o que se faz vai a ele) e se decide o que está aberto; cada peça
// desenha a si mesma.
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'react'
import { early, empty, heard, keyFor, nextCard, ofTask, step, talkItems, type Known } from './chat'
import Composer, { SideBox } from './Composer'
import { connect, type AppInfo, type Core, type Link } from './core'
import { uncovered } from './focus'
import MemoryView from './MemoryView'
import Mover from './Mover'
import { notifier, type Goto } from './notify'
import { ASKS } from './pieces'
import type { Ears } from './Dictation'
import { Began, FirstUse } from './FirstUse'
import { arrived, asking } from './pictures'
import type { Choice } from './protocol/Choice'
import type { In } from './protocol/In'
import type { Memo } from './protocol/Memo'
import type { Pasted } from './protocol/Pasted'
import type { Settings } from './protocol/Settings'
import type { Task } from './protocol/Task'
import QuickSettings from './QuickSettings'
import { inView, useReading } from './reading'
import SettingsView from './SettingsView'
import Sheet from './Sheet'
import Sidebar, { Bar, type Side } from './Sidebar'
import { listener } from './sound'
import { Answering, Asked, Mine, resetTalk, Rows, useRows, type Does } from './Talk'
import { asked } from './tasks'
import UpdateDialog, { stopping, updateButton } from './Update'
import { useVoice } from './useVoice'
import VoiceCard from './VoiceCard'
import WaitingPanel from './WaitingPanel'

/** Abaixo disto a ficha e a barra larga passam por cima da conversa (o mesmo corte do CSS). */
const NARROW = 1000

export default function App() {
  const [chat, dispatch] = useReducer(step, empty)
  const chatNow = useRef(chat)
  chatNow.current = chat
  const [link, setLink] = useState<Link>('abrindo')
  const linkNow = useRef(link)
  linkNow.current = link
  const [app, setApp] = useState<AppInfo | null>(null)
  const core = useRef<Core | null>(null)
  const settings = useRef<Settings | null>(null)
  settings.current = chat.settings
  const voice = useVoice(core, settings)

  // O que está aberto: a ficha de uma tarefa, a barra larga, um painel, a tela inteira de configurações.
  const [sheet, setSheet] = useState<string | null>(null)
  const sheetNow = useRef(sheet)
  sheetNow.current = sheet
  const [wide, setWide] = useState(false)
  const [panel, setPanel] = useState<Side | null>(null)
  const panelNow = useRef(panel)
  panelNow.current = panel
  const [setting, setSetting] = useState(false)
  const [updating, setUpdating] = useState(false)
  /** Quantas pastas a pessoa escolheu no primeiro uso, nesta janela: valem quando o núcleo volta com elas. O que ele recusa não
   * o religa. */
  const [began, setBegan] = useState(0)
  const chosen = useRef(0)
  // A memória: as lembranças da resposta, se veio do «lembrou N» dela, e a última lista que o núcleo mandou.
  const [refs, setRefs] = useState<Memo[] | null>(null)
  const [memory, setMemory] = useState<Known>({})
  const held = useRef<(() => boolean) | null>(null)

  // Por que a última tecla não decidiu o cartão, sob a caixa de onde ela veio, por uns segundos.
  const [why, setWhy] = useState<{ text: string; side: boolean } | null>(null)
  useEffect(() => {
    if (!why) return
    const t = setTimeout(() => setWhy(null), 4000)
    return () => clearTimeout(t)
  }, [why])

  // Trocas mandadas que o núcleo ainda não devolveu. Ele devolve na ordem; a devolução de uma troca antiga, chegando
  // depois de a tela já ter feito outra, desfaria a mais nova: só a devolução da última vale.
  const unsaved = useRef(0)
  // O alvo de um clique na barra ou numa notificação, até a tela o mostrar.
  const [want, setWant] = useState<Goto | null>(null)
  // O que se enviou com o núcleo abrindo: espera por ele à vista.
  const [waits, setWaits] = useState<{ id: string; text: string }[]>([])
  const live = useRef(false) // o que o núcleo manda já é novo, e não a conversa de antes
  // As peças só se movem pelo que é novo: a conversa de antes aparece de uma vez.
  const [lively, setLively] = useState(false)
  useEffect(() => {
    const ear = listener(
      () => settings.current,
      notifier(
        () => settings.current,
        (n) => core.current?.notify(n),
      ),
      () => sheetNow.current,
    )
    // O núcleo que transcrevia morreu com o áudio.
    const deaf = () => voice.onTranscript.current?.('', 'o leme religou e perdeu esta gravação: grave de novo')
    const c = connect({
      out: (o) => {
        if (o.t === 'image') return arrived(o.id, o.data)
        if (o.t === 'memory') return setMemory((k) => heard(k, o.memory))
        if (voice.hear(o)) return
        if (o.t === 'settings' && unsaved.current > 0 && --unsaved.current > 0) return
        ear.hear(o)
        dispatch(o)
        // Com as pastas ainda por escolher, o «Começar» de antes não valeu.
        if (o.t === 'welcome' && o.first) {
          chosen.current = 0
          setBegan(0)
        }
        // A mensagem que esperava sai da espera no mesmo quadro em que entra na conversa; a que não entra (um comando,
        // uma imagem recusada), quando o núcleo diz que a tratou.
        if (o.t === 'mine' || o.t === 'got') setWaits((h) => (h.some((x) => x.id === o.id) ? h.filter((x) => x.id !== o.id) : h))
      },
      link: (l) => {
        if (l === 'religando') {
          live.current = false // o que se envia agora espera o núcleo que sobe
          deaf()
        }
        setLink(l)
      },
      fresh: () => {
        deaf() // o que se mandou transcrever com o núcleo caído também se perdeu
        live.current = false
        setLively(false)
        resetTalk()
        unsaved.current = 0
        ear.fresh()
        dispatch({ t: 'fresh' })
        if (chosen.current) setBegan(chosen.current)
        chosen.current = 0
      },
      live: () => {
        live.current = true
        setLively(true)
        ear.live()
        // O núcleo novo não sabe que ficha está aberta.
        if (sheetNow.current) c.send({ t: 'open', id: sheetNow.current })
      },
      app: setApp,
      // O atalho do sistema trouxe a janela: fecha o que está por cima e põe o cursor na caixa.
      show: () => {
        document.querySelectorAll<HTMLDialogElement>('dialog[open]').forEach((d) => d.close())
        document.querySelector<HTMLTextAreaElement>('textarea[aria-label=mensagem]')?.focus()
      },
      goto: setWant,
    })
    core.current = c
    // A janela recarregada no meio de uma gravação não deixa o motor de voz carregado.
    c.send({ t: 'listen', on: false })
    asking((id) => c.send({ t: 'image', id }))
    return c.close
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  // Cada troca vai ao núcleo, que grava e devolve; a tela já mostra a nova.
  const change = useCallback((s: Settings) => {
    dispatch({ t: 'settings', settings: s })
    unsaved.current++
    core.current?.send({ t: 'settings', settings: s })
  }, [])
  const patchVoice = useCallback((part: Partial<Settings['voice']>) => settings.current && change({ ...settings.current, voice: { ...settings.current.voice, ...part } }), [change])
  // `false`: o núcleo está religando, e não há quem guarde a resposta ou a mudança (a faixa sobre a caixa diz).
  const tell = useCallback((i: In): boolean => {
    if (linkNow.current === 'religando') return false
    core.current?.send(i)
    return true
  }, [])

  // Fechado o que estava por cima (a barra larga também), o que ele cobria aparece agora: um cartão que chegou embaixo ainda
  // não foi lido, e a tecla espera como na chegada dele.
  useEffect(() => {
    const on = () => dispatch({ t: 'hold', now: Date.now() })
    addEventListener('descoberto', on)
    return () => removeEventListener('descoberto', on)
  }, [])
  useEffect(uncovered, [wide])

  const openSheet = useCallback((id: string | null) => {
    if (id === sheetNow.current) return
    // Um cartão da ficha em edição a segura: fechá-la perderia o que se escreveu.
    const draft = document.querySelector<HTMLElement>('.ficha [data-edicao]')
    if (draft) {
      setWhy({ text: 'salve ou cancele a edição antes', side: true })
      return draft.focus()
    }
    setSheet(id)
    // O cartão dela que ainda espera volta à conversa. O núcleo não responde a um fechar.
    if (!id) dispatch({ t: 'side', id: '', task: null, note: null })
    if (id) setPanel((p) => (p === 'config' ? null : p))
    if (id && innerWidth <= NARROW) setWide(false)
    core.current?.send({ t: 'open', id })
  }, [])
  /** Um painel por vez; o mesmo botão o fecha. Com um cartão da memória editado e não salvo, ela fica e diz por quê. */
  const show = useCallback(
    (p: Side | null, memos: Memo[] | null = null) => {
      const now = panelNow.current
      const to = p === now && !memos ? null : p
      if (now === 'memoria' && held.current?.()) return
      setPanel(to)
      if (to !== 'memoria') return
      setMemory({})
      setRefs(memos)
      openSheet(null)
    },
    [openSheet],
  )
  const recall = useCallback((memos: Memo[]) => show('memoria', memos), [show])
  const ask = useCallback((query: string, memos?: Memo[]) => core.current?.send({ t: 'memory', query, refs: memos }), [])
  const invalid = useCallback((memo: Memo, back: boolean) => core.current?.send({ t: 'invalid', memo, back }), [])
  const card = useCallback((ws: string, text: string, base: string) => core.current?.send({ t: 'card', ws, text, base }), [])

  // O clique já se vê na tela (`tap`) antes de o núcleo responder; a tecla faz o mesmo.
  const decide = useCallback((id: number, choice: Choice, text?: string, enter?: boolean) => {
    if (choice !== 'edit' && choice !== 'board') dispatch({ t: 'tap', id, choice: choice === 'once' ? 'approve' : choice, now: Date.now() })
    core.current?.send({ t: 'decide', id, choice, text, enter })
  }, [])
  // Quem para quer que pare na hora: o texto congela no clique, e o núcleo confirma em seguida.
  const stop = useCallback(() => {
    dispatch({ t: 'halt' })
    core.current?.send({ t: 'stop' })
  }, [])

  const halt = useCallback((ws: string) => {
    const { answers, items } = chatNow.current
    // A resposta que chegou tarde fica embaixo da citação: o núcleo conhece a mensagem.
    const cite = items.find((it) => it.k === 'cite' && it.id === answers[ws])
    const id = cite?.k === 'cite' ? cite.of : answers[ws]
    if (!id) return
    dispatch({ t: 'halt', ws })
    core.current?.send({ t: 'halt', id })
  }, [])

  // `false` diz a quem enviou que o texto fica na caixa, com o motivo embaixo: a tecla não valeu, ou o núcleo está
  // religando. `task`: a caixa da ficha, que fala com aquela tarefa.
  const jump = useRef(() => {})
  const say = useCallback(
    (text: string, images: Pasted[] = [], task?: string, click?: boolean): boolean => {
      // As teclas da caixa (Enter vazio, `x`, `e`, a troca, o nome de um T3) decidem o cartão que as mostra, sempre pelo id
      // dele: o núcleo não escolhe cartão nenhum pelo app. Como um cartão espera por quantas mensagens vierem, só vale o
      // que está à vista: fora dela, a tecla leva até ele, e a seguinte decide.
      const p = images.length ? null : nextCard(chatNow.current, task)
      const key = p && keyFor(p, text)
      // A mensagem da conversa espera o núcleo que sobe. A tecla de um cartão e o que se diz a um trabalho, não.
      if (linkNow.current === 'religando' && (key || task)) return false
      if (p && key) {
        const now = Date.now()
        const at = inView(`[data-testid="proposta-${p.id}"]`)
        const seen = at === 'inteiro'
        if (at === 'longe') setWant({ k: 'card', id: String(p.id) })
        // O que se escreve no cartão só vale depois de salvo: decidir agora mandaria o texto de antes.
        const draft = document.querySelector<HTMLElement>(`.column [data-testid="proposta-${p.id}"] [data-edicao]`)
        const text4 = draft ? 'salve ou cancele a edição antes' : at === 'coberto' ? 'algo cobre o cartão que espera: feche-o para ler e decidir' : early(chatNow.current, now) ? 'o cartão acabou de aparecer: leia e tecle de novo' : !seen ? 'este cartão ainda espera a sua decisão: tecle de novo para decidir' : null
        setWhy(text4 ? { text: text4, side: !!task } : null)
        if (text4) {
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
      if (task) {
        core.current?.send({ t: 'line', text, task })
        return true
      }
      jump.current()
      if (text.trim() === '/parar') dispatch({ t: 'halt' })
      // Se o núcleo cair antes de atender a mensagem, o processo principal a manda ao seguinte.
      const id = crypto.randomUUID()
      // O comando que um botão escreve não é fala dele: na espera, como na conversa, só a pergunta do «A fundo».
      const shown = !click ? text.trim() : /^\/fundo( |$)/.test(text) ? text.slice(6).trim() : null
      if (!live.current && shown !== null) {
        const n = images.length
        setWaits((h) => [...h, { id, text: shown || (n === 1 ? '1 imagem' : `${n} imagens`) }])
      }
      core.current?.send(images.length ? { t: 'line', text, images, id, click } : { t: 'line', text, id, click })
      return true
    },
    [decide],
  )
  /** Uma linha da caixa ou de um botão (`click`). A de abrir uma tarefa abre a ficha, e a conversa fica. */
  const send = useCallback(
    (line: string, images?: Pasted[], click?: boolean): boolean => {
      const id = /^\/abrir (\S+)$/.exec(line.trim())?.[1]
      if (!id) return say(line, images, undefined, click)
      openSheet(id)
      return true
    },
    [say, openSheet],
  )
  /** A linha que o núcleo escreveu num botão. */
  const press = useCallback((line: string) => send(line, [], true), [send])
  const dismiss = useCallback((id: string) => tell({ t: 'dismiss', id }), [tell])
  const again = useCallback((id: string) => tell({ t: 'again', id }), [tell])
  const answer = useCallback((id: string, text: string) => tell({ t: 'answer', id, text }), [tell])
  const next = useCallback((id: string, text: string) => tell({ t: 'next', id, text }), [tell])
  // Edita (com texto) ou tira (sem) a mensagem que a tarefa ainda não leu.
  const retell = useCallback((id: string, n: number, text?: string) => tell({ t: 'told', id, n, text }), [tell])

  /** O Esc faz uma coisa por vez, a de cima primeiro: fecha o que está aberto, apaga o que se escreve na caixa ou, sem
   * nada disso, para a resposta. O `<dialog>`, o menu e a peça em edição fecham sozinhos. */
  const clear = useRef<(() => boolean) | null>(null)
  const ears = useRef<Ears>({})
  useEffect(() => {
    const escape = (e: globalThis.KeyboardEvent) => {
      if (e.defaultPrevented || document.querySelector('dialog[open], [popover]:popover-open')) return
      const field = e.target instanceof HTMLElement && e.target.matches('input, textarea') ? e.target : null
      if (voice.asked) voice.close()
      else if (panelNow.current) show(null)
      else if (sheetNow.current) openSheet(null)
      else if (wide) setWide(false)
      else if (field && field.ariaLabel !== 'mensagem') field.blur()
      else if (!(field && clear.current?.()) && chatNow.current.busy) stop()
    }
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') return escape(e)
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return
      const m = e.code === 'KeyM' || e.key.toLowerCase() === 'm'
      if (e.key === ',') show('config')
      else if (e.key.toLowerCase() === 'b') setWide((w) => !w)
      else if (m && e.shiftKey) {
        // Com o cursor na ficha, dita para ela.
        const { on, side, main } = ears.current
        ;(on ?? (document.activeElement?.closest('.ficha') && side) ?? main)?.()
      }
      else if (m) show('memoria')
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [wide, show, openSheet, stop, voice.asked, voice.close])

  const does = useMemo<Does>(() => ({ decide, halt, send: press, go: setWant, recall, invalid, answer, next, dismiss, again, retell: (n, text) => !!sheetNow.current && retell(sheetNow.current, n, text) }), [decide, halt, press, recall, invalid, answer, next, dismiss, again, retell])

  // A conversa principal, e a da tarefa aberta ao lado.
  const rows = useRows(chat.items, chat.tasks)
  const talk = sheet ? chat.talks[sheet] : undefined
  const sideOf = sheet ? chat.sides[sheet] : undefined
  const sideItems = useMemo(() => (sheet ? [...talkItems(sheet, talk ?? [], chat.fresh), ...(sideOf ?? [])] : []), [sheet, talk, sideOf, chat.fresh])
  const sideRows = useRows(sideItems, chat.tasks)
  const side = chat.side?.id === sheet ? chat.side : null
  // Ao religar, a tarefa some até o núcleo mandá-la de novo: a ficha fica como estava, com o foco e o que se escreve nela.
  const shown = useRef<Task>(undefined)
  const t = sheet ? (chat.tasks[sheet] ?? side?.task?.task ?? (!side && shown.current?.id === sheet ? shown.current : undefined)) : undefined
  shown.current = t
  // O que o núcleo não abriu, e a tela não conhece, não vira ficha: o motivo vai sob a caixa.
  useEffect(() => {
    // Ao religar, o núcleo abre a ficha antes de mandar a tarefa: ela só fecha se ele disse que não abriu.
    if (!sheet || t || !side || side.task) return
    if (side.note) setWhy({ text: side.note, side: false })
    openSheet(null)
  }, [sheet, t, side, openSheet])

  const reading = useReading(chat.settings?.reading ?? 'no-fim', chat.items, rows.keys, rows.said + Object.keys({ ...chat.live, ...chat.partial }).filter((ws) => !ofTask(ws)).length, chat.partial, chat.live)
  jump.current = reading.sent

  // Leva ao que espera: a pergunta, o cartão, o pedido ou o fim de uma tarefa. O que não está na conversa (o app reabriu,
  // ou ela foi limpa) está na ficha.
  useEffect(() => {
    if (!want) return
    const home = want.k === 'card' ? Object.keys(chat.sides).find((x) => chat.sides[x].some((it) => it.k === 'card' && String(it.p.id) === want.id)) : undefined
    if (home && sheet !== home) return openSheet(home)
    const id = { card: `proposta-${want.id}`, question: `pergunta-${rows.lastAsk.get(want.id)}`, request: `pedido-${want.id}` }[want.k as string] ?? (chat.tasks[want.id]?.proposal ? `proposta-${chat.tasks[want.id].proposal}` : `bloco-${want.id}`)
    const el = document.querySelector<HTMLElement>(want.k === 'mine' ? `.column [data-m="${want.id}"]` : `.column [data-testid="${id}"]`)
    if (el) {
      // Na janela estreita a ficha cobre a conversa.
      if (sheet && !home && innerWidth <= NARROW) openSheet(null)
      if (innerWidth <= NARROW) setWide(false)
      el.scrollIntoView({ block: 'center' })
      el.toggleAttribute('data-achei', true)
      setTimeout(() => el.toggleAttribute('data-achei', false), 1200)
    } else if (reading.from) return reading.all()
    else if (chat.tasks[want.id]) openSheet(want.id)
    setWant(null)
  }, [want, rows.lastAsk, sheet, chat.sides, chat.tasks, openSheet, reading.from, reading.all])
  /** Um card, uma mensagem ou um merge não tem ficha: o clique leva ao que ele criou, ou ao cartão. */
  const openTask = useCallback(
    (x: Task) => {
      if (x.proposal && !x.link) setWant({ k: 'task', id: x.id })
      else if (x.open || x.kind === 'trabalho' || x.kind === 'pesquisa') openSheet(sheetNow.current === x.id ? null : x.id)
      else if (x.link) window.open(x.link.url, '_blank', 'noreferrer')
      else setWant({ k: 'task', id: x.id })
    },
    [openSheet],
  )

  // Sem rede, o núcleo guarda as mensagens e as manda na volta: a tela é quem vê a rede da máquina cair.
  useEffect(() => {
    if (link !== 'ligado') return
    const net = () => core.current?.send({ t: 'online', on: navigator.onLine })
    if (!navigator.onLine) net()
    addEventListener('online', net)
    addEventListener('offline', net)
    return () => (removeEventListener('online', net), removeEventListener('offline', net))
  }, [link])

  const needs = asked(chat)
  const acting = Object.values(chat.tasks).some((x) => x.state === 'rodando' && x.kind !== 'trabalho' && x.kind !== 'pesquisa')
  const waiting = new Map(chat.asking.map((a) => [a.id, a]))
  // O pedido que espera uma resposta e já não está na conversa volta no começo dela, onde o mais antigo fica.
  const older = chat.asking.filter((a) => !chat.items.some((it) => it.k === 'mine' && it.id === a.id))
  const drafts = useRef<Record<string, string>>({})
  const close = () => show(null)
  // Nas configurações, que cobrem a janela, o cartão aparece nelas.
  const motor = voice.asked && voice.status && <VoiceCard status={voice.status} then={voice.asked.then} install={voice.install} close={voice.close} />
  const body = (
    <Mover className="corpo" step={[chat.moves, sheet, panel, wide, link, waits.length, !!motor].join()} still={!lively} settle={reading.settle}>
      <Sidebar
        tasks={chat.tasks}
        needs={needs}
        agenda={chat.agenda}
        analyses={chat.analyses}
        prs={chat.waiting.length}
        pulls={chat.prs.length > 0}
        idle={chat.busy ? 'Respondendo na conversa.' : acting ? 'Fazendo o que você aprovou.' : 'Nenhum trabalho em andamento.'}
        update={updateButton(app?.update, () => setUpdating(true))}
        opened={sheet}
        wide={wide}
        panel={panel}
        show={show}
        open={openTask}
        go={setWant}
        send={press}
        dismiss={dismiss}
      />
      <span className="sr-only" role="status" data-testid="link">
        {link}
      </span>
      <span className="sr-only" role="status" data-testid="aviso-contador">
        {needs.length > 0 && `${needs.length} ${needs.length === 1 ? 'precisa' : 'precisam'} de você`}
      </span>
      <div className="folha" data-m="folha">
        <main className="meio">
          <div className="talk" ref={reading.talk} onScroll={reading.scroll} onKeyDown={reading.home} data-rola tabIndex={-1}>
            <div className="column">
              {chat.first ? <FirstUse first={chat.first} off={link !== 'ligado'} pick={() => tell({ t: 'pick' })} start={(folders) => tell({ t: 'start', folders }) && (chosen.current = folders.length)} /> : link === 'ligado' && began > 0 && <Began n={began} />}
              {older.map((a) => (
                <Mine key={a.id} text={a.text}>
                  <Asked a={a} dismiss={dismiss} />
                </Mine>
              ))}
              <Rows rows={rows} from={reading.from} going={{ chat }} tasks={chat.tasks} opened={sheet} keyCard={nextCard(chat)} asked={waiting} does={does} live={lively} />
              {waits.map(({ id, text }) => (
                <Mine key={id} text={text} held />
              ))}
            </div>
            {reading.news > 0 && (
              <button className="novas" data-testid="novas" onClick={reading.toEnd}>
                {reading.news} {reading.news === 1 ? 'nova' : 'novas'} ↓
              </button>
            )}
          </div>
          <Composer
            chat={chat}
            motor={!setting && motor}
            strip={link === 'abrindo' ? 'Abrindo a conversa.' : link === 'religando' ? 'Religando. O que você escrever fica guardado.' : null}
            send={send}
            why={why && !why.side ? why.text : null}
            stop={stop}
            clear={clear}
            voice={voice}
            ears={ears}
          />
        </main>
        {t && (
          <Sheet
            key={t.id}
            t={t}
            next={next}
            opened={side?.task ?? null}
            note={side?.note ?? null}
            ask={(t.kind === 'trabalho' || t.state === ASKS || !!talk?.length) && <Answering t={t} talk={talk ?? []} answer={answer} />}
            talk={
              <Rows rows={sideRows} going={{ chat, only: t.id }} tasks={chat.tasks} keyCard={nextCard(chat, t.id)} asked={waiting} does={does} live={lively} />
            }
            talked={sideItems.length > 0}
            box={
              side?.task && (
                <SideBox
                  chat={chat}
                  t={t}
                  off={side.note !== null}
                  why={link === 'religando' ? 'reabrindo, envie em instantes' : why?.side ? why.text : null}
                  drafts={drafts.current}
                  send={(text) => say(text, [], t.id)}
                  retell={retell}
                  voice={voice}
                  ears={ears}
                />
              )
            }
            close={() => openSheet(null)}
            stop={press}
          />
        )}
      </div>
      {panel === 'memoria' && <MemoryView known={memory} refs={refs} ask={ask} invalid={invalid} card={card} close={close} held={held} />}
      {panel === 'prs' && <WaitingPanel items={chat.waiting} prs={chat.prs} at={chat.prsAt} close={close} />}
      {panel === 'config' && chat.settings && (
        <QuickSettings
          s={chat.settings}
          change={change}
          patchVoice={patchVoice}
          withVoice={voice.withVoice}
          all={() => {
            show(null)
            setSetting(true)
          }}
          close={close}
        />
      )}
      {setting && chat.settings && (
        <SettingsView
          s={chat.settings}
          agy={chat.agy}
          app={app}
          motor={motor}
          voiceStatus={voice.status}
          withVoice={voice.withVoice}
          refreshVoice={voice.refresh}
          patchVoice={patchVoice}
          change={change}
          rules={chat.rules}
          changeRule={(c) => core.current?.send({ t: 'rule', change: c })}
          openUpdate={() => setUpdating(true)}
          close={() => setSetting(false)}
        />
      )}
      {updating && chat.settings && (
        <UpdateDialog
          app={app}
          auto={chat.settings.auto_update}
          flip={(auto_update) => chat.settings && change({ ...chat.settings, auto_update })}
          act={(a) => core.current?.update(a)}
          stops={stopping(chat.busy, Object.values(chat.tasks), chat.analyses)}
          close={() => setUpdating(false)}
        />
      )}
    </Mover>
  )
  return (
    <>
      <Bar front={chat.front} links={chat.links} thinking={chat.busy || acting} wide={wide} widen={() => setWide(!wide)} send={press} />
      {body}
    </>
  )
}
