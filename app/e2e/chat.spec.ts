import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { age, empty, keyFor, layout, needs, nextCard, step, type Chat, type Event, type Item, type Proposal } from '../src/chat'
import { demoDir, launch, reads, removeDir, say } from './app'

// A ordem da conversa, no Node, sem o app: a tarefa que o cérebro começa no meio da resposta chega
// antes do texto dela, e o bloco entra logo depois da resposta, não acima dela.
test('o bloco de uma tarefa entra depois da resposta que a começou', () => {
  const start = (ws: string, task: string): Item => ({
    k: 'event',
    e: { t: 'event', id: 1, at: 0, ws, kind: 'pesquisa', reference: task, line: '', open: null, task } as Event,
  })
  const done = (ws: string) => ({ k: 'done', turn: { t: 'done', ws } }) as unknown as Item
  const kinds = (items: Item[]) => layout(items).map((r) => (r.k === 'item' ? r.it.k : r.k))
  const turn: Item[] = [
    { k: 'mine', text: '/fundo x', images: [] },
    { k: 'route', ws: 'geral', why: '', line: '' },
    start('geral', 'pesquisa:1'),
    { k: 'text', id: 'r', text: 'Comecei a pesquisa.' },
    done('geral'),
  ]
  expect(kinds(turn)).toEqual(['mine', 'route', 'text', 'done', 'start'])
  // A tarefa de outra frente, ou fora de um turno, fica onde chegou.
  expect(kinds([...turn.slice(0, 2), start('pedidos', 'pesquisa:2'), ...turn.slice(3)])).toEqual(['mine', 'route', 'start', 'text', 'done'])
  // Um turno cortado (sem o fim) não prende o bloco: a rota seguinte da frente o solta antes dela.
  expect(kinds([...turn.slice(0, 4), { k: 'route', ws: 'geral', why: '', line: '' }])).toEqual(['mine', 'route', 'text', 'start', 'route'])
})

// De quem são as teclas, no Node: do primeiro cartão que chegou depois da última mensagem do operador, e o
// que chega ou muda ao lado não as toma.
test('o cartão que chega não toma as teclas, e o de outra frente vai para a conversa principal', () => {
  const card = (id: number, ws = 'geral', text = '') => ({ t: 'proposal', id, ws, at: 0, text, confirm: null }) as unknown as Proposal & { t: 'proposal' }
  const mine: Parameters<typeof step>[1] = { t: 'mine', text: 'e no frete?', images: [], ws: '' }
  const run = (c: Chat, ...os: Parameters<typeof step>[1][]) => os.reduce(step, c)
  const key = (c: Chat) => nextCard(c)?.id
  const two = run(empty, mine, card(1), card(2))
  expect(key(two)).toBe(1)
  expect(key(run(two, card(2, 'geral', 'editado')))).toBe(1)
  expect(key(run(two, { t: 'tap', id: 1, choice: 'approve', now: 0 }))).toBe(2)
  // Com uma mensagem depois dos dois, é o mais perto da caixa; o que chega depois dela é o que se espera.
  expect(key(run(two, mine))).toBe(2)
  expect(key(run(two, mine, card(3)))).toBe(3)
  // Chegar, mudar ou ganhar as teclas abre o intervalo; uma mensagem que não as muda, não.
  const read = { ...two, tapAt: 0 }
  expect(run(read, card(3)).tapAt).toBeGreaterThan(0)
  expect(run(read, card(1, 'geral', 'outro')).tapAt).toBeGreaterThan(0)
  expect(run(read, { t: 'note', level: 'dim', text: 'x', ws: '' }).tapAt).toBe(0)
  // Com a ficha de uma tarefa aberta, o cartão dela fica nela, com as teclas da caixa dela; o das outras, na principal.
  const cards = (c: Chat) => needs(c).filter((x) => x.k === 'card').length
  const side = (id: string | null) => ({ t: 'side', id, task: null, note: null }) as Parameters<typeof step>[1]
  const open = run(empty, side('trabalho:1'), card(4, 'pedidos'), card(5, 'trabalho:1'))
  expect([key(open), nextCard(open, 'trabalho:1')?.id, cards(open)]).toEqual([4, 5, 2])
  // Ao fechá-la, o que ainda espera na tarefa vem para a principal, e as teclas ficam com quem as tinha.
  const back = run(open, side(null))
  expect([key(back), cards(back), back.sides['trabalho:1'].length]).toEqual([4, 2, 0])
  // O que cada texto da caixa pede ao cartão.
  const merge = { ...card(6), confirm: 'acme/loja#32' }
  const board = { ...card(7), swap: { label: 'Trocar quadro', key: 'q', hint: '' } }
  expect(keyFor(card(1), ' ')).toEqual({ choice: 'approve' })
  expect(keyFor(card(1), 'x')).toEqual({ choice: 'refuse' })
  expect(keyFor(card(1), 'e no frete?')).toBeNull()
  expect(keyFor(merge, 'e')).toBeNull()
  expect(keyFor({ ...card(8), editable: true }, 'e')).toEqual({ choice: 'edit' })
  expect(keyFor(merge, 'acme/loja#32 ')).toEqual({ choice: 'approve', text: 'acme/loja#32' })
  expect(keyFor(board, 'q acme-dados')).toEqual({ choice: 'board', text: 'acme-dados' })
})

