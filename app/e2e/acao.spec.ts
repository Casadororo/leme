// O cartão de ação (`ActionCard.tsx`): pequeno ao nascer, com retorno na hora do clique, cancelar até a
// escrita passar pelo portão, o link do que foi criado e a conferência que chega depois. O executor é
// o falso do demo, com as esperas que `LEME_DEMO_LENTO_*` liga.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, is, launch, openRow, reads, removeDir, row, say, tell } from './app'

async function propose(page: Page) {
  await expect(page.getByTestId('link')).toHaveText('ligado')
  const box = page.getByLabel('mensagem')
  await box.fill('abre um card no quadro da loja para a dedup em lote')
  await box.press('Enter')
  const card = page.getByTestId('proposta-1')
  await expect(card.getByRole('button', { name: /^Criar/ })).toBeVisible()
  return { card, box }
}

test('o texto exato, o destino e o porquê à vista; «ver tudo» abre a outra opção e «recolher» fecha', async () => {
  const { page, close } = await launch()
  try {
    const { card } = await propose(page)
    await expect(card.getByTestId('texto-do-cartao').locator('p').first()).toHaveText('Dedup na importação em lote')
    await expect(card.getByTestId('texto-do-cartao')).toContainText('Conferir a chave antes de gravar na tabela_pedidos')
    await expect(card.locator('.to b')).toHaveText('acme-loja')
    await expect(card.locator('.to .dim')).toHaveText('coluna de entrada')
    await expect(card.locator('.why')).toHaveText(/^Por quê: .*a alternativa era acme-dados/)
    await expect(card.locator('.alt')).toHaveCount(0)
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('.alt')).toHaveText('Outra opção: acme-dados')
    await expect(card.getByTestId('ver-tudo')).toHaveText('Recolher')
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('.alt')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('criando: o botão vira «Criando…», o resto some e o texto exato fica; o segundo Enter não faz nada', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_ANTES: '4' } })
  try {
    const { card, box } = await propose(page)
    await reads(page)
    await box.press('Enter')
    // Na hora, sem esperar o núcleo.
    const working = card.getByTestId('executando')
    await expect(working).toHaveText('Criando…', { timeout: 500 })
    await expect(working).toBeDisabled()
    // O risco que corre enquanto a ação roda.
    await expect(working.locator('.corre')).toHaveCount(1)
    await expect(card.getByRole('button', { name: /^Recusar/ })).toHaveCount(0)
    await expect(card.getByRole('button', { name: /^Editar/ })).toHaveCount(0)
    await expect(card.locator('.why')).toHaveCount(0)
    await expect(card.getByTestId('ver-tudo')).toHaveCount(0)
    await expect(card.getByTestId('texto-do-cartao')).toContainText('Dedup na importação em lote')
    await expect(card.locator('.to b')).toHaveText('acme-loja')
    // Mais Enters da caixa vazia e o clique de novo: nada, e nenhum «não está esperando decisão».
    await box.press('Enter')
    await box.press('Enter')
    await expect(card.getByTestId('cancelar')).toBeVisible()
    await page.waitForTimeout(400)
    await expect(page.locator('.nota.warn')).toHaveCount(0)
    await expect(working).toHaveText('Criando…')
  } finally {
    await close()
  }
})

