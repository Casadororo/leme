// Toca uma cena no app de verdade: no lugar do núcleo, um processo que só repassa as mensagens deste teste (`Nucleo`),
// e no lugar da mão de quem usa, os mesmos gestos que a página encena.
import { expect, type Page } from '@playwright/test'
import fs from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import readline from 'node:readline'
import type { In } from '../../src/protocol/In'
import type { Out } from '../../src/protocol/Out'
import { launch, removeDir, demoDir } from '../app'
import { installVoiceMocks } from '../voice-mocks'
import { blank, replay, type Item, type Proposal, type Scene, type World } from './engine'
import { IMAGENS } from './imagens'
import { memory, Nucleo, taskId, voice } from './nucleo'

export type Tema = 'claro' | 'escuro'

/** O instante zero de toda cena parada: a mesma hora em toda máquina. */
export const ZERO = new Date(2026, 11, 16, 14, 30).getTime()

const cards = (w: World) => [...w.items, ...w.side].flatMap((i) => (i.k === 'proposal' && i.p.kind !== 'pr' ? [i.p] : []))
const said = (w: World) => [...w.items, ...w.side].filter((i): i is Extract<Item, { k: 'mine' }> => i.k === 'mine')

export class Tocador {
  nucleo = new Nucleo(ZERO, 'claro')
  world = blank()
  private scene: Scene | null = null
  private sock: net.Socket | null = null
  private came: (() => void) | null = null
  /** O id que a tela deu a cada mensagem que os gestos mandaram, na ordem. */
  private lines: string[] = []
  /** O id da mensagem na cena → o que a tela lhe deu. */
  readonly ids = new Map<string, string>()
  /** A mão de quem usa também joga. */
  private hands = true
  private nasce = () => new Nucleo(ZERO, 'claro')

  private constructor(
    readonly page: Page,
    private readonly server: net.Server,
    private readonly finish: () => Promise<void>,
  ) {}

  static async abre(): Promise<Tocador> {
    const demo = demoDir()
    const at = path.join(demo, 'nucleo.sock')
    const bin = path.join(demo, 'nucleo')
    // O núcleo de mentira: um cano entre os tubos do app e este teste.
    fs.writeFileSync(
      bin,
      `#!${process.execPath}\nconst s = require('net').connect(${JSON.stringify(at)})\nprocess.stdin.pipe(s).pipe(process.stdout)\ns.on('error', () => {})\ns.on('close', () => process.exit())\n`,
      { mode: 0o700 },
    )
    let self: Tocador | null = null
    const opening = (s: net.Socket) => s.write(new Nucleo(ZERO, 'claro').open(blank()).map((o) => `${JSON.stringify(o)}\n`).join(''))
    let first: net.Socket | null = null
    const server = net.createServer((s) => {
      s.on('error', () => {})
      if (self) self.connected(s)
      else opening((first = s))
    })
    await new Promise<void>((r) => server.listen(at, r))
    const app = await launch({ demo, env: { LEME_BIN: bin } })
    await app.page.addInitScript(installVoiceMocks)
    self = new Tocador(app.page, server, async () => {
      await app.close()
      server.close()
      await removeDir(demo)
    })
    self.connected(first!)
    return self
  }

  fecha = () => this.finish()

  private connected(s: net.Socket) {
    this.sock = s
    readline.createInterface({ input: s }).on('line', (l) => this.sock === s && this.heard(JSON.parse(l) as In))
    this.came?.()
  }

  private send(outs: Out[]) {
    if (outs.length) this.sock!.write(outs.map((o) => `${JSON.stringify(o)}\n`).join(''))
  }

  /** O que a tela pede e o núcleo responde na hora. O que uma decisão causa vem do roteiro (`step`). */
  private heard(i: In) {
    const w = this.world
    if (i.t === 'line' && i.id) {
      this.lines.push(i.id)
      this.send([{ t: 'got', id: i.id }])
    } else if ((i as { t: string }).t === 'open') {
      // A ficha: só o núcleo que já a tem conhece estas mensagens.
      const { id } = i as unknown as { id: string | null }
      const t = Object.values(w.tasks).find((x) => taskId(x) === id)
      const task = t && { id, kind: t.kind, title: t.title, state: t.state, question: t.brief ?? t.title, text: t.result ?? '', back: '' }
      this.send([{ t: 'side', id: id ?? '', task: task ?? null, note: null } as unknown as Out, ...(id ? [{ t: 'talk', id, items: [] } as Out] : [])])
    } else if (i.t === 'start') this.sock!.destroy()
    else if (i.t === 'voicecheck') this.send([{ t: 'voicestatus', status: voice(w), asked: i.id } as Out])
    else if (i.t === 'image') this.send([{ t: 'image', id: i.id, data: IMAGENS[i.id]?.url ?? '' }])
    else if (i.t === 'memory') this.send([{ t: 'memory', memory: memory(w.facts, i.query, i.refs) }])
    else if (i.t === 'invalid') {
      const f = w.facts.find((x) => Number(x.id.replace(/\D/g, '')) === Number(i.memo.id))
      if (f) f.gone = !i.back
      this.send([{ t: 'memory', memory: memory(w.facts, '', [i.memo]) }])
    }
  }