test('o cartão que não é de agora diz de quando é', () => {
  const at = new Date(2026, 11, 21, 14, 10).getTime()
  const later = (h: number) => age(at, at + h * 3_600_000)
  expect([later(0.9), later(1), later(24), later(72)]).toEqual([null, 'de hoje às 14:10', 'de ontem às 14:10', 'de 21/12 às 14:10'])
  expect(age(0, at)).toBeNull()
})

/** A última resposta inteira do cérebro (não a que ainda está sendo escrita, nem uma nota). */
const reply = (page: Page) => page.locator('.column > .resposta:not(.escreve) .text').last()

/** A resposta do demo, em markdown, como a tela a mostra: o texto, sem as marcas. */
const FINAL = /^Voltou, mas não pelo mesmo motivo: a dedup da acme\/loja#12 [\s\S]*\sMais no desenho da importação\.\s*$/

test('a conversa: rota antes da resposta, passos dobrados, evento e o cartão decidido', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.locator('.mine').last()).toHaveText('a tabela_pedidos voltou a duplicar?')
    await expect(reply(page)).toHaveText(FINAL)
    // Uma conversa só: citar a tabela de um assunto não troca de frente, e a de sempre não se anuncia.
    await expect(page.getByTestId('front')).toHaveCount(0)
    await expect(page.locator('.route')).toHaveCount(0)
    // No rodapé da resposta, só o que ela usou: o tempo e o custo ficam nos passos.
    await expect(page.getByTestId('rodape')).toHaveText('lembrou 5')

    await expect(page.locator('.event').last()).toHaveText(/desde ontem às 19:07: 1 PR mergeado \(acme\/loja#31\)$/)

    // O cartão: editar troca o texto e pede a decisão de novo; Enviar manda pelo enviador.
    await say(page, 'responde no fio do time que voltou por outro motivo')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('.to')).toHaveText('#loja-suporte no fio «Alguém viu pedido duplicado de novo hoje?»')
    // Os passos dobram numa linha que abre com um clique, com o tempo e o custo no fim.
    const steps = page.getByTestId('passos-da-resposta').last()
    const foot = page.getByTestId('rodape').last().getByRole('button', { name: 'propôs 1 mensagem' })
    await expect(foot).toHaveAttribute('aria-expanded', 'false')
    await expect(steps).not.toBeInViewport()
    await foot.click()
    await expect(steps.locator('li')).toHaveText(['leu o Slack', 'procurou na memória', 'propôs uma mensagem', /^\d+,\d s · US\$ 0,04$/])
    await expect(steps).toBeInViewport()
    await foot.click()
    // O turno leu o Slack, mas o Enter de um envio é a regra: nem o cartão nem a linha do turno falam em «contaminado».
    await expect(card.locator('.warn')).toHaveCount(0)
    await expect(page.locator('.resposta .warn')).toHaveCount(0)
    await card.getByRole('button', { name: /^Editar/ }).click()
    await card.getByLabel('texto da proposta').fill('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: 'Guardar o texto' }).click()
    await expect(card.locator('blockquote')).toHaveText('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: /^Enviar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('Enviado')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no itens.example.test')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
    // Virou uma linha, que só abre o texto que saiu.
    await expect(card.getByRole('button')).toHaveCount(1)
    await card.getByRole('button').click()
    await expect(card.locator('.exact')).toHaveText('Voltou pela importação em lote; correção no acme/loja#31.')

    // As teclas da TUI valem aqui: `x` recusa o cartão que espera.
    await say(page, 'responde no fio de novo')
    const second = page.getByTestId('proposta-2')
    await expect(second.getByRole('button', { name: /^Enviar/ })).toBeVisible()
    // Antes de dar tempo de ler, a tecla não vale, e fica na caixa.
    await say(page, 'x')
    await expect(page.getByLabel('mensagem', { exact: true })).toHaveValue('x')
    await expect(page.getByTestId('tecla')).toHaveText('o cartão acabou de aparecer: leia e tecle de novo')
    await reads(page)
    await page.getByLabel('mensagem', { exact: true }).press('Enter')
    await expect(second.getByTestId('decisao')).toHaveText('Recusado')

    // Recarregar a interface traz a conversa de volta do núcleo.
    await page.reload()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText('Enviado')
    await expect(page.getByTestId('rodape')).toHaveCount(3)
  } finally {
    await close()
  }
})

