import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { age, empty, keyFor, layout, needs, nextCard, plain, step, type Chat, type Event, type Item, type Proposal } from '../src/chat'
import { demoDir, launch, reads, removeDir, say } from './app'

// A ordem da conversa, no Node, sem o app: o começo de uma tarefa não aparece, o resultado entra quando ela acaba, e o
// que espera o operador fica sempre junto da caixa.
test('o resultado de uma tarefa entra onde ela acabou, acima do que espera o operador', () => {
  let id = 0
  const event = (kind: string, task: string) => ({ t: 'event', id: ++id, at: 0, ws: 'geral', kind, reference: task, line: task, detail: [], link: null, open: null, task }) as unknown as Event
  const run = (c: Chat, ...ins: unknown[]) => ins.reduce((acc: Chat, o) => step(acc, o as Parameters<typeof step>[1]), c)
  const rows = (c: Chat) => layout(c.items).map((r) => (r.k === 'item' ? r.it.k : r.k === 'ends' ? `ends ${r.es.map((e) => e.task).join('+')}` : r.k))
  const task = (id: string, state: string) => ({ t: 'task', task: { id, state, plan: [], told: [] } })
  const answer = { t: 'text', ws: 'geral', id: 'r', text: 'Mando este aviso.' }
  const card = { t: 'proposal', id: 1, ws: 'geral', at: 0, kind: 'envio', text: 'oi', to: '#loja' }
  const begun = run(empty, { t: 'route', ws: 'geral', why: '', line: '' }, event('trabalho', 'a'), event('trabalho', 'b'))
  // A frente de sempre não se anuncia, e a tarefa que ainda anda só tem lugar para o que não chegou a ela.
  expect(rows(begun)).toEqual(['start', 'start'])
  // As que acabam seguidas ficam juntas, no fim da conversa.
  expect(rows(run(begun, answer, event('tarefa', 'a'), event('tarefa', 'b')))).toEqual(['text', 'ends a+b'])
  // A que terminou em parte, continuou e terminou de novo é uma peça só, a de agora.
  expect(rows(run(begun, event('tarefa', 'a'), answer, event('tarefa', 'b'), event('tarefa', 'a')))).toEqual(['text', 'ends b+a'])
  // A pergunta e o cartão, com a resposta que o propôs, ficam embaixo do que chega depois deles.
  const waits = run(begun, task('c', 'precisa de você'), event('pergunta', 'c'), event('trabalho', 'd'), answer, card)
  expect(rows(run(waits, event('tarefa', 'a'), event('tarefa', 'b')))).toEqual(['ends a+b', 'ask', 'start', 'text', 'card'])
  // Respondida, a pergunta já é conversa: o que chega vem depois dela.
  expect(rows(run(waits, task('c', 'rodando'), event('tarefa', 'a')))).toEqual(['start', 'ask', 'start', 'ends a', 'text', 'card'])
  // Ao reabrir, o cartão que espera fica abaixo da divisa.
  expect(rows(run(empty, answer, card, { t: 'note', level: 'rule', text: '' }))).toEqual(['text', 'note', 'card'])
  // O fim de uma ação não se repete embaixo do cartão dela, tenha dado certo ou não; sem o cartão à vista, aparece.
  const failed = { t: 'decided', id: 1, status: 'falhou', line: 'não enviou', link: null, retry: true, check: false }
  expect(rows(run(empty, answer, card, failed, event('tarefa', 'envio:x')))).toEqual(['text', 'card'])
  expect(rows(run(empty, answer, event('tarefa', 'envio:x')))).toEqual(['text', 'ends envio:x'])
})