test('cancelar antes da escrita: o cartão volta a esperar a decisão, com os botões', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_ANTES: '6' } })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await card.getByTestId('cancelar').click()
    await expect(card.getByTestId('executando')).toHaveText('Cancelando…')
    await expect(card.getByRole('button', { name: /^Criar/ })).toBeVisible({ timeout: 8000 })
    await expect(card.getByRole('button', { name: /^Recusar/ })).toBeVisible()
    await expect(card.getByTestId('decisao')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('depois da escrita não há cancelar; criado com o link, e a conferência chega atrás', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ANTES: '2', LEME_DEMO_LENTO_DEPOIS: '2', LEME_DEMO_LENTO_LEITOR: '4' } })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('cancelar')).toBeVisible()
    // O portão liberou a escrita: o cancelar some da tela.
    await expect(card.getByTestId('cancelar')).toHaveCount(0, { timeout: 5000 })
    // Criado assim que a escrita volta, com o link; a conferência ainda segue atrás.
    await expect(card.getByTestId('decisao')).toContainText('Card criado', { timeout: 10_000 })
    const link = card.getByTestId('abrir-link')
    await expect(link).toHaveText('Abrir no quadro')
    await expect(link).toHaveAttribute('href', 'https://itens.example.test/c/42')
    await expect(link).toHaveAttribute('title', 'itens.example.test')
    await expect(card.getByTestId('conferencia')).toHaveText('conferindo…')
    await expect(card.getByTestId('conferencia')).toHaveText(/^conferido/, { timeout: 15_000 })
    // O botão abre pelo caminho dos outros links: no demo, só se anota.
    await link.click()
    await expect.poll(() => fs.existsSync(path.join(demo, 'links-abertos.txt')) && fs.readFileSync(path.join(demo, 'links-abertos.txt'), 'utf8')).toContain('https://itens.example.test/c/42')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('falhou: diz o motivo e «tentar de novo» roda de novo com o mesmo texto', async () => {
  const demo = demoDir()
  fs.writeFileSync(path.join(demo, 'recusa'), '')
  const { page, close } = await launch({ demo })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('Não deu certo', { timeout: 10_000 })
    await expect(card.getByTestId('decisao')).toContainText('não chamou a ferramenta')
    // A linha dela em «Hoje» leva ao cartão, e não a uma ficha que não tem o que mostrar.
    await page.getByTestId('grupo-terminado').getByRole('button', { name: /, falhou$/ }).first().click()
    await expect(card).toHaveAttribute('data-achei', '')
    await expect(page.getByTestId('ficha')).toHaveCount(0)
    fs.rmSync(path.join(demo, 'recusa'))
    await card.getByTestId('tentar-de-novo').click()
    await expect(card.getByTestId('executando')).toHaveText('Criando…', { timeout: 500 })
    await expect(card.getByTestId('decisao')).toContainText('Card criado', { timeout: 10_000 })
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('recusar vira «Recusado» na hora', async () => {
  const { page, close } = await launch()
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Recusar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('recusado', { timeout: 500 })
    // A linha só abre o texto: nenhum botão decide de novo.
    await expect(card.getByRole('button')).toHaveCount(1)
    await expect(card.getByRole('button', { name: /^(Criar|Recusar|Editar|Tentar)/ })).toHaveCount(0)
  } finally {
    await close()
  }
})

test('recarregar a tela no meio do «Criando…» traz o cartão de volta executando', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_DEPOIS: '4' } })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('executando')).toBeVisible()
    await page.reload()
    const again = page.getByTestId('proposta-1')
    await expect(again.getByTestId('executando')).toHaveText('Criando…')
    await expect(again.getByRole('button', { name: /^Recusar/ })).toHaveCount(0)
    await expect(again.getByTestId('decisao')).toContainText('Card criado', { timeout: 12_000 })
  } finally {
    await close()
  }
})

async function proposeSlack(page: Page, text: string) {
  await expect(page.getByTestId('link')).toHaveText('ligado')
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  const card = page.getByTestId('proposta-1')
  await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible()
  return { card, box }
}

test('o corte diz o que esconde, e uma menção a todo mundo escondida abre o cartão', async () => {
  const { page, close } = await launch()
  try {
    const { card } = await proposeSlack(page, 'avisa só a Ana no canal da loja')
    const text = card.getByTestId('texto-do-cartao')
    // Cabendo, o texto exato aparece inteiro, com o link e a menção, e não há o que dizer que esconde.
    await expect(text).toContainText('https://itens.example.test/c/90 e com @ana.')
    await expect(card.getByTestId('o-que-esconde')).toHaveCount(0)
    // O porquê de um pedido do operador fica no «Ver tudo».
    await expect(card.locator('.why')).toHaveCount(0)
    await card.getByTestId('ver-tudo').click()
    await expect(card.locator('.why')).toHaveText('Por quê: a Ana pediu o aviso dos lotes')
    await expect(card.locator('.tier')).toHaveText('visível a outras pessoas')
    await expect(card.locator('.opens')).toHaveText('Depois: botão «Abrir no conversa»')
    await expect(text).toContainText('@ana')
    // Um texto comprido rola dentro do cartão, que diz que ele continua e o que há nele.
    await card.getByRole('button', { name: /^Editar/ }).click()
    const long = `${Array.from({ length: 30 }, (_, i) => `Linha ${i + 1} do aviso dos lotes.`).join('\n')}\nDetalhes em https://itens.example.test/c/90 e com @ana.`
    await card.getByLabel('texto da proposta').fill(long)
    await card.getByRole('button', { name: 'Guardar o texto' }).click()
    await expect(card.getByText('Texto trocado: confirme de novo.')).toBeVisible()
    await card.getByTestId('ver-tudo').click()
    await expect(card.getByTestId('o-que-esconde')).toHaveText('o texto continua e tem: 1 link, menciona @ana')
    expect(await text.evaluate((e) => e.scrollHeight > e.clientHeight && e.clientHeight <= 321)).toBe(true)
  } finally {
    await close()
  }
  const wide = await launch()
  try {
    const { card } = await proposeSlack(wide.page, 'avisa todo mundo no canal da loja')
    // Escondia o @channel: o cartão nasce aberto, como um T3, sem corte nenhum.
    await expect(card.getByTestId('texto-do-cartao')).toContainText('<!channel>')
    await expect(card.getByTestId('ver-tudo')).toHaveAttribute('aria-expanded', 'true')
    await expect(card.getByTestId('texto-do-cartao')).not.toHaveAttribute('style', /max-height/)
    await expect(card.getByTestId('o-que-esconde')).toHaveCount(0)
  } finally {
    await wide.close()
  }
})

