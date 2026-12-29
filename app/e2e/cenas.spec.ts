// As cenas da página do visual, tocadas no app de verdade (`cenas/tocador.ts`), e a comparação dos dois.
//
//   LEME_PAGINA=<prototipo.html> LEME_FOTOS=<pasta nova> npm --prefix app run test:e2e -- cenas -g fotos
//
// `LEME_FOTOS` recebe, para cada instante, uma folha com o app, a página e a diferença, e o `diferencas.md`, com o que
// difere peça por peça. `LEME_CENAS`, `LEME_MEDIDAS` (1440,1920,900) e `LEME_TEMAS` (claro,escuro) escolhem um pedaço.
import { chromium, expect, test, type Browser, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import { SCENES } from './cenas/cenas'
import { comparaTudo, letras, mede, nomeDaPagina, type Dif, type Peca, type Pecas } from './cenas/comparador'
import type { World } from './cenas/engine'
import { comparaMovs, espia, gela, movs, noInstante, ritmo, segundo, termina, type DifMov, type Mov } from './cenas/filme'
import { FORA, taskId } from './cenas/nucleo'
import { Tocador, type Tema } from './cenas/tocador'

const asked = (name: string, base: string[], all = base) => {
  const got = process.env[name]?.split(',').filter(Boolean) ?? []
  const odd = got.filter((x) => !all.includes(x))
  // Um nome errado deixaria a cena de fora sem ninguém saber.
  if (odd.length) throw new Error(`${name}: não conheço ${odd.join(', ')}; as opções são ${all.join(', ')}`)
  return got.length ? got : base
}
const pedidas = asked('LEME_CENAS', SCENES.map((x) => x.key))
const cenas = SCENES.filter((s) => pedidas.includes(s.key))
const ALTURA: Record<string, number> = { 1440: 900, 1920: 1080, 900: 800 }

test.skip(process.platform === 'win32' || !!process.env.LEME_APP, 'as cenas trocam o núcleo, e o app instalado só sobe o dele')

let t: Tocador
test.beforeAll(async () => void (t = await Tocador.abre()))
test.afterAll(() => t?.fecha())

test('cada cena vai até o fim sem erro na tela', async () => {
  test.setTimeout(240_000)
  const erros: string[] = []
  t.page.on('pageerror', (e) => erros.push(e.message))
  for (const s of cenas) {
    await t.cena(s, { hands: false })
    await t.ate(s.end)
    await expect(t.page.getByTestId('link')).toHaveText('ligado')
    await naTela(s.key, t.world)
    expect(erros, s.key).toEqual([])
  }
})

/** O que o fim da cena tem de mostrar, à vista na conversa: o que a pessoa mandou, a última resposta, cada cartão no estado
 * dele, o resultado e a pergunta dos trabalhos, e o que ainda roda. */
async function naTela(cena: string, w: World) {
  const col = t.page.locator('.column').first()
  const start = (x: string) => letras(x.split('\n')[0]).slice(0, 28)
  const seen = () =>
    col.evaluate((el) => {
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
      let out = ''
      while (walk.nextNode()) if (walk.currentNode.parentElement!.checkVisibility({ opacityProperty: true, visibilityProperty: true })) out += walk.currentNode.nodeValue
      return out
    })
  const want: [string, string][] = w.items.flatMap((i): [string, string][] => {
    if (i.k === 'mine') return i.queued ? [] : [['a mensagem', i.text]]
    if (i.k === 'ask' && !w.tasks[i.task].question?.answer) return [['a pergunta', w.tasks[i.task].question!.text]]
    return []
  })
  for (const [k, what] of [['text', 'a última resposta'], ['event', 'o último resultado']] as const) {
    // A resposta que só a página dá (`FORA.primeiro`) não se espera do app.
    const last = w.items.filter((i) => i.k === k && (i.k !== 'text' || Array.from(t.nucleo.textos.values()).includes(i.text))).at(-1)
    const done = last?.k === 'event' ? w.tasks[last.task] : undefined
    // A resposta curta de um agente vai inteira no bloco, no lugar do resumo (`Results.tsx`).
    const whole = done?.kind === 'trabalho' && done.result && done.result.split(/\s+/).filter(Boolean).length <= 120
    const says = last?.k === 'text' ? last.text : ((whole ? done.result : done?.summary) ?? '')
    if (says) want.push([what, says])
  }
  for (const [what, text] of want) await expect.poll(async () => letras(await seen()), `${cena}: ${what}`).toContain(start(text))
  for (const i of w.items) {
    if (i.k !== 'proposal' || i.p.kind === 'pr') continue
    const card = col.getByTestId(`proposta-${i.p.id.replace(/\D/g, '')}`)
    await expect(card, `${cena}: o cartão ${i.p.id}`).toBeVisible()
    const now = { pendente: 'pendente', rodando: 'rodando', feito: 'feita', recusado: 'recusada', expirado: 'expirada' }[i.p.status]
    await expect(card, `${cena}: o cartão ${i.p.id}, ${i.p.status}`).toHaveClass(new RegExp(`(^| )${now}( |$)`))
  }
  // A lista de trabalhos mostra os primeiros e guarda o resto atrás de um «ver mais».
  const tasks = Object.values(w.tasks).filter((x) => x.state === 'rodando' || (x.question && !x.question.answer))
  const live = async () => (await Promise.all(tasks.map((x) => t.page.locator(`[data-testid="tarefa-${taskId(x)}"], [data-testid="espera-${taskId(x)}"]`).count()))).filter(Boolean).length
  await expect.poll(live, `${cena}: os trabalhos que rodam`).toBeGreaterThanOrEqual(Math.min(2, tasks.length))
}

/** Espera a tela parar: nenhum movimento, e nada muda de lugar nem de texto. No app, por mais que o tempo em que um cartão
 * decidido vira uma linha (1,3 s), senão a foto e a medida pegam estados diferentes. */
async function parada(page: Page, vezes = 4) {
  let was = ''
  let same = 0
  await expect
    .poll(
      async () => {
        const now = await page.evaluate(() => {
          // Gravando, a onda e o relógio não param nunca.
          if (document.querySelector('[data-testid=transcrever]')) return 'gravando'
          const moving = document.getAnimations().some((a) => a.playState === 'running' && a.effect?.getComputedTiming().endTime !== Infinity)
          const at = Array.from(document.querySelectorAll('[data-m], .caixa-dentro, .escreve')).map((e) => [e.getBoundingClientRect()].map((r) => [r.x, r.y, r.width, r.height].map(Math.round)))
          return moving ? null : JSON.stringify([document.body.innerText, at])
        })
        same = now !== null && now === was ? same + 1 : 0
        was = now ?? ''
        return same
      },
      { intervals: [120], timeout: 15_000 },
    )
    .toBeGreaterThan(vezes)
}

test.describe('fotos', () => {
  test.skip(!process.env.LEME_FOTOS || !process.env.LEME_PAGINA, 'só com LEME_FOTOS e LEME_PAGINA')
  let chrome: Browser
  test.beforeAll(async () => void (chrome = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] })))
  test.afterAll(() => chrome?.close())

  test('o app e a página, no mesmo instante', async () => {
    test.setTimeout(3_600_000)
    const out = process.env.LEME_FOTOS!
    const page = await chrome.newPage()
    const mesa = await chrome.newPage()
    // O Chromium sem janela esconde a barra de rolagem da página: some também no app, que a mostra ao lado da conversa.
    await t.page.addInitScript(() => addEventListener('DOMContentLoaded', () => document.head.appendChild(document.createElement('style')).append('* { scrollbar-width: none !important }')))
    const all: (Dif & { em: string })[] = []
    const folhas: Folha[] = []
    // Uma cena que para não leva as outras: fica anotada, com o motivo, e a rodada segue.
    const paradas: string[] = []
    const grava = () => {
      fs.writeFileSync(path.join(out, 'diferencas.json'), JSON.stringify(all, null, 1))
      fs.writeFileSync(path.join(out, 'diferencas.md'), relato(all, paradas, folhas))
    }
    t.page.setDefaultTimeout(8000)
    for (const tema of asked('LEME_TEMAS', ['claro', 'escuro']) as Tema[])
      for (const w of asked('LEME_MEDIDAS', Object.keys(ALTURA))) {
        const size = { width: Number(w), height: ALTURA[w] ?? 900 }
        const dir = path.join(out, `${tema}-${w}`)
        fs.mkdirSync(dir, { recursive: true })
        await page.setViewportSize(size)
        await t.page.setViewportSize(size)
        for (const s of cenas) {
          let em = s.key
          try {
            await t.cena(s, { tema })
            for (const [at, name] of s.shots) {
              em = `${s.key}-${at}`
              await t.ate(at)
              await parada(t.page, 12)
              await t.page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
              const app = nomeado(await mede(t.page))
              await page.goto(`${pathToFileURL(process.env.LEME_PAGINA!)}?cena=${s.key}&tema=${tema}&barra=0&modo=auto&t=${at}`)
              await page.evaluate(() => document.fonts.ready)
              await parada(page)
              const pagina = await mede(page)
              const difs = comparaTudo(pagina, app)
              all.push(...difs.map((d) => ({ ...d, em: `${em} (${name}), ${tema} ${w}` })))
              const shot = (p: Page) => p.screenshot({ animations: 'disabled' })
              const { url, part } = await folha(mesa, await shot(t.page), await shot(page))
              fs.writeFileSync(path.join(dir, `${em}.png`), Buffer.from(url.split(',')[1], 'base64'))
              folhas.push({ em: `${tema}-${w}/${em}`, part, difs: difs.length })
              console.log(`${tema} ${w} ${em}: ${(part * 100).toFixed(1)}% dos pontos, ${difs.length} diferenças`)
            }
          } catch (e) {
            const why = String((e as Error).message).replace(/\x1b\[\d+m/g, '').split('\n').filter(Boolean).slice(0, 3).join(' ')
            paradas.push(`${em}, ${tema} ${w}: ${why}`)
            console.log(`${tema} ${w} ${em}: PAROU. ${why}`)
            await t.page.screenshot({ path: path.join(dir, `${em}-parou.png`), animations: 'disabled' }).catch(() => {})
          }
          grava()
        }
      }
    expect(paradas, 'cenas que pararam no meio').toEqual([])
  })

  const nomeado = (p: Pecas): Pecas => Object.fromEntries(Object.entries(p).map(([k, n]) => [nome(k, diz(n)), n]))
})

