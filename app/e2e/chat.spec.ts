import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { age, empty, keyFor, layout, nextCard, step, waitingCards, type Chat, type Event, type Item, type Proposal } from '../src/chat'
import { demoDir, launch, reads, removeDir } from './app'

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
  const mine: Parameters<typeof step>[1] = { t: 'mine', text: 'e no frete?', images: [] }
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
  expect(run(read, { t: 'note', level: 'dim', text: 'x' }).tapAt).toBe(0)
  // Com uma tarefa aberta, o cartão dela fica nela, e o das outras espera na principal, contado.
  const task = { id: 'trabalho:1' } as unknown as Chat['task']
  const open = run({ ...empty, task }, card(4, 'pedidos'), card(5, 'trabalho:1'))
  expect([key(open), waitingCards(open)]).toEqual([5, 1])
  // Ao voltar à principal, o que ainda espera na tarefa vem junto.
  const back = run(open, { t: 'front', ws: 'geral', links: [], task: null })
  expect([key(back), waitingCards(back), back.sides['trabalho:1'].length]).toEqual([4, 2, 0])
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

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

/** A última resposta inteira do cérebro (não a que ainda está sendo escrita, nem uma nota). */
const reply = (page: Page) => page.locator('.column > .text:not(.partial):not(.note)').last()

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
    await expect(page.getByTestId('front')).toHaveText('geral')
    await expect(page.locator('.route')).toHaveCount(0)

    // Os passos dobram numa linha que abre com um clique.
    const steps = page.locator('.done summary').last()
    await expect(steps).toHaveText(/^lembrou 5 · \d+,\d s · US\$ 0,031$/)
    await expect(page.locator('.done ol').last()).toBeHidden()
    await steps.click()
    await expect(page.locator('.done ol').last().locator('li')).toHaveText(['procurou na memória', 'consultou a memória', 'consultou a memória'])

    await expect(page.locator('.event').last()).toHaveText(/desde ontem às 19:07: 1 PR mergeado \(acme\/loja#31\)$/)

    // O cartão: editar troca o texto e pede a decisão de novo; Enviar manda pelo enviador.
    await say(page, 'responde no fio do time que voltou por outro motivo')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('.to')).toHaveText('#loja-suporte · no fio «Alguém viu pedido duplicado de novo hoje?»')
    // O turno leu o Slack, mas o Enter de um envio é a regra: nem o cartão nem a linha do turno falam em «contaminado».
    await expect(card.locator('.warn')).toHaveCount(0)
    await expect(page.locator('.done .warn')).toHaveCount(0)
    await card.getByRole('button', { name: /^Editar/ }).click()
    await card.getByLabel('texto da proposta').fill('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: 'Salvar' }).click()
    await expect(card.locator('blockquote')).toHaveText('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: /^Enviar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('Enviado')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no itens.example.test')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
    await expect(card.getByRole('button')).toHaveCount(0)

    // As teclas da TUI valem aqui: `x` recusa o cartão que espera.
    await say(page, 'responde no fio de novo')
    const second = page.getByTestId('proposta-2')
    await expect(second.getByRole('button', { name: /^Enviar/ })).toBeVisible()
    // Antes de dar tempo de ler, a tecla não vale, e fica na caixa.
    await say(page, 'x')
    await expect(page.getByLabel('mensagem')).toHaveValue('x')
    await expect(page.getByTestId('tecla')).toHaveText('o cartão acabou de aparecer: leia e tecle de novo')
    await reads(page)
    await page.getByLabel('mensagem').press('Enter')
    await expect(second.getByTestId('decisao')).toHaveText('Recusado')

    // Recarregar a interface traz a conversa de volta do núcleo.
    await page.reload()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText('Enviado')
    await expect(page.locator('.done')).toHaveCount(3)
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
      await expect(page.locator('.done')).toHaveCount(4)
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
        await page.getByLabel('mensagem').focus()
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
      await expect(page.locator('.done .warn')).toHaveCount(0)
      // O recusado volta recusado, e o que esperava continua esperando, com os botões, no fim da conversa.
      await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toHaveText('Recusado')
      const card = page.getByTestId('proposta-1')
      await expect(card.getByRole('button', { name: /^Enviar/ })).toBeInViewport()
      // O /clear limpa a conversa, e o cartão fica: limpar a tela não é decidir.
      await expect(page.locator('.event')).toHaveCount(1)
      await say(page, '/clear')
      await expect(page.locator('.column > *')).toHaveCount(1)
      await reads(page)
      await page.getByLabel('mensagem').press('Enter')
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
      await expect(page.getByText(/^leme · frentes: /)).toBeVisible()
      await expect(page.locator('.mine, .route, .text, .done, .card, .note:not(.dim):not(.rule)')).toHaveCount(0)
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
    const box = page.getByLabel('mensagem')
    const card = (n: number) => page.getByTestId(`proposta-${n}`)
    const main = (n: number) => card(n).locator('footer .primary')
    // Três pedidos empilhados: a mensagem, o merge e o card, que chega por último.
    await say(page, 'responde no fio do time que voltou por outro motivo')
    await say(page, 'mergeia o acme/loja#32')
    await say(page, 'cria um card para a dedup da importação')
    await expect(card(1)).toBeVisible()
    await expect(main(3)).toBeVisible()
    await box.press('Enter')
    await reads(page)
    await expect(main(1)).toHaveText('Enviar Enter')
    await expect(main(2)).toHaveText('Mergear')
    await expect(main(3)).toHaveText('Criar')
    // Editar o último pelo botão não leva as teclas para ele: o Enter manda a mensagem, e só ela.
    await card(3).getByRole('button', { name: /^Editar/ }).click()
    await card(3).getByLabel('texto da proposta').fill('Dedup na importação em lote')
    await card(3).getByRole('button', { name: 'Salvar' }).click()
    await expect(card(3).getByText('editado · pede o Enter de novo')).toBeVisible()
    await reads(page)
    await card(1).scrollIntoViewIfNeeded()
    await box.press('Enter')
    await expect(card(1).getByTestId('decisao')).toHaveText('Enviado')
    await expect(main(2)).toHaveText('Mergear Enter')
    await expect(main(3)).toHaveText('Criar')
    // No merge, o Enter vazio pede o nome dele, e o nome digitado na caixa o aprova.
    await reads(page)
    await card(2).scrollIntoViewIfNeeded()
    await box.press('Enter')
    await expect(page.locator('.note.warn').last()).toHaveText('para aprovar, digite o nome do alvo: acme/loja#32')
    await expect(main(3)).toHaveText('Criar')
    await reads(page)
    await card(2).scrollIntoViewIfNeeded()
    await say(page, 'acme/loja#32')
    await expect(card(2).getByTestId('decisao')).toHaveText('Mergeado')
    // `e` abre o texto no próprio cartão, e `x` recusa o que sobrou.
    await expect(main(3)).toHaveText('Criar Enter')
    await reads(page)
    await card(3).scrollIntoViewIfNeeded()
    await say(page, 'e')
    await expect(card(3).getByLabel('texto da proposta')).toBeFocused()
    await card(3).getByRole('button', { name: 'Cancelar' }).click()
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
    const send = page.locator('[data-testid^="proposta-"] footer').getByRole('button', { name: /^Enviar/ })
    await expect(send).toHaveCount(1)
    await say(page, 'na verdade, manda assim: foi a importação, o PR corrige')
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText('o leme tirou, porque você disse «na verdade, manda assim»')
    await expect(page.getByTestId('proposta-2')).toContainText('Foi a importação em lote')
    await expect(send).toHaveCount(1)
    await reads(page)
    await page.getByLabel('mensagem').press('Enter')
    await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toHaveText('Enviado')
  } finally {
    await close()
  }
})