test('o cartão espera: com mensagens no meio, outro cartão, fechar e reabrir; o Enter só decide o que está à vista', async () => {
  const demo = demoDir()
  try {
    let app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await say(page, 'a tabela_pedidos voltou a duplicar?')
      await expect(reply(page)).toHaveText(FINAL)
      await expect(page.locator('.event')).toHaveCount(1)
      await say(page, 'responde no fio do time que voltou por outro motivo')
      const send = (n: number) => page.getByTestId(`proposta-${n}`).getByRole('button', { name: /^Enviar/ })
      await expect(send(1)).toBeVisible()
      // Outro cartão, e uma mensagem depois dos dois: nenhum dos dois expira, e as teclas são do último.
      await say(page, 'responde no fio de novo')
      await expect(send(2)).toBeVisible()
      await say(page, 'a tabela_pedidos voltou a duplicar?')
      await expect(page.getByTestId('rodape')).toHaveCount(4)
      await expect(send(1)).toHaveText('Enviar')
      await expect(send(2)).toHaveText('Enviar Enter')
      // Recusado o segundo pelo botão, as teclas passam ao primeiro, que está fora da vista: o Enter leva
      // até ele e não decide; a tecla presa também não.
      await page.getByTestId('proposta-2').getByRole('button', { name: /^Recusar/ }).click()
      await expect(send(1)).toHaveText('Enviar Enter')
      await reads(page)
      const away = async () => {
        await page.locator('.talk').evaluate((el) => (el.scrollTop = el.scrollHeight))
        await expect(send(1)).not.toBeInViewport()
        await page.getByLabel('mensagem', { exact: true }).focus()
      }
      await away()
      for (let i = 0; i < 30; i++) {
        await page.keyboard.down('Enter')
        await page.waitForTimeout(50)
      }
      await page.keyboard.up('Enter')
      await expect(send(1)).toBeInViewport()
      await expect(page.getByTestId('tecla')).toHaveText('este cartão ainda espera a sua decisão: tecle de novo para decidir')
      await expect(send(1)).toHaveText('Enviar Enter')
      // Dois toques rápidos também não: o primeiro só leva até ele.
      await reads(page)
      await away()
      await page.keyboard.press('Enter')
      await page.keyboard.press('Enter')
      await expect(send(1)).toBeInViewport()
      await expect(send(1)).toBeEnabled()
    } finally {
      await app.close()
    }

    app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await expect(page.locator('.mine')).toHaveText([
        'a tabela_pedidos voltou a duplicar?',
        'responde no fio do time que voltou por outro motivo',
        'responde no fio de novo',
        'a tabela_pedidos voltou a duplicar?',
      ])
      await expect(page.getByText(/^Voltou, mas não pelo mesmo motivo/).first()).toBeVisible()
      await expect(page.locator('.resposta .warn')).toHaveCount(0)
      // O recusado volta recusado, e o que esperava continua esperando, com os botões, no fim da conversa.
      await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toHaveText('Recusado')
      const card = page.getByTestId('proposta-1')
      await expect(card.getByRole('button', { name: /^Enviar/ })).toBeInViewport()
      // O /clear limpa a conversa, e o cartão fica: limpar a tela não é decidir.
      await expect(page.locator('.event')).toHaveCount(1)
      await say(page, '/clear')
      await expect(page.locator('.column > *')).toHaveCount(1)
      await reads(page)
      await page.getByLabel('mensagem', { exact: true }).press('Enter')
      await expect(card.getByTestId('decisao')).toHaveText('Enviado')
      await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
      // Sem nada esperando, o /clear deixa a tela vazia.
      await say(page, '/clear')
      await expect(page.locator('.column > *')).toHaveCount(0)
    } finally {
      await app.close()
    }

    app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.locator('.column > .divisa')).toHaveCount(1)
      await expect(page.locator('.column > :not(.divisa)')).toHaveCount(0)
    } finally {
      await app.close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('três cartões: o que chega na hora do Enter não é aprovado, e cada tecla decide o cartão que a mostra', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem', { exact: true })
    const card = (n: number) => page.getByTestId(`proposta-${n}`)
    const main = (n: number) => card(n).locator('.acoes .primary')
    /** O cartão diz que as teclas são dele: num merge, o Enter não o aprova, e só o «x» aparece. */
    const keyed = (n: number) => expect(card(n).getByTitle('Recusar (x)')).toHaveCount(1)
    // Três pedidos empilhados: a mensagem, o merge e o card, que chega por último.
    await say(page, 'responde no fio do time que voltou por outro motivo')
    await say(page, 'mergeia o acme/loja#32')
    await say(page, 'cria um card para a dedup da importação')
    await expect(card(1)).toBeVisible()
    await expect(main(3)).toBeVisible()
    await box.press('Enter')
    await reads(page)
    await expect(main(1)).toHaveText('Enviar Enter')
    await expect(main(2)).toHaveText('Fazer merge')
    await expect(main(3)).toHaveText('Criar card')
    // Editar o último pelo botão não leva as teclas para ele: o Enter manda a mensagem, e só ela.
    await card(3).getByRole('button', { name: /^Editar/ }).click()
    await card(3).getByLabel('texto da proposta').fill('Dedup na importação em lote')
    await card(3).getByRole('button', { name: 'Guardar o texto' }).click()
    await expect(card(3).getByText('Texto trocado: confirme de novo.')).toBeVisible()
    await reads(page)
    await card(1).scrollIntoViewIfNeeded()
    await box.press('Enter')
    await expect(card(1).getByTestId('decisao')).toHaveText('Enviado')
    await keyed(2)
    await expect(main(3)).toHaveText('Criar card')
    // No merge, o Enter vazio pede o nome dele, e o nome digitado na caixa o aprova.
    await reads(page)
    await card(2).scrollIntoViewIfNeeded()
    await box.press('Enter')
    await expect(page.locator('.nota.warn').last()).toHaveText('para aprovar, digite o nome do alvo: acme/loja#32')
    await expect(main(3)).toHaveText('Criar card')
    await reads(page)
    await card(2).scrollIntoViewIfNeeded()
    await say(page, 'acme/loja#32')
    await expect(card(2).getByTestId('decisao')).toHaveText('Merge feito')
    // `e` abre o texto no próprio cartão, e `x` recusa o que sobrou.
    await expect(main(3)).toHaveText('Criar card Enter')
    await reads(page)
    await card(3).scrollIntoViewIfNeeded()
    await say(page, 'e')
    await expect(card(3).getByLabel('texto da proposta')).toBeFocused()
    await card(3).getByRole('button', { name: 'Descartar' }).click()
    await say(page, 'x')
    await expect(card(3).getByTestId('decisao')).toHaveText('Recusado')
  } finally {
    await close()
  }
})