const diz = (p: Peca) => p.vistas.map((v) => v.text).join(' ')
const nome = (k: string, texto: string) => nomeDaPagina(k, { textos: t.nucleo.textos, writing: t.nucleo.writing, asks: t.nucleo.asks, ids: t.ids }, texto)

test.describe('filme', () => {
  test.skip(!process.env.LEME_FOTOS || !process.env.LEME_PAGINA, 'só com LEME_FOTOS e LEME_PAGINA')
  let chrome: Browser
  test.beforeAll(async () => {
    chrome = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] })
    await t.page.addInitScript(espia)
    // Os testes sobem o app com menos movimento; aqui é o movimento que se mede.
    await t.page.emulateMedia({ reducedMotion: 'no-preference' })
  })
  test.afterAll(() => chrome?.close())

  // Para cada instante do roteiro em que algo se move na página, uma folha com cinco quadros: em cima o app, embaixo ela.
  test('os movimentos, quadro a quadro', async () => {
    test.setTimeout(3_600_000)
    const out = process.env.LEME_FOTOS!
    fs.mkdirSync(out, { recursive: true })
    const page = await chrome.newPage()
    const mesa = await chrome.newPage()
    await page.addInitScript(espia)
    const size = { width: 1440, height: 900 }
    const [tema] = asked('LEME_TEMAS', ['escuro'], ['claro', 'escuro']) as Tema[]
    await page.setViewportSize(size)
    await t.page.setViewportSize(size)
    t.page.setDefaultTimeout(8000)
    const all: (DifMov & { cena: string })[] = []
    const linhas: string[] = []
    const paradas: string[] = []
    for (const s of cenas) {
      let em = s.key
      try {
        await t.cena(s, { tema })
        await page.goto(`${pathToFileURL(process.env.LEME_PAGINA!)}?cena=${s.key}&tema=${tema}&barra=0&modo=auto`)
        const pula = (at: number) => page.evaluate((x) => (window as unknown as { __pula: (t: number) => void }).__pula(x), at)
        await pula(0)
        await page.evaluate(() => document.fonts.ready)
        const both = [t.page, page]
        await Promise.all(both.map((p) => gela(p, true)))
        let was = 0
        for (const at of [...new Set(s.events.map((e) => e.at))].sort((a, b) => a - b)) {
          em = `${s.key}-${at}`
          await Promise.all(both.map((p) => segundo(p, at)))
          await Promise.all([t.ate(at), pula(at)])
          await page.waitForTimeout(90)
          // Basta um dos lados se mexer.
          const now = (await Promise.all(both.map(movs))).flat().filter((m) => m.jeito === 'voa' || m.jeito === 'anda').length
          if (now > was) {
            const fotos: string[] = []
            for (const ms of [0, 80, 170, 280, 420]) {
              await Promise.all(both.map((p) => noInstante(p, ms)))
              for (const p of both) fotos.push((await p.screenshot({ animations: 'allow' })).toString('base64'))
            }
            fs.writeFileSync(path.join(out, `${em}.jpg`), Buffer.from((await tira(mesa, fotos)).split(',')[1], 'base64'))
          }
          was = now
          await Promise.all(both.map((p) => termina(p)))
        }
        const named = (await movs(t.page)).map((m): Mov => ({ ...m, peca: m.peca && nome(m.peca, m.texto) }))
        const pagina = await movs(page)
        const difs = comparaMovs(pagina, named)
        if (!pagina.length || !named.length) throw new Error('um dos lados não se mexeu')
        all.push(...difs.map((d) => ({ ...d, cena: s.key })))
        linhas.push(`| ${s.key} | ${pagina.length} | ${named.length} | ${difs.length} |`)
      } catch (e) {
        paradas.push(`${em}: ${String((e as Error).message).slice(0, 200)}`)
        linhas.push(`| ${em} | parou | ${String((e as Error).message).split('\n')[0].slice(0, 160).replace(/\|/g, '/')} | |`)
      }
      console.log(linhas.at(-1))
      const cell = (x: string) => x.replace(/\|/g, '/')
      fs.writeFileSync(
        path.join(out, 'movimentos.md'),
        ['# Os movimentos do app e da página\n', '| cena | na página | no app | diferenças |', '|:-|-:|-:|-:|', ...linhas, '\n| cena | peça | jeito | em quê | página | app |', '|:-|:-|:-|:-|:-|:-|', ...all.map((d) => `| ${d.cena} | ${cell(d.peca)} | ${d.jeito} | ${d.que} | ${d.pagina} | ${d.app} |`)].join('\n'),
      )
    }
    expect(paradas, 'cenas que pararam no meio').toEqual([])
  })
})