test('o começo de uma tarefa não entra no meio da resposta que a abriu, chegue quando chegar', () => {
  const [mine, answers, text, done] = [{ t: 'mine', text: 'investiga', id: 'm', images: [], ws: '' }, { t: 'answers', ws: 'geral', id: 'm' }, { t: 'text', ws: 'geral', text: 'Abri uma análise.', brief: false }, { t: 'done', ws: 'geral', tools: [], memory: [], secs: 1, cost: 0, line: '', work: '' }]
  const begun = { t: 'event', id: 1, at: 0, ws: 'geral', kind: 'analise', line: '', detail: [], items: [], task: 'a' }
  const kinds = (...outs: unknown[]) => outs.reduce((c: Chat, o) => step(c, o as Parameters<typeof step>[1]), empty).items.map((it) => it.k)
  for (const outs of [[begun, text, done], [text, begun, done], [text, done, begun]]) {
    expect(kinds(mine, answers, ...outs)).toEqual(['mine', 'text', 'done', 'event'])
    // O que ela achou vem embaixo dela.
    expect(kinds(mine, answers, ...outs, answers, text, done)).toEqual(['mine', 'text', 'done', 'event', 'text', 'done'])
  }
})

test('um aviso se lê sem a hora nem a frente que o núcleo põe antes dele', () => {
  const of = (line: string, ws: string | null) => plain({ line, ws } as unknown as Event)
  expect(of('09:12 · pedidos · lembrete: conferir a versão', 'pedidos')).toBe('Lembrete: conferir a versão')
  expect(of('2026-12-21 19:07 · desde ontem: 1 PR mergeado', null)).toBe('Desde ontem: 1 PR mergeado')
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

test('a conversa: a resposta com os passos dobrados, evento e o cartão decidido', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    await expect(page.locator('.mine').last()).toHaveText('a tabela_pedidos voltou a duplicar?')
    await expect(reply(page)).toHaveText(FINAL)
    // Uma conversa só: citar a tabela de um assunto não troca de frente, e a de sempre não se anuncia.
    await expect(page.getByTestId('front')).toHaveCount(0)
    // No rodapé da resposta, só o que ela usou: o tempo e o custo ficam nos passos.
    await expect(page.getByTestId('rodape')).toHaveText('lembrou 5')

    await expect(page.locator('.event').last()).toHaveText('Desde ontem às 19:07: 1 PR mergeado (acme/loja#31)')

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
    await expect(card.getByTestId('decisao')).toContainText('Enviado em #loja-suporte')
    await expect(card.getByTestId('abrir-link')).toHaveText('Abrir no itens.example.test')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/)
    // Virou uma linha, que só abre o texto que saiu.
    await expect(card.getByRole('button')).toHaveCount(1)
    await card.getByTestId('decisao').click()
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
    await expect(second.getByTestId('decisao')).toContainText('recusado')

    // Recarregar a interface traz a conversa de volta do núcleo.
    await page.reload()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toContainText('Enviado em #loja-suporte')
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
      await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toContainText('recusado')
      const card = page.getByTestId('proposta-1')
      await expect(card.getByRole('button', { name: /^Enviar/ })).toBeInViewport()
      // O /clear limpa a conversa, e o cartão fica: limpar a tela não é decidir.
      await expect(page.locator('.event')).toHaveCount(1)
      await say(page, '/clear')
      await expect(page.locator('.column > *')).toHaveCount(1)
      await reads(page)
      await page.getByLabel('mensagem', { exact: true }).press('Enter')
      await expect(card.getByTestId('decisao')).toContainText('Enviado em #loja-suporte')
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
    // Três pedidos empilhados: a mensagem, o merge e o card, que chega por último. Com duas respostas abertas, sobra uma
    // vaga: os três vão um por vez, e os cartões chegam na ordem deles.
    for (const what of ['os pedidos', 'a cotação']) await say(page, `confere ${what} até eu parar`)
    await say(page, 'responde no fio do time que voltou por outro motivo')
    await say(page, 'mergeia o acme/loja#32')
    await say(page, 'cria um card para a dedup da importação')
    await expect(card(1)).toBeVisible()
    await expect(main(3)).toBeVisible()
    await box.press('Enter')
    await page.getByRole('button', { name: 'Parar', exact: true }).click()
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
    await expect(card(1).getByTestId('decisao')).toContainText('Enviado em #loja-suporte')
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
    await expect(card(2).getByTestId('decisao')).toContainText('entrou')
    // `e` abre o texto no próprio cartão, e `x` recusa o que sobrou.
    await expect(main(3)).toHaveText('Criar card Enter')
    await reads(page)
    await card(3).scrollIntoViewIfNeeded()
    await say(page, 'e')
    await expect(card(3).getByLabel('texto da proposta')).toBeFocused()
    await card(3).getByRole('button', { name: 'Descartar' }).click()
    // Fechada a edição, o cartão muda de altura: como nos outros, a tecla só vale com ele parado e inteiro à vista.
    await reads(page)
    await card(3).scrollIntoViewIfNeeded()
    await say(page, 'x')
    await expect(card(3).getByTestId('decisao')).toContainText('recusado')
  } finally {
    await close()
  }
})

