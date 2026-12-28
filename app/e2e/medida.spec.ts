// A medida das animações: um trace do Chromium por movimento, com a conversa curta e com 300 mensagens, com a CPU
// inteira e 4× mais lenta. Só roda quando se pede:
//   LEME_MEDIDA=<pasta> npx playwright test medida
// `LEME_CENAS=barra,ficha` escolhe um pedaço. Sem tela não há placa de vídeo nem 100 Hz: o que a medida diz é quanto
// cada quadro custa à linha principal (o que trava o movimento), e não o que o compositor desenha.
import { test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir, tell } from './app'
import { seedLongAsk } from './longo'

const out = process.env.LEME_MEDIDA
const only = process.env.LEME_CENAS?.split(',')

type Ev = { name: string; ph: string; ts: number; dur?: number; pid: number; tid: number; cat: string; id?: string; id2?: { local?: string }; args?: { name?: string; data?: Record<string, unknown> } }
type Emit = (...outs: unknown[]) => Promise<unknown>
type Seen = { on: string; what: string; ms: number; easing: string }
type Row = { cena: string; conversa: string; cpu: number; quadros: number; acima: number; pior: number; layouts: number; layoutMs: number; estiloMs: number; pinturaMs: number; fora: string[]; animacoes: string[] }

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms))

/** Uma conversa de `n` mensagens, metade do operador e metade do leme, com o que a resposta costuma ter. */
function talk(n: number) {
  const outs: unknown[] = [{ t: 'clear' }]
  for (let i = 0; i < n / 2; i++) {
    outs.push({ t: 'mine', text: `a tabela_pedidos voltou a duplicar no lote ${i}?`, id: id(i), images: [], ws: '' })
    outs.push({ t: 'text', ws: 'geral', text: `Não voltou no lote ${i}.\n\n- li a importação\n- conferi o \`webhook\`\n\nA chave é conferida **antes** de gravar.`, brief: false })
    outs.push(done(['leu o arquivo da importação', 'conferiu o webhook']))
  }
  return outs
}
const id = (i: number) => `a0000000-0000-4000-8000-${String(i).padStart(12, '0')}`
const done = (tools: string[] = []) => ({ t: 'done', ws: 'geral', tools, line: '', work: tools.length ? 'leu 2 arquivos' : '', secs: 1, cost: 0, deep: [], memory: [], interrupted: false, contaminated: false, error: null })
const job = (i: number, state: string, more: object = {}) => ({
  t: 'task',
  task: { id: `trabalho:m${i}`, kind: 'trabalho', title: `contar os arquivos da raiz ${i}`, ws: 'geral', state, place: 'loja', started_at: Date.now() - 60_000, ended_at: state === 'pronto' ? Date.now() : null, done_at: null, since: '', progress: state === 'rodando' ? 'lendo os arquivos' : null, summary: state === 'pronto' ? 'Feito.' : null, detail: [], text: null, open: `/abrir trabalho:m${i}`, link: null, stop: '/parar', plan: [{ text: 'ler', state: 'feito', note: null }, { text: 'contar', state: state === 'pronto' ? 'feito' : 'agora', note: null }], wanted: [], sources: [], files: [], prs: [], options: [], cost: null, told: [], agenda: null, from: null, proposal: null, ...more },
})

/** O que se anima agora: a peça, a propriedade, o tempo e a curva. */
const spy = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { seen: Map<string, unknown>; spying: boolean }
    w.seen = new Map()
    w.spying = true
    const look = () => {
      for (const a of document.getAnimations()) {
        const e = a.effect as KeyframeEffect
        const el = e.target as HTMLElement | null
        if (!el) continue
        const t = e.getTiming()
        const frames = e.getKeyframes()
        const what = (a as CSSTransition).transitionProperty ?? [...new Set(frames.flatMap((f) => Object.keys(f)))].filter((k) => !['offset', 'computedOffset', 'easing', 'composite'].includes(k)).join('+')
        const on = `${el.tagName.toLowerCase()}.${String(el.getAttribute('class') ?? '').split(' ')[0]}${e.pseudoElement ?? ''}`
        const easing = frames[0]?.easing && frames[0].easing !== 'linear' ? frames[0].easing : String(t.easing)
        w.seen.set(`${on} ${what}`, { on, what, ms: Math.round(Number(t.duration)), easing })
      }
      if (w.spying) requestAnimationFrame(look)
    }
    look()
  })