test('uma correção termina com um cartão só, e o antigo diz que foi o leme que o tirou', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'responde no fio do time que voltou por outro motivo')
    const send = page.locator('[data-testid^="proposta-"] .acoes').getByRole('button', { name: /^Enviar/ })
    await expect(send).toHaveCount(1)
    await say(page, 'na verdade, manda assim: foi a importação, o PR corrige')
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText('o leme tirou, porque você disse «na verdade, manda assim»')
    await expect(page.getByTestId('proposta-2')).toContainText('Foi a importação em lote')
    await expect(send).toHaveCount(1)
    await reads(page)
    await page.getByLabel('mensagem', { exact: true }).press('Enter')
    await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toHaveText('Enviado')
  } finally {
    await close()
  }
})

test('a caixa de mensagem cresce com o texto e só rola depois de 8 linhas', async () => {
  const { page, close } = await launch()
  try {
    const box = page.getByLabel('mensagem', { exact: true })
    const rolls = () => box.evaluate((el) => el.scrollHeight > el.clientHeight + 1)
    const height = () => box.evaluate((el) => el.clientHeight)
    await box.fill('oi')
    expect(await rolls()).toBe(false)
    const one = await height()
    // Uma linha longa que quebra sozinha na largura da caixa também conta como linhas.
    await box.fill('palavra '.repeat(60))
    expect(await rolls()).toBe(false)
    expect(await height()).toBeGreaterThan(one)
    await box.fill('linha\n'.repeat(3) + 'fim')
    expect(await rolls()).toBe(false)
    await box.fill('linha\n'.repeat(20) + 'fim')
    expect(await rolls()).toBe(true)
  } finally {
    await close()
  }
})