  /** Põe a cena no começo, com a conversa de antes já na tela. `hands: false`: sem os gestos, só o que o núcleo manda. */
  async cena(scene: Scene, o: { tema?: Tema; zero?: number; hands?: boolean } = {}) {
    const zero = o.zero ?? ZERO
    this.scene = scene
    this.hands = o.hands ?? true
    this.nasce = () => new Nucleo(zero, o.tema ?? 'claro')
    this.nucleo = this.nasce()
    this.world = replay(scene, 0)
    this.lines = []
    this.ids.clear()
    // O app só esquece a conversa de antes com um núcleo novo; o que a tela guardou por conta dela sai com a página.
    await this.renasce(() => this.sock?.destroy())
    this.send(this.nucleo.open(this.world))
    if (o.zero === undefined) await this.page.clock.setFixedTime(ZERO)
    await this.page.reload()
    await this.page.getByTestId('link').getByText('ligado', { exact: true }).waitFor()
    await this.page.emulateMedia({ colorScheme: o.tema === 'escuro' ? 'dark' : 'light' })
  }

  /** O núcleo sai, e o app o sobe de novo. */
  private async renasce(sai: () => unknown) {
    const again = new Promise<void>((r) => (this.came = r))
    await sai()
    await Promise.race([again, new Promise((_, no) => setTimeout(() => no(new Error('o app não subiu o núcleo de novo em 10 s')), 10_000))])
    this.came = null
  }

  /** Leva a cena até o segundo `t` de uma vez, na ordem do roteiro, com a hora parada nele. */
  async ate(t: number) {
    await this.page.clock.setFixedTime(ZERO + t * 1000)
    const times = new Set(this.scene!.events.map((e) => e.at).filter((x) => x > this.world.t && x < t))
    for (const x of [...times].sort((a, b) => a - b)) await this.passo(x)
    await this.passo(t)
  }

  /** Um instante do roteiro: os gestos que vêm antes do que o núcleo diz, o que ele diz, e os que vêm depois. */
  async passo(t: number) {
    const a = this.world
    const b = replay(this.scene!, t)
    if (this.hands) await this.antes(a, b)
    this.world = b
    // A tela dá os seus ids às mensagens que os gestos mandam; o núcleo responde com eles.
    const id = <T extends string | null | undefined>(x: T) => (x ? (this.ids.get(x) ?? x) : x) as T
    this.send(
      this.nucleo.step(b).map((o): Out => {
        if (o.t === 'mine') return { ...o, id: id(o.id) }
        if (o.t === 'fate') return { ...o, id: id(o.id) }
        if (o.t === 'answers') return { ...o, id: id(o.id) }
        if (o.t === 'proposal') return { ...o, from: id(o.from) }
        if (o.t === 'task') return { ...o, task: { ...o.task, from: id(o.task.from) } }
        if (o.t === 'agenda') return { ...o, items: o.items.map((x) => ({ ...x, from: id(x.from) })) }
        if (o.t === 'queue') return { ...o, items: o.items.map((q) => ({ ...q, id: id(q.id) })) }
        return o
      }),
    )
    if (this.hands) await this.depois(a, b)
  }