// Um app só para isto: o relógio de mentira dos outros testes troca também o `requestAnimationFrame`.
test.describe('ritmo', () => {
  test.skip(!process.env.LEME_FOTOS, 'só com LEME_FOTOS')
  test('o tempo entre os quadros enquanto algo se move', async () => {
    test.setTimeout(900_000)
    const t = await Tocador.abre()
    await t.page.addInitScript(espia)
    await t.page.emulateMedia({ reducedMotion: 'no-preference' })
    await t.page.setViewportSize({ width: 1440, height: 900 })
    for (const s of cenas) {
      const zero = Date.now()
      await t.cena(s, { zero, tema: 'escuro' })
      await ritmo(t.page, true)
      const start = Date.now()
      for (const at of [...new Set(s.events.map((e) => e.at))].sort((a, b) => a - b)) {
        await t.page.waitForTimeout(Math.max(0, start + at * 1000 - Date.now()))
        await t.passo(at)
      }
      await t.page.waitForTimeout(600)
      const f = (await ritmo(t.page, false)).sort((a, b) => a - b)
      expect(f.length, `${s.key}: nada se mexeu`).toBeGreaterThan(0)
      const q = (x: number) => (f[Math.min(f.length - 1, Math.floor(f.length * x))] ?? 0).toFixed(1)
      console.log(`${s.key}: ${f.length} quadros, metade até ${q(0.5)} ms, 95% até ${q(0.95)} ms, o pior ${q(1)} ms`)
    }
    await t.fecha()
  })
})