const spied = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { seen: Map<string, unknown>; spying: boolean }
    w.spying = false
    return [...w.seen.values()]
  }) as Promise<Seen[]>

/** Os quadros de um trace: o que a linha principal gastou entre uma entrega ao compositor e a seguinte. */
function read(events: Ev[]) {
  const mains = new Set(events.filter((e) => e.name === 'thread_name' && e.args?.name === 'CrRendererMain').map((e) => `${e.pid}:${e.tid}`))
  const count = new Map<string, number>()
  for (const e of events) if (e.name === 'UpdateLayoutTree' || e.name === 'Layout') count.set(`${e.pid}:${e.tid}`, (count.get(`${e.pid}:${e.tid}`) ?? 0) + 1)
  const main = [...mains].sort((a, b) => (count.get(b) ?? 0) - (count.get(a) ?? 0))[0]
  const mine = events.filter((e) => `${e.pid}:${e.tid}` === main && e.ph === 'X').sort((a, b) => a.ts - b.ts)
  const tasks = mine.filter((e) => e.name === 'RunTask' || e.name === 'ThreadControllerImpl::RunTask')
  const commits = mine.filter((e) => e.name === 'Commit')
  const frames: number[] = []
  let cost = 0
  let end = 0
  for (const t of tasks) {
    if (t.ts < end) continue // uma tarefa dentro de outra já se contou
    end = t.ts + (t.dur ?? 0)
    cost += (t.dur ?? 0) / 1000
    if (commits.some((c) => c.ts >= t.ts && c.ts < end)) {
      frames.push(cost)
      cost = 0
    }
  }
  const ms = (name: string) => mine.filter((e) => e.name === name).reduce((s, e) => s + (e.dur ?? 0) / 1000, 0)
  // O Chromium só anota o motivo na animação que não conseguiu entregar ao compositor.
  const fora = new Set<string>()
  for (const e of events) {
    const d = e.name === 'Animation' ? e.args?.data : undefined
    if (d?.compositeFailed) fora.add(`${d.compositeFailed}:${String(d.unsupportedProperties ?? '')}`)
  }
  return {
    quadros: frames.length,
    acima: frames.filter((f) => f > 10).length,
    pior: Math.max(0, ...frames),
    layouts: mine.filter((e) => e.name === 'Layout').length,
    layoutMs: ms('Layout'),
    estiloMs: ms('UpdateLayoutTree'),
    pinturaMs: ms('Paint') + ms('PrePaint') + ms('Layerize'),
    fora: [...fora],
  }
}

type Cena = { name: string; ready?: (page: Page, emit: Emit) => Promise<unknown>; act: (page: Page, emit: Emit) => Promise<unknown>; ms?: number; reset?: (page: Page, emit: Emit) => Promise<unknown> }

const long = Array.from({ length: 30 }, (_, i) => `Parágrafo ${i}: a importação em lote grava um pedido por linha e só confere a \`chave\` depois de gravar, então duas linhas iguais passam as duas.`).join('\n\n')
const row = (page: Page) => page.getByTestId('lateral').locator('[data-testid="tarefa-trabalho:m1"] .cobre')