  private click = (css: string, text?: string) =>
    this.page
      .locator(css, text === undefined ? undefined : { hasText: new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`) })
      .last()
      .evaluate((el) => (el as HTMLElement).click())

  private card = (p: Proposal) => `[data-testid="proposta-${p.id.replace(/\D/g, '')}"]`

  private async antes(a: World, b: World) {
    const { page } = this
    if (a.drawer !== b.drawer) await this.click(`button[aria-label="${b.drawer ? 'alargar' : 'estreitar'} a barra"]`)
    for (const k of b.attached.slice(a.attached.length)) await this.anexa(k)
    if (b.fundo && !a.fundo) await this.click('.fundo-b')
    const box = page.locator(a.opened ? '.ficha .caixa-dentro textarea' : 'textarea[aria-label=mensagem]')
    // A fala transcrita chega inteira na caixa: não se digita de novo.
    if (b.composer && b.composer !== a.composer && !(await this.spoken(a, b))) await box.fill(b.composer)
    if (a.composer && !b.composer) {
      const news = said(b).filter((m) => !said(a).some((x) => x.id === m.id))
      const n = this.lines.length
      await box.press('Enter')
      if (news.length && !a.opened) {
        await expect.poll(() => this.lines.length).toBeGreaterThan(n)
        this.ids.set(news[0].id, this.lines.at(-1)!)
      }
    }
    for (const p of cards(a)) {
      const q = cards(b).find((x) => x.id === p.id)
      if (!q) continue
      const css = this.card(p)
      if (!p.ui.picking && q.ui.picking) await this.click(`${css} .acoes button`, 'Trocar quadro')
      if (p.ui.picking && !q.ui.picking) {
        // Os quadros numa lista, ou o campo em que se escreve o nome.
        if (await page.locator(`${css} input.troca`).count()) {
          await page.locator(`${css} input.troca`).fill(q.to)
          await this.click(`${css} .acoes button`, 'Trocar')
        } else await this.click(`${css} button`, q.to)
      }
      if (!p.ui.editing && q.ui.editing) await this.click(`${css} .acoes button`, 'Editar')
      if (q.ui.editing && q.ui.draft !== undefined && q.ui.draft !== p.ui.draft) await page.locator(`${css} textarea`).fill(q.ui.draft)
      if (p.ui.editing && !q.ui.editing) await this.click(`${css} .acoes button`, 'Guardar o texto')
      if (q.ui.typed && q.ui.typed !== p.ui.typed) await page.locator(`${css} [aria-label="nome do alvo"]`).fill(q.ui.typed)
      if (p.status === 'pendente' && q.status !== 'pendente' && q.status !== 'expirado') await (q.status === 'recusado' ? this.click(`${css} .acoes button`, 'Recusar') : this.click(`${css} .acoes .primary`))
    }
    for (const t of Object.values(b.tasks)) {
      const q = a.tasks[t.id]?.question
      if (q && !q.answer && t.question?.answer) await this.click('.pergunta .acoes button', t.question.answer)
    }
    for (const f of b.facts) if (f.gone && !a.facts.find((x) => x.id === f.id)?.gone) await this.click(`[data-testid="fato-${f.id.replace(/\D/g, '')}"] button`)
    // O primeiro uso: só na tela que já o tem.
    const oi = page.getByTestId('primeiro-uso')
    if (a.items.some((i) => i.k === 'welcome') && (await oi.count())) {
      // A que está parada há meses o núcleo já traz desmarcada.
      for (const [i, f] of b.folders.entries()) if (f.on !== a.folders[i]?.on) await oi.locator('li').filter({ hasText: f.path }).locator('input').evaluate((el, on) => void ((el as HTMLInputElement).checked !== on && (el as HTMLElement).click()), f.on)
      if (!b.items.some((i) => i.k === 'welcome')) {
        // Com as pastas gravadas, o núcleo sai e nasce de novo já com elas, sem a oferta.
        await this.renasce(() => this.click('[data-testid=primeiro-uso] button', 'Começar'))
        this.nucleo = this.nasce()
        this.send(this.nucleo.open(b))
      }
    }
    if (a.memory && !b.memory) await page.keyboard.press('Escape')
    if (b.voice?.state === 'baixando' && a.voice?.state !== 'baixando') await this.click('[data-testid=modal-voz] button', 'Baixar e instalar')
    if (b.voice?.state === 'transcrevendo' && a.voice?.state !== 'transcrevendo') await this.click('[data-testid=transcrever]')
  }

  private async depois(a: World, b: World) {
    if (a.opened !== b.opened) {
      if (b.opened) await this.click(`[data-testid="tarefa-${taskId(b.tasks[b.opened])}"] .cobre`)
      else await this.page.keyboard.press('Escape')
      await expect(this.page.getByTestId('ficha')).toHaveCount(b.opened ? 1 : 0)
    }
    if (b.memory && !a.memory) await this.click('[data-testid=lembrou]')
    if (b.voice?.state === 'precisa' && a.voice?.state !== 'precisa') await this.click('[data-testid=mic]')
    if (b.voice?.state === 'gravando' && a.voice?.state !== 'gravando') await this.click('[data-testid=modal-voz] button', 'Gravar agora')
  }

  /** O texto da caixa é o que se ditou: a primeira palavra traz a transcrição inteira. */
  private async spoken(a: World, b: World): Promise<boolean> {
    const text = said(replay(this.scene!, this.scene!.end)).find((m) => m.spoken)?.text
    if (!text?.startsWith(b.composer)) return false
    if (a.voice) this.send([{ t: 'transcript', text, error: null } as Out])
    return true
  }

  private async anexa(k: string) {
    const png = await this.page.evaluate(async (url) => {
      const img = new Image()
      img.src = url
      await img.decode()
      const c = document.createElement('canvas')
      ;[c.width, c.height] = [img.naturalWidth * 2, img.naturalHeight * 2]
      c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height)
      return c.toDataURL('image/png').split(',')[1]
    }, IMAGENS[k].url)
    await this.page.getByTestId('anexar').setInputFiles({ name: `${k}.png`, mimeType: 'image/png', buffer: Buffer.from(png, 'base64') })
  }
}