test('palavra a palavra: a resposta aparece enquanto é escrita, e o texto inteiro a substitui', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // Sem piscar: depois da primeira palavra, a tela sempre tem o texto sendo escrito ou a resposta
    // inteira que o substitui, nunca nenhum dos dois.
    await page.evaluate(() => {
      const w = window as unknown as { gap: boolean; seen: boolean; sizes: number[] }
      const before = document.querySelectorAll('.column .md').length
      w.gap = w.seen = false
      w.sizes = []
      new MutationObserver(() => {
        const p = document.querySelector('[data-testid="partial"]')
        if (p) {
          w.seen = true
          const n = p.textContent!.length
          if (n !== w.sizes.at(-1)) w.sizes.push(n)
        } else if (w.seen && document.querySelectorAll('.column .md').length === before) w.gap = true
      }).observe(document.body, { childList: true, subtree: true, characterData: true })
    })
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    // Até a primeira palavra, fica a linha do «pensando…» (e dos passos).
    await expect(page.getByTestId('live')).toBeVisible()
    const partial = page.getByTestId('partial')
    await expect(partial).toHaveText(/^Voltou, mas /)
    // O texto que cresce já sai em markdown, como a resposta inteira.
    await expect(partial.locator('strong')).toHaveText('não pelo mesmo motivo')
    // Ainda escrevendo: o turno não acabou e o texto não chegou inteiro.
    await expect(page.getByTestId('live')).toHaveCount(0)
    expect(await page.getByTestId('rodape').count()).toBe(0)
    const early = (await partial.textContent())!.length
    await expect(reply(page)).toHaveText(FINAL)
    expect(early).toBeLessThan((await reply(page).textContent())!.length)
    await expect(partial).toHaveCount(0)
    await expect(page.getByTestId('rodape')).toHaveCount(1)
    expect(await page.evaluate(() => (window as unknown as { gap: boolean }).gap)).toBe(false)
    // No ritmo de leitura: o texto cresce em muitos passos pequenos, nunca de uma vez. (Ele pode
    // encolher umas letras quando um negrito fecha e os asteriscos somem.)
    const sizes = await page.evaluate(() => (window as unknown as { sizes: number[] }).sizes)
    expect(sizes.slice(1).filter((n, i) => n > sizes[i]).length).toBeGreaterThan(10)
    expect(Math.max(...sizes.slice(1).map((n, i) => n - sizes[i]))).toBeLessThan(60)
  } finally {
    await close()
  }
})