const cenas: Cena[] = [
  { name: 'barra-alarga', act: (page) => page.keyboard.press('Control+b'), reset: (page) => page.keyboard.press('Control+b') },
  { name: 'barra-estreita', ready: (page) => page.keyboard.press('Control+b'), act: (page) => page.keyboard.press('Control+b') },
  { name: 'ficha-abre', ready: (_p, emit) => emit(job(1, 'pronto')), act: (page) => row(page).click(), reset: (page) => page.keyboard.press('Escape') },
  { name: 'ficha-fecha', ready: (page) => row(page).click(), act: (page) => page.keyboard.press('Escape') },
  { name: 'dobra-abre', act: (page) => page.getByTestId('rodape').last().getByRole('button').first().click(), reset: (page) => page.getByTestId('rodape').last().getByRole('button').first().click() },
  { name: 'dobra-fecha', ready: (page) => page.getByTestId('rodape').last().getByRole('button').first().click(), act: (page) => page.getByTestId('rodape').last().getByRole('button').first().click() },
  { name: 'mensagem-chega', act: (_p, emit) => emit({ t: 'mine', text: 'e o webhook, duplica também?', id: id(900), images: [], ws: '' }) },
  {
    name: 'ao-vivo',
    ready: (_p, emit) => emit({ t: 'mine', text: 'explica a importação', id: id(901), images: [], ws: '' }, { t: 'busy', busy: true }),
    act: async (_p, emit) => {
      for (let n = 200; n < 2600; n += 120) {
        await emit({ t: 'partial', ws: 'geral', text: long.slice(0, n) })
        await wait(100)
      }
    },
    reset: (_p, emit) => emit({ t: 'text', ws: 'geral', text: 'Pronto.', brief: false }, done(), { t: 'busy', busy: false }),
  },
  {
    name: 'timao',
    ready: (_p, emit) => emit({ t: 'mine', text: 'olha o webhook', id: id(902), images: [], ws: '' }, { t: 'busy', busy: true }),
    act: async (_p, emit) => {
      for (let i = 1; i <= 4; i++) {
        await emit({ t: 'steps', ws: 'geral', tools: Array.from({ length: i }, (_, k) => `leu o arquivo ${k}`), line: '' })
        await wait(600)
      }
    },
    reset: (_p, emit) => emit({ t: 'text', ws: 'geral', text: 'Li.', brief: false }, done(), { t: 'busy', busy: false }),
  },
  { name: 'trabalho-comeca', act: (_p, emit) => emit(job(2, 'rodando')) },
  { name: 'trabalho-anda', ready: (_p, emit) => emit(job(2, 'rodando')), act: (_p, emit) => emit(job(2, 'rodando', { progress: 'contando os arquivos', plan: [{ text: 'ler', state: 'feito', note: null }, { text: 'contar', state: 'feito', note: null }, { text: 'dizer', state: 'agora', note: null }] })) },
  { name: 'trabalho-termina', ready: (_p, emit) => emit(job(2, 'rodando')), act: (_p, emit) => emit(job(2, 'pronto')) },
  { name: 'memoria-abre', act: (page) => page.keyboard.press('Control+m'), reset: (page) => page.keyboard.press('Escape') },
  { name: 'ajustes-abre', act: (page) => page.keyboard.press('Control+,'), reset: (page) => page.keyboard.press('Escape') },
]

/** A conversa longa de um trabalho na ficha: o que custa chegar uma mensagem a mais. */
const told = (n: number) => Array.from({ length: n }, (_, i) => ({ n: i + 1, text: `${i % 2 ? 'Conferi o lote' : 'e o lote'} ${i}: a **chave** é conferida antes de gravar, na importação e no webhook.`, at: i + 1, sent: i + 1, read: i + 1, error: null, from: i % 2 ? `a${i}` : null }))
cenas.push({
  name: 'ficha-mensagem',
  ready: async (page, emit) => {
    await emit(job(1, 'pronto'))
    await row(page).click()
    await wait(300)
    await emit({ t: 'side', id: 'trabalho:m1', note: null, task: { id: 'trabalho:m1', kind: 'trabalho', title: 'contar', state: 'pronto', question: '', text: '', back: '', task: null } }, { t: 'talk', id: 'trabalho:m1', items: told(80) })
  },
  act: (_p, emit) => emit({ t: 'talk', id: 'trabalho:m1', items: told(82) }),
  reset: (page) => page.keyboard.press('Escape'),
})