test('uma correção troca o cartão: o antigo vira linha, o Enter espera a leitura do novo, e o tirado volta', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'responde no fio do time que voltou por outro motivo')
    const send = page.locator('[data-testid^="proposta-"] .acoes').getByRole('button', { name: /^Enviar/ })
    await expect(send).toHaveCount(1)
    await say(page, 'na verdade, manda assim: foi a importação, o PR corrige')
    await expect(page.getByTestId('proposta-2')).toContainText('Foi a importação em lote')
    // O Enter de quem ia mandar o antigo não aprova o que entrou no lugar antes de ele ser lido.
    const box = page.getByLabel('mensagem', { exact: true })
    await box.press('Enter')
    await expect(page.getByText('o cartão acabou de aparecer: leia e tecle de novo')).toBeVisible()
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toContainText('trocado pelo de baixo')
    await expect(send).toHaveCount(1)
    await say(page, 'já avisei por fora')
    await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toContainText('o leme tirou: o aviso já saiu por fora')
    await expect(send).toHaveCount(0)
    await page.getByTestId('proposta-2').getByRole('button', { name: 'trazer de volta' }).click()
    await expect(send).toHaveCount(1)
    const back = page.getByTestId('proposta-1').getByRole('button', { name: 'trazer de volta' })
    await expect(back).toHaveCount(1)
    await reads(page)
    await box.press('Enter')
    await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toContainText('Enviado em #loja-suporte')
    // O de baixo saiu: o trocado não volta mais, e a linha diz por quê.
    await expect(back).toHaveCount(0)
    await expect(page.getByTestId('proposta-1').getByTestId('decisao')).toContainText('que já foi feito')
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
          // A tabela entra de linha em linha, cada uma inteira: o ritmo é o do texto corrido.
          const n = p.textContent!.length - (p.querySelector('table')?.textContent!.length ?? 0)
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
    // No ritmo de leitura: o texto cresce em muitos passos pequenos, nunca de uma vez.
    const sizes = await page.evaluate(() => (window as unknown as { sizes: number[] }).sizes)
    expect(sizes.slice(1).filter((n, i) => n > sizes[i]).length).toBeGreaterThan(10)
    expect(Math.max(...sizes.slice(1).map((n, i) => n - sizes[i]))).toBeLessThan(60)
  } finally {
    await close()
  }
})