/** Cinco instantes em pé de igualdade: a fila de cima é o app, a de baixo a página, na metade do tamanho. */
const tira = (mesa: Page, fotos: string[]) =>
  mesa.evaluate(async (all) => {
    const imgs = await Promise.all(
      all.map(async (s) => {
        const img = new Image()
        img.src = `data:image/png;base64,${s}`
        await img.decode()
        return img
      }),
    )
    const [w, h] = [imgs[0].width / 2, imgs[0].height / 2]
    const c = document.createElement('canvas')
    ;[c.width, c.height] = [(w + 8) * (imgs.length / 2), h * 2 + 8]
    const g = c.getContext('2d')!
    g.fillStyle = '#f0f'
    g.fillRect(0, 0, c.width, c.height)
    imgs.forEach((img, i) => g.drawImage(img, (w + 8) * Math.floor(i / 2), i % 2 ? h + 8 : 0, w, h))
    return c.toDataURL('image/jpeg', 0.85)
  }, fotos)

/** As duas imagens e o que difere entre elas, lado a lado, e a parte dos pontos que difere. */
const folha = (mesa: Page, app: Buffer, pagina: Buffer) =>
  mesa.evaluate(
    async ([a, b]) => {
      const [x, y] = await Promise.all(
        [a, b].map(async (s) => {
          const img = new Image()
          img.src = `data:image/png;base64,${s}`
          await img.decode()
          return img
        }),
      )
      const [w, h] = [x.width, x.height]
      const c = document.createElement('canvas')
      ;[c.width, c.height] = [w * 3 + 40, h]
      const g = c.getContext('2d', { willReadFrequently: true })!
      g.fillStyle = '#f0f'
      g.fillRect(0, 0, c.width, h)
      g.drawImage(x, 0, 0)
      g.drawImage(y, w + 20, 0)
      const [p, q] = [g.getImageData(0, 0, w, h), g.getImageData(w + 20, 0, w, h)]
      let n = 0
      for (let i = 0; i < p.data.length; i += 4) {
        const d = Math.max(...[0, 1, 2].map((k) => Math.abs(p.data[i + k] - q.data[i + k])))
        if (d > 16) n++
        const [r, gb] = d > 16 ? [230, 20] : [255, 255]
        // O que é igual fica apagado; o que difere, em vermelho.
        for (let k = 0; k < 3; k++) q.data[i + k] = d > 16 ? (k ? gb : r) : 200 + q.data[i + k] * 0.2
      }
      g.putImageData(q, w * 2 + 40, 0)
      return { url: c.toDataURL('image/png'), part: n / (w * h) }
    },
    [app.toString('base64'), pagina.toString('base64')],
  )