test('a caixa de mensagem cresce com o texto e só rola depois de 8 linhas', async () => {
  const { page, close } = await launch()
  try {
    const box = page.getByLabel('mensagem')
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
      const before = document.querySelectorAll('.column > .md').length
      w.gap = w.seen = false
      w.sizes = []
      new MutationObserver(() => {
        const p = document.querySelector('[data-testid="partial"]')
        if (p) {
          w.seen = true
          const n = p.textContent!.length
          if (n !== w.sizes.at(-1)) w.sizes.push(n)
        } else if (w.seen && document.querySelectorAll('.column > .md').length === before) w.gap = true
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
    expect(await page.locator('.done').count()).toBe(0)
    const early = (await partial.textContent())!.length
    await expect(reply(page)).toHaveText(FINAL)
    expect(early).toBeLessThan((await reply(page).textContent())!.length)
    await expect(partial).toHaveCount(0)
    await expect(page.locator('.done')).toHaveCount(1)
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

test('o chat nunca trava: outra frente vai na hora, a mesma frente espera na fila', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '@pedidos a tabela_pedidos voltou a duplicar?')
    // Com pedidos pensando, a caixa envia e oferece parar; a mensagem para fretes sai na hora.
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Enviar' })).toBeVisible()
    await say(page, '@fretes e a cotação dos correios?')
    await expect(page.locator('.route', { hasText: '→ fretes · pedida com @' })).toBeVisible()
    expect(await page.locator('.done').count()).toBe(0)
    // Para a mesma frente, a mensagem espera na fila dela, e a tela diz.
    await say(page, '@pedidos e a importação em lote?')
    await expect(page.getByText('na fila: vai quando o anterior terminar')).toBeVisible()
    // As três terminam: a de fretes sem esperar pedidos, e a segunda de pedidos depois da primeira.
    await expect(page.locator('.done')).toHaveCount(3, { timeout: 20_000 })
    const rows = await page.locator('.column > *').evaluateAll((els) => els.map((e) => `${e.className}|${e.textContent}`))
    const at = (want: string) => rows.findIndex((r) => r.startsWith(want))
    // A de fretes começou antes de qualquer turno acabar; a segunda de pedidos, só depois do primeiro.
    expect(at('route|→ fretes · pedida com @')).toBeLessThan(at('done think|'))
    expect(rows.slice(at('done think|')).filter((r) => r.startsWith('route|→ pedidos · pedida com @'))).toHaveLength(1)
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
    await expect(page.locator('.done')).toHaveCount(1)
    // Nem a tabela de outro assunto, nem «outro assunto» dito com todas as letras, trocam a conversa.
    await say(page, 'outro assunto: a cotação da tabela_fretes atrasou')
    await expect(page.locator('.done')).toHaveCount(2)
    await expect(page.locator('.route')).toHaveCount(0)
    await expect(page.getByTestId('voltar')).toHaveCount(0)
    await expect(page.getByTestId('front')).toHaveText('geral')
    // Quem quer separar pede a frente, e ela segue nas mensagens seguintes.
    await say(page, '@fretes a cotação atrasou de novo?')
    await expect(page.locator('.route').last()).toHaveText('→ fretes · pedida com @')
    await expect(page.locator('.done')).toHaveCount(3)
    await say(page, 'e a de ontem?')
    await expect(page.locator('.route').last()).toHaveText('→ fretes · continua')
    await expect(page.getByTestId('front')).toHaveText('fretes')
    await expect(page.locator('.done')).toHaveCount(4)
  } finally {
    await close()
  }
})