test('na mesma frente, cada mensagem começa na hora, embaixo dela, e uma se para sem parar a outra', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const under = (text: string) => page.locator('.column > .minha', { hasText: text }).locator('xpath=following-sibling::*[contains(@class, "resposta")][last()]')
    const stop = page.getByRole('button', { name: 'Parar só esta resposta' })
    await say(page, 'confere os pedidos até eu parar')
    await expect(under('os pedidos').getByTestId('partial')).toContainText('A duplicação voltou pela')
    // Sozinha, quem para é o botão da caixa.
    await expect(stop).toHaveCount(0)
    await say(page, 'confere a cotação até eu parar')
    await expect(page.getByTestId('partial')).toHaveCount(2)
    await expect(page.getByTestId('fila')).toHaveCount(0)
    await expect(stop).toHaveCount(2)
    await stop.first().click()
    await expect(page.locator('.column').getByText('Interrompida.')).toHaveCount(1)
    await expect(under('a cotação').getByTestId('partial')).toBeVisible()
    await expect(page.getByTestId('partial')).toHaveCount(1)
    await expect(stop).toHaveCount(0)
    await page.getByRole('button', { name: 'Parar', exact: true }).click()
    await expect(page.locator('.column').getByText('Interrompida.')).toHaveCount(2)
    // O nome de dentro do turno não aparece em lugar nenhum.
    await expect(page.locator('.column')).not.toContainText('geral')
  } finally {
    await close()
  }
})

test('o chat nunca trava: outra frente vai na hora, e a correção entra na resposta em andamento', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '@pedidos a tabela_pedidos voltou a duplicar?')
    // Com pedidos pensando, a caixa vazia oferece parar e, com texto, envia; a mensagem para fretes sai na hora.
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await page.getByLabel('mensagem', { exact: true }).fill('@fretes')
    await expect(page.getByRole('button', { name: 'Enviar' })).toBeVisible()
    await say(page, '@fretes e a cotação dos correios?')
    // As duas respondem ao mesmo tempo, cada uma embaixo da mensagem dela.
    const asks = (text: string) => page.locator('.column > .minha', { hasText: text })
    const under = (text: string) => asks(text).locator('xpath=following-sibling::*[1][contains(@class, "resposta")]')
    await expect(under('voltou a duplicar').locator('.passo, .text')).toBeVisible()
    await expect(under('cotação').locator('.passo, .text')).toBeVisible()
    expect(await page.getByTestId('rodape').count()).toBe(0)
    // A que corrige o que se responde entra naquela resposta, e o recibo dela diz que espera.
    await say(page, '@pedidos na verdade, é na importação em lote')
    await expect(asks('importação em lote').getByTestId('fila')).toHaveText('na fila, respondo em seguida')
    // Cada uma termina com a resposta embaixo dela; a de fretes, sem esperar pelas de pedidos. Com a resposta ali, nenhum
    // recibo repete que foi respondida.
    await expect(page.getByTestId('rodape')).toHaveCount(2, { timeout: 20_000 })
    await expect(page.getByTestId('fila')).toHaveCount(0)
    await expect(under('cotação').getByTestId('rodape')).toHaveCount(1)
    await expect(under('importação em lote').getByTestId('rodape')).toHaveCount(1)
    await expect(under('voltou a duplicar').locator('.text')).toHaveCount(1)
    await expect(page.getByTestId('recibo')).toHaveCount(0)
    // Aberta de novo, a conversa tem a mesma ordem e os mesmos recibos.
    const order = () => page.locator('.column').evaluate((col) => Array.from(col.querySelectorAll('.mine, .recibo, .resposta .text'), (el) => el.textContent))
    let before = await order()
    // O texto terminou de aparecer: duas leituras iguais, com um tempo entre elas também na primeira vez.
    const still = async () => {
      await page.waitForTimeout(700)
      return JSON.stringify(before) === JSON.stringify((before = await order()))
    }
    await expect.poll(still).toBe(true)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect.poll(order).toEqual(before)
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
    await expect(page.getByTestId('voltar')).toHaveCount(0)
    await expect(page.getByTestId('front')).toHaveCount(0)
    // Quem quer separar pede a frente, e ela segue nas mensagens seguintes.
    await say(page, '@fretes a cotação atrasou de novo?')
    await expect(page.getByTestId('front')).toHaveText('fretes')
    await expect(page.getByTestId('rodape')).toHaveCount(3)
    await say(page, 'e a de ontem?')
    await expect(page.getByTestId('rodape')).toHaveCount(4)
    await expect(page.getByTestId('front')).toHaveText('fretes')
  } finally {
    await close()
  }
})