test('o cartão mostra o canal do id, e não o nome que o modelo deu', async () => {
  const { page, close } = await launch()
  try {
    const { card } = await proposeSlack(page, 'avisa no canal trocado que o lote voltou')
    await expect(card.locator('.to')).toHaveText('#geral')
    await expect(card.locator('.warn')).toContainText('chamou este destino de «loja-suporte», mas o id é de #geral')
  } finally {
    await close()
  }
})

test('não sei se saiu: o escritor parou depois do portão; o cartão manda conferir e nada oferece refazer', async () => {
  const demo = demoDir()
  fs.writeFileSync(path.join(demo, 'muda'), '')
  const { page, close } = await launch({ demo })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('não sei se o card saiu', { timeout: 10_000 })
    await expect(card.getByTestId('decisao')).toContainText('confira no destino')
    await expect(card.getByTestId('tentar-de-novo')).toHaveCount(0)
    await expect(card.getByRole('button', { name: /^Criar/ })).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('com o texto ou o quadro em edição, a tecla não decide: nada sai, o foco volta ao que se escrevia e o rodapé diz por quê', async () => {
  const { page, close } = await launch()
  try {
    const { card, box } = await propose(page)
    const why = page.getByTestId('tecla')
    await reads(page)
    await card.getByRole('button', { name: /^Editar/ }).click()
    const draft = card.getByLabel('texto da proposta')
    await draft.fill('Dedup do lote, com a chave conferida')
    // Com o texto por guardar, o botão que cria fica desligado.
    await expect(card.getByRole('button', { name: 'Criar card' })).toBeDisabled()
    for (const key of ['', 'x']) {
      await box.fill(key)
      await box.press('Enter')
      await expect(why).toHaveText('salve ou cancele a edição antes')
      await expect(draft).toBeFocused()
    }
    await expect(draft).toHaveValue('Dedup do lote, com a chave conferida')
    await expect(card.getByTestId('executando')).toHaveCount(0)
    await expect(card.getByTestId('decisao')).toHaveCount(0)
    await box.fill('')
    await card.getByRole('button', { name: 'Descartar' }).click()
    await card.getByRole('button', { name: /^Trocar quadro/ }).click()
    await card.getByRole('button', { name: 'Outro…' }).click()
    await card.locator('input[data-edicao]').fill('acme-dados')
    await box.press('Enter')
    await expect(card.locator('input[data-edicao]')).toBeFocused()
    await expect(card.getByTestId('decisao')).toHaveCount(0)
    // Salvo, o Enter vale para o que está na tela.
    await card.locator('input[data-edicao]').press('Enter')
    await expect(card.locator('.to b')).toHaveText('acme-dados')
    await expect(card.locator('.to .dim')).toHaveText('coluna de entrada')
    await reads(page)
    await box.press('Enter')
    await expect(card.getByTestId('decisao')).toContainText('Card criado')
  } finally {
    await close()
  }
})

test('o Enter cedo demais diz por quê, e quem insiste passa assim que dá tempo de ler', async () => {
  const { page, close } = await launch()
  try {
    const { card, box } = await propose(page)
    await box.press('Enter')
    await expect(page.getByTestId('tecla')).toHaveText('o cartão acabou de aparecer: leia e tecle de novo')
    await expect(card.getByTestId('executando')).toHaveCount(0)
    // Uma tecla a cada 0,4 s, sem parar: se cada uma recomeçasse a contagem, nenhuma decidiria.
    for (let i = 0; i < 5; i++) {
      await page.waitForTimeout(400)
      await box.press('Enter')
    }
    await expect(card.getByTestId('decisao')).toContainText('Card criado', { timeout: 5000 })
    // O motivo de antes sai de baixo da caixa.
    await expect(page.getByTestId('tecla')).toHaveText('')
  } finally {
    await close()
  }
})

test('Enter na caixa vazia decide o cartão que a tela marcou, e o que o núcleo recusa volta ao normal', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('mergeia o acme/loja#32')
    await box.press('Enter')
    const t3 = page.getByTestId('proposta-1')
    await expect(t3.getByRole('button', { name: /^Fazer merge/ })).toBeVisible()
    // Um T3 pede o nome: o Enter da caixa vazia não o marca como rodando, e o cartão segue esperando.
    await reads(page)
    await box.press('Enter')
    await expect(t3.getByTestId('executando')).toHaveCount(0)
    await expect(t3.getByRole('button', { name: /^Fazer merge/ })).toBeVisible()
  } finally {
    await close()
  }
})