test('o chat nunca trava: outra frente vai na hora, e a mesma frente entra na resposta em andamento', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '@pedidos a tabela_pedidos voltou a duplicar?')
    // Com pedidos pensando, a caixa vazia oferece parar e, com texto, envia; a mensagem para fretes sai na hora.
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await page.getByLabel('mensagem', { exact: true }).fill('@fretes')
    await expect(page.getByRole('button', { name: 'Enviar' })).toBeVisible()
    await say(page, '@fretes e a cotação dos correios?')
    await expect(page.locator('.route', { hasText: '→ fretes · pedida com @' })).toBeVisible()
    expect(await page.getByTestId('rodape').count()).toBe(0)
    // Para a mesma frente, a mensagem entra na resposta em andamento, e a tela diz.
    await say(page, '@pedidos e a importação em lote?')
    await expect(page.getByText(/^na fila: ele a lê na próxima pausa/)).toBeVisible()
    // As duas de pedidos terminam numa resposta só; a de fretes, sem esperar por elas.
    await expect(page.getByTestId('rodape')).toHaveCount(2, { timeout: 20_000 })
    await expect(page.getByTestId('fila')).toHaveCount(0)
    // A de fretes começou antes de qualquer turno acabar.
    const [route, done] = await page.locator('.column > *').evaluateAll((els) => [els.findIndex((e) => e.textContent === '→ fretes · pedida com @'), els.findIndex((e) => e.querySelector('[data-testid=rodape]'))])
    expect(route).toBeGreaterThan(-1)
    expect(route).toBeLessThan(done)
    await expect(page.getByRole('button', { name: /^Parar/ })).toHaveCount(0)
  } finally {
    await close()
  }
})

test('uma conversa só: assunto novo não troca de frente sozinho; só o @frente separa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.getByTestId('rodape')).toHaveCount(1)
    // Nem a tabela de outro assunto, nem «outro assunto» dito com todas as letras, trocam a conversa.
    await say(page, 'outro assunto: a cotação da tabela_fretes atrasou')
    await expect(page.getByTestId('rodape')).toHaveCount(2)
    await expect(page.locator('.route')).toHaveCount(0)
    await expect(page.getByTestId('voltar')).toHaveCount(0)
    await expect(page.getByTestId('front')).toHaveCount(0)
    // Quem quer separar pede a frente, e ela segue nas mensagens seguintes.
    await say(page, '@fretes a cotação atrasou de novo?')
    await expect(page.locator('.route').last()).toHaveText('→ fretes · pedida com @')
    await expect(page.getByTestId('rodape')).toHaveCount(3)
    await say(page, 'e a de ontem?')
    await expect(page.locator('.route').last()).toHaveText('→ fretes · continua')
    await expect(page.getByTestId('front')).toHaveText('fretes')
    await expect(page.getByTestId('rodape')).toHaveCount(4)
  } finally {
    await close()
  }
})