/** O tempo entre o trabalho escrever a resposta no transcript dele e ela estar na ficha. */
test('medida: do trabalho até a ficha', async () => {
  test.skip(!out || (!!only && !only.includes('latencia')), 'só com LEME_MEDIDA=<pasta>')
  test.setTimeout(300_000)
  const demo = demoDir()
  const job = seedLongAsk(demo)
  const { page, close } = await launch({ demo, motion: true })
  const ms: number[] = []
  try {
    await page.getByTestId('lateral').locator('[data-testid="tarefa-trabalho:longa"], [data-testid="espera-trabalho:longa"]').first().locator('.cobre').click()
    await page.getByTestId('ficha').waitFor()
    await wait(1500)
    for (let i = 0; i < 8; i++) {
      await tell(page, `confere o lote ${i}`)
      await wait(1500 + i * 370)
      const began = Date.now()
      fs.appendFileSync(job.transcript, job.line('user', `u${i}-m`, began, `confere o lote ${i}`) + job.line('assistant', `a${i}-m`, began + 1, `Conferi o lote ${i}.`))
      // Conferido a cada quadro: o `waitFor` espera cada vez mais entre uma olhada e outra, e mediria isso.
      await page.waitForFunction((text) => Array.from(document.querySelectorAll('.ficha .resposta')).some((x) => x.textContent!.includes(text)), `Conferi o lote ${i}.`, { polling: 'raf', timeout: 20_000 })
      ms.push(Date.now() - began)
    }
  } finally {
    await close()
    await removeDir(demo)
    fs.mkdirSync(out!, { recursive: true })
    fs.writeFileSync(path.join(out!, 'latencia.json'), JSON.stringify(ms))
  }
})

/** O cartão que vira linha precisa de um cartão de verdade do demo, e roda por último: ele fica na conversa. */
const cartao: Cena = {
  name: 'cartao-vira-linha',
  ready: async (page) => {
    const box = page.getByLabel('mensagem', { exact: true })
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    await page.locator('.cartao.proposal button.primary').waitFor()
    await wait(1500)
  },
  act: (page) => page.locator('.cartao.proposal button.primary').click(),
  ms: 2500,
}

for (const [conversa, n] of [['curta', 6], ['300', 300]] as const) {
  for (const cpu of [1, 4]) {
    test(`medida: conversa ${conversa}, CPU ${cpu}×`, async () => {
      test.skip(!out, 'só com LEME_MEDIDA=<pasta>')
      test.setTimeout(600_000)
      const { page, main, close } = await launch({ motion: true, inspect: true })
      const emit: Emit = (...outs) => main(`(() => { const w = require('electron').BrowserWindow.getAllWindows()[0].webContents; for (const o of ${JSON.stringify(outs)}) w.send('leme:out', o) })()`)
      const rows: Row[] = []
      try {
        const browser = page.context().browser()!
        const cdp = await page.context().newCDPSession(page)
        for (const cena of [...cenas, cartao]) {
          if (only && !only.some((c) => cena.name.startsWith(c))) continue
          // Cada cena parte da mesma tela.
          await emit(...talk(n), { t: 'busy', busy: false })
          await wait(700)
          await cena.ready?.(page, emit)
          await wait(900)
          await cdp.send('Emulation.setCPUThrottlingRate', { rate: cpu })
          await spy(page)
          await browser.startTracing(page, { categories: ['toplevel', 'devtools.timeline', 'disabled-by-default-devtools.timeline', 'disabled-by-default-devtools.timeline.frame', 'blink.animations'] })
          await cena.act(page, emit)
          await wait((cena.ms ?? 900) * (cpu > 1 ? 1.5 : 1))
          const trace = JSON.parse((await browser.stopTracing()).toString()) as { traceEvents: Ev[] }
          const seen = await spied(page)
          await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 })
          rows.push({ cena: cena.name, conversa, cpu, ...read(trace.traceEvents), animacoes: seen.map((s) => `${s.on} ${s.what} ${s.ms}ms ${s.easing}`).sort() })
          await cena.reset?.(page, emit)
          await wait(600)
        }
      } finally {
        await close()
        fs.mkdirSync(out!, { recursive: true })
        fs.writeFileSync(path.join(out!, `${conversa}-${cpu}x.json`), JSON.stringify(rows, null, 1))
      }
    })
  }
}