test('um erro da ferramenta depois do portão: não sei se saiu, com o texto dela em «O que a ferramenta respondeu», sem refazer', async () => {
  const demo = demoDir()
  fs.writeFileSync(path.join(demo, 'erro'), '')
  const { page, close } = await launch({ demo })
  try {
    const { card } = await propose(page)
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toContainText('pode ter sido criado mesmo assim', { timeout: 10_000 })
    await expect(card.getByTestId('decisao')).not.toContainText('timed out')
    await expect(card.locator('.tool-text summary')).toHaveText('O que a ferramenta respondeu')
    await card.locator('.tool-text summary').click()
    await expect(card.getByTestId('texto-da-ferramenta')).toContainText('Request timed out')
    await expect(card.getByTestId('tentar-de-novo')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o cartão coberto não foi lido: com um painel ou a ficha por cima, o Enter não decide e a tela diz por quê', async () => {
  const { page, close } = await launch()
  try {
    const { card, box } = await propose(page)
    await reads(page)
    const waits = card.getByRole('button', { name: /^Criar/ })
    await page.keyboard.press('Control+m')
    await expect(page.getByRole('heading', { name: 'Frentes' })).toBeVisible()
    await box.press('Enter')
    await expect(page.getByTestId('tecla')).toHaveText('algo cobre o cartão que espera: feche-o para ler e decidir')
    await expect(waits).toBeVisible()
    await page.keyboard.press('Control+m')
    await expect(page.getByRole('dialog', { name: 'Memória' })).toHaveCount(0)
    // Na janela estreita, a ficha fica por cima da conversa. A altura conta a barra da janela: o cartão cabe inteiro,
    // e a tecla decide em vez de só levar até ele.
    await say(page, '/fundo por que a importação em lote duplica?')
    await is(row(page, 'pesquisa'), 'pronto')
    await openRow(row(page, 'pesquisa'))
    await page.setViewportSize({ width: 700, height: 840 })
    await reads(page)
    await box.focus()
    await box.press('Enter')
    await expect(page.getByTestId('tecla').first()).toHaveText('algo cobre o cartão que espera: feche-o para ler e decidir')
    await expect(waits).toBeVisible()
    // Descoberto, a tecla volta a valer.
    await page.getByTestId('ficha').getByRole('button', { name: 'Fechar' }).click()
    await expect(page.getByTestId('ficha')).toHaveCount(0)
    await box.press('Enter')
    await reads(page)
    await box.press('Enter')
    await expect(waits).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o cartão que chegou embaixo do que estava aberto ainda não foi lido: ao fechar, o Enter espera, como na chegada dele', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const [box, config] = [page.getByLabel('mensagem'), page.getByTestId('painel-config')]
    const ask = () => say(page, 'abre um card no quadro da loja para a dedup em lote')
    const open = () => page.getByRole('button', { name: 'Configurações', exact: true }).click()
    for (const [n, whole] of [false, true].entries()) {
      await ask()
      await open()
      if (whole) await config.getByRole('button', { name: 'Todas as configurações' }).click()
      const waits = page.getByTestId(`proposta-${n + 1}`).getByRole('button', { name: /^Criar/ })
      await expect(waits).toBeAttached({ timeout: 30_000 })
      await reads(page)
      await page.keyboard.press('Escape')
      await expect(page.locator('.painel-lado, dialog[open]')).toHaveCount(0)
      await expect(box).toBeFocused()
      await page.keyboard.press('Enter')
      await expect(page.getByTestId('tecla')).toHaveText(/leia e tecle de novo$/)
      await expect(waits).toBeVisible()
      // Lido, a tecla vale.
      await reads(page)
      await page.keyboard.press('Enter')
      await expect(waits).toHaveCount(0)
    }
  } finally {
    await close()
  }
})

test('a ficha que abre estreita a conversa: o texto que deixa de caber diz que continua', async () => {
  const { page, close } = await launch()
  try {
    await say(page, '/fundo por que a importação em lote duplica?')
    await is(row(page, 'pesquisa'), 'pronto')
    const { card } = await propose(page)
    await card.getByRole('button', { name: 'Editar' }).click()
    await card.getByLabel('texto da proposta').fill(`Dedup na importação em lote\n\n${'Conferir a chave antes de gravar na tabela de pedidos, com teste. '.repeat(13)}\n\nAvisar @ana.`)
    await card.getByRole('button', { name: 'Guardar o texto' }).click()
    const cut = card.getByTestId('o-que-esconde')
    const more = card.getByTestId('ver-tudo')
    if ((await more.textContent()) === 'Recolher') await more.click()
    const height = () => card.getByTestId('texto-do-cartao').evaluate((e) => e.scrollHeight)
    expect(await height()).toBeLessThan(320)
    await expect(cut).toHaveCount(0)
    await openRow(row(page, 'pesquisa'))
    await expect.poll(height).toBeGreaterThan(322)
    await expect(cut).toContainText('o texto continua')
  } finally {
    await close()
  }
})

test('o cartão que nasceu na ficha volta à conversa quando ela fecha, e a edição aberta a segura', async () => {
  const { page, close } = await launch()
  try {
    await say(page, '/fundo por que a importação em lote duplica?')
    const job = row(page, 'pesquisa')
    await is(job, 'pronto')
    await openRow(job)
    const sheet = page.getByTestId('ficha')
    await tell(page, 'responde no fio do time que a duplicação voltou por outro motivo')
    await expect(sheet.getByTestId('proposta-1')).toBeVisible({ timeout: 20_000 })
    await expect(page.locator('main').getByTestId('proposta-1')).toHaveCount(0)
    await sheet.getByTestId('proposta-1').getByRole('button', { name: 'Editar' }).click()
    await sheet.getByLabel('texto da proposta').fill('Outro texto')
    await sheet.getByRole('button', { name: 'Fechar' }).click()
    await expect(sheet.getByLabel('texto da proposta')).toHaveValue('Outro texto')
    await expect(sheet.getByLabel('texto da proposta')).toBeFocused()
    await sheet.getByRole('button', { name: 'Descartar' }).click()
    await sheet.getByRole('button', { name: 'Fechar' }).click()
    await expect(sheet).toHaveCount(0)
    const card = page.locator('main').getByTestId('proposta-1')
    await expect(card.getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await card.getByRole('button', { name: 'Recusar' }).click()
    await expect(card).toContainText('recusado')
  } finally {
    await close()
  }
})

test('abrir o que terminou há mais de um dia: a barra já não o tem, e a ficha abre com o resultado', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  try {
    await say(first.page, '/fundo por que a importação em lote duplica?')
    await is(row(first.page, 'pesquisa'), 'pronto')
  } finally {
    await first.close()
  }
  const dir = path.join(demo, 'data', 'tarefas')
  const file = fs.readdirSync(dir).find((f) => /^pesquisa_[^.]+\.json$/.test(f))!
  const task = JSON.parse(fs.readFileSync(path.join(dir, file), 'utf8'))
  const day = 25 * 3_600_000
  for (const k of ['started_at', 'ended_at']) task[k] -= day
  fs.writeFileSync(path.join(dir, file), JSON.stringify(task))
  const again = await launch({ demo })
  try {
    const { page } = again
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(row(page, 'pesquisa')).toHaveCount(0)
    await page.locator('.column').getByRole('button', { name: /^abrir/i }).first().click()
    const sheet = page.getByTestId('ficha')
    await expect(sheet.locator('header h2')).toHaveText(/importação em lote duplica/)
    // O esforço com o nome das Configurações, também numa tarefa antiga.
    await expect(sheet).toContainText(/esforço (baixo|médio|alto|muito alto|máximo)/)
    await expect(sheet.locator('.detalhe')).toContainText('A importação em lote duplica porque grava o pedido antes')
    await expect(sheet.locator('header p')).toContainText('levou')
  } finally {
    await again.close()
    await removeDir(demo)
  }
})
