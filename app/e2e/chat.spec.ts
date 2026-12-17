import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { layout, type Event, type Item } from '../src/chat'
import { demoDir, launch } from './app'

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
    { k: 'text', text: 'Comecei a pesquisa.' },
    done('geral'),
  ]
  expect(kinds(turn)).toEqual(['mine', 'route', 'text', 'done', 'start'])
  // A tarefa de outra frente, ou fora de um turno, fica onde chegou.
  expect(kinds([...turn.slice(0, 2), start('pedidos', 'pesquisa:2'), ...turn.slice(3)])).toEqual(['mine', 'route', 'start', 'text', 'done'])
  // Um turno cortado (sem o fim) não prende o bloco: a rota seguinte da frente o solta antes dela.
  expect(kinds([...turn.slice(0, 4), { k: 'route', ws: 'geral', why: '', line: '' }])).toEqual(['mine', 'route', 'text', 'start', 'route'])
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
    const route = page.locator('.route').last()
    await expect(route).toHaveText('→ pedidos · por tabela:tabela_pedidos')
    await expect(reply(page)).toHaveText(FINAL)
    await expect(page.getByTestId('front')).toHaveText('pedidos')
    // A rota vem antes da resposta.
    const order = await page.locator('.column > *').evaluateAll((els) => els.map((e) => e.className))
    expect(order.indexOf('route')).toBeLessThan(order.indexOf('text md'))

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
    await expect(card.getByText('⚠ turno contaminado: entrou texto de terceiros neste turno')).toBeVisible()
    await expect(page.locator('.done .warn').last()).toHaveText('⚠ turno contaminado: entrou texto de terceiros')
    await card.getByRole('button', { name: /^Editar/ }).click()
    await card.getByLabel('texto da proposta').fill('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: 'Salvar' }).click()
    await expect(card.locator('blockquote')).toHaveText('Voltou pela importação em lote; correção no acme/loja#31.')
    await card.getByRole('button', { name: /^Enviar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('✓ enviado e conferido em #loja-suporte · no fio «Alguém viu pedido duplicado de novo hoje?»')
    await expect(card.getByRole('button')).toHaveCount(0)

    // As teclas da TUI valem aqui: `x` recusa o cartão que espera; outra mensagem o faria expirar.
    await say(page, 'responde no fio de novo')
    const second = page.getByTestId('proposta-2')
    await expect(second.getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await say(page, 'x')
    await expect(second.getByTestId('decisao')).toHaveText('proposta 2 recusada')

    // Recarregar a interface traz a conversa de volta do núcleo.
    await page.reload()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toHaveText(/^✓ enviado/)
    await expect(page.locator('.route')).toHaveCount(3)
  } finally {
    await close()
  }
})

test('fechar e reabrir: a conversa volta com o cartão expirado; o /clear limpa e continua limpo', async () => {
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
      await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    } finally {
      await app.close()
    }

    app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await expect(page.locator('.mine')).toHaveText(['a tabela_pedidos voltou a duplicar?', 'responde no fio do time que voltou por outro motivo'])
      await expect(page.getByText(/^Voltou, mas não pelo mesmo motivo/)).toBeVisible()
      await expect(page.locator('.done .warn')).toHaveText('⚠ turno contaminado: entrou texto de terceiros')
      // O cartão da execução anterior volta expirado, sem botões.
      const card = page.getByTestId('proposta-1')
      await expect(card.getByTestId('decisao')).toHaveText('proposta 1 expirou: era de uma execução anterior, nada foi feito')
      await expect(card.getByRole('button')).toHaveCount(0)
      await expect(card.getByText('⚠ turno contaminado: entrou texto de terceiros neste turno')).toBeVisible()
      // Enter na caixa vazia não o envia: o núcleo lê as linhas em ordem, então quando o /custo
      // responde, o Enter já passou.
      await page.getByLabel('mensagem').press('Enter')
      await say(page, '/custo')
      await expect(page.getByText(/^nesta conversa: /)).toBeVisible()
      await expect(page.getByText(/enviado/)).toHaveCount(0)
      // O resumo da primeira abertura volta uma vez só; o /clear deixa a tela vazia.
      await expect(page.locator('.event')).toHaveCount(1)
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
    fs.rmSync(demo, { recursive: true, force: true })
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
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    // Com pedidos pensando, a caixa envia e oferece parar; a mensagem para fretes sai na hora.
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Enviar' })).toBeVisible()
    await say(page, '@fretes e a cotação dos correios?')
    await expect(page.locator('.route', { hasText: '→ fretes · pedida com @' })).toBeVisible()
    expect(await page.locator('.done').count()).toBe(0)
    // Para a mesma frente, a mensagem espera na fila dela, e a tela diz.
    await say(page, '@pedidos e a importação em lote?')
    await expect(page.getByText('na fila de pedidos: vai quando o turno de lá terminar')).toBeVisible()
    // As três terminam: a de fretes sem esperar pedidos, e a segunda de pedidos depois da primeira.
    await expect(page.locator('.done')).toHaveCount(3, { timeout: 20_000 })
    const rows = await page.locator('.column > *').evaluateAll((els) => els.map((e) => `${e.className}|${e.textContent}`))
    const at = (want: string) => rows.findIndex((r) => r.startsWith(want))
    // A de fretes começou antes de qualquer turno acabar; a segunda de pedidos, só depois do primeiro.
    expect(at('route|→ fretes · pedida com @')).toBeLessThan(at('done think|'))
    expect(at('route|→ pedidos · pedida com @')).toBeGreaterThan(at('done think|'))
    await expect(page.getByRole('button', { name: /^Parar/ })).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o fio fica na frente; a troca que o operador não pediu se destaca e se desfaz', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.locator('.done')).toHaveCount(1)
    // A tabela de fretes no meio do fio não tira a conversa de pedidos.
    await say(page, 'e a tabela_fretes, também duplica?')
    await expect(page.locator('.route').last()).toHaveText('→ pedidos · continua')
    await expect(page.locator('.done')).toHaveCount(2)
    await expect(page.getByTestId('voltar')).toHaveCount(0)
    // Uma abertura de assunto novo troca sozinha: a linha diz e oferece voltar.
    await say(page, 'outro assunto: a cotação da tabela_fretes atrasou')
    const switched = page.locator('.route.switched')
    await expect(switched).toHaveText('→ fretes · por tabela:tabela_fretesvoltar para pedidos')
    await expect(page.getByTestId('front')).toHaveText('fretes')
    await expect(page.locator('.done')).toHaveCount(3)
    await page.getByTestId('voltar').click()
    await expect(page.locator('.route').last()).toHaveText('→ pedidos · movida')
    await expect(page.getByTestId('front')).toHaveText('pedidos')
    await expect(page.locator('.done')).toHaveCount(4)
  } finally {
    await close()
  }
})