/** As diferenças iguais, uma vez só, com quantas vezes apareceram e a primeira cena em que se vê. */
type Folha = { em: string; part: number; difs: number }
function relato(all: (Dif & { em: string })[], paradas: string[], folhas: Folha[]): string {
  const groups = new Map<string, { d: Dif & { em: string }; n: number }>()
  for (const d of all) {
    const key = [d.onde.replace(/ «.*/, d.que === 'texto' || / no app$/.test(d.que) ? '$&' : ''), d.que, d.pagina, d.app].join('|')
    const g = groups.get(key)
    if (g) g.n++
    else groups.set(key, { d, n: 1 })
  }
  const rows = [...groups.values()].sort((a, b) => a.d.onde.localeCompare(b.d.onde) || b.n - a.n)
  const cell = (s: string) => s.replace(/\|/g, '\\|').slice(0, 120)
  return [
    `# O que difere entre o app e a página\n\n${all.length} diferenças, ${rows.length} distintas.\n`,
    // A imagem é a prova; a lista só explica. O que muda na imagem e não tem linha é um furo da lista.
    '| folha | pontos que mudam | diferenças na lista | |\n|:-|-:|-:|:-|',
    ...[...folhas].sort((a, b) => b.part - a.part).map((f) => `| ${f.em} | ${(f.part * 100).toFixed(2)}% | ${f.difs} | ${f.part > 0.0002 && !f.difs ? 'A IMAGEM MUDA E A LISTA NÃO DIZ POR QUÊ' : ''} |`),
    '',
    '| peça | em quê | página | app | vezes | onde ver |\n|:-|:-|:-|:-|-:|:-|',
    ...rows.map(({ d, n }) => `| ${cell(d.onde)} | ${d.que} | ${cell(d.pagina)} | ${cell(d.app)} | ${n} | ${d.em}, ${d.peca} |`),
    ...(paradas.length ? ['\n## Cenas que pararam no meio\n', ...paradas.map((p) => `- ${p}`)] : []),
    '\n## Fora da comparação, porque o núcleo não tem o dado\n',
    ...Object.entries(FORA).map(([k, v]) => `- ${k}: ${v}`),
  ].join('\n')
}
