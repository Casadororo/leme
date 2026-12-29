import { expect, test, type Locator } from '@playwright/test'
import fs from 'node:fs'
import { afterStep, asks, BYPASS, closed, demoDir, gateLog, holdBypass, is, launch, openRow, removeDir, row, say, stuck, tell } from './app'

const block = '[data-testid^="bloco-trabalho:"]'

test('começar um trabalho: direto quando o operador pede; a ideia do leme é uma frase, e o «pode» a começa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // O operador pede: o trabalho começa na hora e entra na barra, sem nome de programa nem id.
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const jobs = row(page, 'trabalho')
    await expect(jobs.locator('b')).toHaveText('listar a raiz')
    await is(jobs, 'rodando')
    await expect(jobs.locator('.tempo')).toHaveText(/^\d+ s$/)
    // A ficha diz onde.
    await openRow(jobs)
    await expect(page.getByTestId('ficha').locator('header p')).toHaveText(/^loja · há \d+ s, rodando$/)
    await page.keyboard.press('Escape')
    // Cada mensagem só depois de o turno anterior acabar (o rodapé). Antes disso ela corre ao lado dele, e o
    // «pode» curto não diz a qual das duas respostas se refere: vira cartão.
    const done = page.locator('.meio').getByTestId('rodape')
    await expect(done).toHaveCount(1)

    // A ideia é do leme: uma frase de oferta no fim da resposta, sem cartão e sem botão.
    await say(page, 'sugira um trabalho para a importação em lote')
    const reply = page.locator('.column > .resposta:not(.escreve) .text').last()
    await expect(reply).toHaveText(/Se for para corrigir já, abro um trabalho na acme\/loja/)
    await expect(done).toHaveCount(2)
    await expect(page.locator('[data-testid^="proposta-"]')).toHaveCount(0)
    await expect(jobs).toHaveCount(1)
    // O «pode» do operador começa o trabalho como pedido dele, sem cartão.
    await say(page, 'pode')
    await expect(jobs.locator('b').filter({ hasText: 'importação em lote' })).toBeVisible()
    await expect(jobs).toHaveCount(2)
    await expect(page.getByTestId('grupo-rodando').locator('h3')).toHaveText('Em andamento 2')
    await expect(page.locator('[data-testid^="proposta-"]')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o trabalho com um passo para depois: a barra diz o que vem, e, parado, o passo fica esperando', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const jobs = row(page, 'trabalho')
    await is(jobs, 'rodando')
    await afterStep(demo, jobs)
    await openRow(jobs)
    await page.getByTestId('ficha').getByRole('button', { name: /^parar/i }).click()
    await expect(page.locator('[data-testid^="bloco-trabalho:"]')).toContainText('Ficou esperando: «depois me propõe uma mensagem', { timeout: 20_000 })
  } finally {
    await close()
  }
})

test('o trabalho de resposta longa: o resumo com «Abrir», e a pergunta dele à vista', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para olhar arquivo por arquivo na loja')
    const result = page.locator('section[data-testid^="bloco-trabalho:"]')
    await expect(result).toContainText('Quer que eu olhe também as pastas?', { timeout: 30_000 })
    await expect(result.getByRole('button', { name: 'Abrir' })).toBeVisible()
    // O relatório inteiro, doze vezes a mesma frase, fica para «Abrir».
    expect((await result.innerText()).match(/olhei um por um/g)?.length ?? 0).toBeLessThan(6)
  } finally {
    await close()
  }
})

test('o trabalho que terminou: pronto na barra, e um resultado só na conversa, com o resumo', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    // O demo termina o trabalho em 3 s; o leme lê o fim, o modelo leve resume e a tarefa fica pronta.
    const job = row(page, 'trabalho')
    await expect(job.locator('b')).toHaveText('contar os arquivos')
    await is(job, 'pronto', 30_000)
    await expect(job.getByRole('button', { name: 'parar' })).toHaveCount(0)
    // Na conversa, a resposta curta inteira, sem outra linha.
    const result = page.locator(block)
    await expect(result.locator('header')).toHaveText(/^contar os arquivosem \d+ s$/)
    await expect(result.locator('.summary')).toHaveText('Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.')
    await expect(result.getByRole('button', { name: 'Abrir' })).toHaveCount(0)
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    // Aberto: o resumo, o modelo e a última mensagem inteira.
    await job.click()
    const sheet = page.getByTestId('ficha')
    await expect(sheet.locator('.forte')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    await expect(sheet.getByTestId('custo')).toContainText('modelo sonnet')
    await expect(sheet.locator('.text').last()).toHaveText('Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.')
    // Com a ficha dele aberta, o resultado não oferece abri-la de novo.
    await expect(result.getByRole('button', { name: 'Abrir' })).toHaveCount(0)
  } finally {
    await close()
  }
})

test('a pasta fechada: o cartão diz o que liberar significa, e o Enter dele libera e começa', async () => {
  const demo = demoDir()
  closed(demo)
  const { page, close } = await launch({ demo })
  try {
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const card = page.locator('[data-testid^="proposta-"]')
    await expect(card).toContainText('Liberar deixa o leme trabalhar')
    await expect(row(page, 'trabalho')).toHaveCount(0)
    await card.getByRole('button', { name: /^Liberar de vez/ }).click()
    await expect(row(page, 'trabalho').locator('b')).toHaveText('contar os arquivos', { timeout: 20_000 })
    await expect(row(page, 'trabalho')).toHaveCount(1)
    // Um trabalho não tem conferência atrás: o cartão diz o que aconteceu, e não «conferindo…» para sempre.
    await expect(card.getByTestId('conferencia')).toHaveText(/^comecei «contar os arquivos»/)
    await expect(card.getByTestId('decisao')).toContainText(/^Trabalho começou\s*em acme\/loja/)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('a pasta fechada, editada: o Enter seguinte não decide nada, nem por um botão que ficou com o foco', async () => {
  const demo = demoDir()
  closed(demo)
  const { page, close } = await launch({ demo })
  try {
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const card = page.locator('[data-testid^="proposta-"]')
    await expect(card).toBeVisible()
    for (const button of ['Guardar o texto', 'Descartar']) {
      await card.getByRole('button', { name: 'Editar' }).click()
      await card.getByRole('textbox').fill('Conte os arquivos da raiz, sem mudar nada.')
      await card.getByRole('button', { name: button }).click()
      await expect(card.getByRole('button', { name: 'Só desta vez' })).toBeVisible()
      await expect(card.locator('button:focus')).toHaveCount(0)
      await page.keyboard.press('Enter')
      await page.waitForTimeout(500)
      await expect(card.getByRole('button', { name: 'Só desta vez' })).toBeEnabled()
    }
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('a pasta fechada, «Só desta vez»: o trabalho começa, e a pasta fecha quando ele acaba', async () => {
  const demo = demoDir()
  closed(demo)
  const { page, close } = await launch({ demo })
  const open = () => Object.values(JSON.parse(fs.readFileSync(`${demo}/claude/.claude.json`, 'utf8')).projects as Record<string, { hasTrustDialogAccepted?: boolean }>).some((x) => x.hasTrustDialogAccepted)
  try {
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const card = page.locator('[data-testid^="proposta-"]')
    // «Não» fica ao lado das duas escolhas, e o cartão continua a se editar.
    await expect(card.locator('.acoes button')).toHaveText([/^Liberar de vez/, 'Só desta vez', 'Não', 'Editar', 'Ver tudo'])
    await card.getByRole('button', { name: 'Só desta vez' }).click()
    await expect(card.getByTestId('conferencia')).toHaveText(/a pasta foi liberada só para ele$/, { timeout: 20_000 })
    await is(row(page, 'trabalho'), 'pronto', 30_000)
    await expect.poll(open, { timeout: 20_000 }).toBe(false)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o trabalho que parou antes de começar: só «tentar de novo» e «cancelar», e o primeiro o começa', async () => {
  const demo = demoDir()
  stuck(demo)
  const { page, close } = await launch({ demo })
  try {
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.locator('.q')).toHaveText(/^Parou antes de começar: .*num terminal\.\s*$/, { timeout: 20_000 })
    await expect(ask.getByRole('button')).toHaveText(['tentar de novo', 'cancelar'])
    await expect(ask.getByRole('textbox')).toHaveCount(0)
    await expect(page.getByTestId('rodape')).not.toContainText('subiu')
    await expect(asks(page)).toHaveCount(1)
    await expect(page.getByRole('button', { name: /^(Abrir|parar .*)$/ })).toHaveCount(0)
    await ask.getByRole('button', { name: 'tentar de novo' }).click()
    await is(row(page, 'trabalho'), 'pronto', 30_000)
    expect(fs.readdirSync(`${demo}/bg`).filter((f) => f.endsWith('.nome'))).toHaveLength(2)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o pedido conferido: o leme devolve o que falta e só então traz o resultado, em parte, com o que ficou de fora', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a conferência do fechamento')
    const job = row(page, 'trabalho')
    // O pedido em itens, desde o começo.
    await openRow(job)
    const sheet = page.getByTestId('ficha')
    await expect(sheet.getByTestId('pedido').locator('li')).toHaveCount(3)
    await page.keyboard.press('Escape')
    // O trabalho parou, e o leme cuida: ninguém precisa do operador, e nada termina ainda.
    await is(job, 'pronto em parte', 45_000)
    await expect(page.getByTestId('grupo-precisa')).toHaveCount(0)
    const result = page.locator(block)
    await expect(result.locator('header .dim')).toHaveText('pronto em parte')
    const items = result.getByTestId('pedido')
    await expect(items.locator('li')).toHaveCount(3)
    await expect(items.locator('li.falta')).toHaveCount(1)
    await expect(items.locator('li').nth(1)).toContainText('a base de homologação está ocupada')
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    // Na conversa dele, nada da conferência: só o que o trabalho disse, com o que ele não fez.
    await result.getByRole('button', { name: 'Abrir' }).click()
    await expect(sheet.getByText(/O leme conferiu|consegui conferir|não conferi|O que ficou de fora/)).toHaveCount(0)
    await expect(sheet.locator('.resposta .text').last()).toContainText('a base de homologação está ocupada')
    await expect(sheet.locator('header p')).toHaveText(/levou .*, pronto em parte/)
  } finally {
    await close()
  }
})

test('o trabalho que só espera a aprovação: o botão diz o bypass, e um clique manda o trabalho seguir', async () => {
  test.setTimeout(120_000)
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a conferência do fechamento')
    holdBypass(demo, await gateLog(demo))
    const job = row(page, 'trabalho')
    await is(job, 'pronto em parte', 45_000)
    const result = page.locator(block)
    await expect(result.getByRole('button', { name: 'Pedir o que falta' })).toHaveCount(0)
    await result.getByRole('button', { name: BYPASS }).click()
    await expect(result.getByRole('button', { name: BYPASS })).toHaveCount(0)
    await is(job, 'rodando', 15_000)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o trabalho em parte: pedir o que falta uma vez só, ou deixar como está, e fica assim ao reabrir', async () => {
  test.setTimeout(120_000)
  const demo = demoDir()
  let app = await launch({ demo })
  try {
    const { page } = app
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a conferência do fechamento')
    const job = row(page, 'trabalho')
    await is(job, 'pronto em parte', 45_000)
    const result = page.locator(block)
    // Dois cliques seguidos: um pedido só, que vai como a mensagem que se escreve a ele.
    // Na ponta do botão, para o segundo não cair no vizinho.
    const ask = result.getByRole('button', { name: 'Pedir o que falta' })
    const { width } = (await ask.boundingBox())!
    await ask.dblclick({ position: { x: width - 4, y: 8 } })
    await expect(result.getByRole('button', { name: 'Pedir o que falta' })).toHaveCount(0)
    await expect(result.getByRole('button', { name: 'Deixar como está' })).toHaveCount(0)
    await is(job, 'rodando', 15_000)
    await expect(page.getByTestId('ficha')).toHaveCount(0)
    await openRow(job)
    const asked = page.getByTestId('ficha').locator('.mine').filter({ hasText: 'Complete o que faltou: ' })
    await expect(asked).toHaveCount(1)
    await expect(asked).toContainText('homologação')
    await expect(asked).not.toContainText('ocupada')
    await page.keyboard.press('Escape')

    // Parou em parte outra vez: a escolha volta. Deixado como está, o cartão vira uma linha.
    await is(job, 'pronto em parte', 45_000)
    await expect(result.getByRole('button', { name: 'Pedir o que falta' })).toBeVisible()
    await result.getByRole('button', { name: 'Deixar como está' }).click()
    await expect(page.locator(`button${block}`)).toBeVisible()
    // Escrever a ele na ficha o põe a andar: se ele para em parte de novo, com ela ainda aberta, a escolha volta à vista.
    await openRow(job)
    await tell(page, 'tente a homologação outra vez')
    await is(job, 'rodando', 15_000)
    await is(job, 'pronto em parte', 45_000)
    await expect(result.getByRole('button', { name: 'Pedir o que falta' })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('ficha')).toHaveCount(0)
    await result.getByRole('button', { name: 'Deixar como está' }).click()
    const kept = async (page: typeof app.page) => {
      const line = page.locator(`button${block}`)
      await expect(line).toBeVisible()
      await is(row(page, 'trabalho'), 'pronto em parte')
      await expect(page.getByTestId('grupo-precisa')).toHaveCount(0)
      await line.click()
      const open = page.locator(`section${block}`)
      await expect(open.locator('header .dim')).toHaveText('pronto em parte, fica como está')
      await expect(open.getByRole('button', { name: 'Abrir' })).toHaveCount(0)
      await expect(open.getByRole('button', { name: /Pedir o que falta|Deixar como está/ })).toHaveCount(0)
    }
    await kept(page)
    await page.reload()
    await kept(page)
    await app.close()
    app = await launch({ demo })
    await kept(app.page)
  } finally {
    await app.close()
    await removeDir(demo)
  }
})

test('a pasta fechada no clique da próxima etapa: o cartão a libera, e o Enter dele começa a etapa', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a proposta do prazo de entrega e leva até o merge')
    const next = page.getByRole('button', { name: 'Começar a próxima: Mostrar o prazo de entrega no resumo do pedido' })
    await expect(next).toBeVisible({ timeout: 45_000 })
    closed(demo)
    await next.click()
    const card = page.locator('[data-testid^="proposta-"]')
    await expect(card).toContainText('Liberar deixa o leme trabalhar', { timeout: 20_000 })
    await expect(card.getByRole('button', { name: 'Editar' })).toHaveCount(0)
    // O texto da etapa uma vez, a pergunta, o merge e o aviso: nada do que é para o trabalho.
    await expect(card).not.toContainText('O que entregar')
    await expect(card).not.toContainText('trabalho seguinte')
    await expect(row(page, 'trabalho')).toHaveCount(1)
    await card.getByRole('button', { name: 'Só desta vez' }).click()
    await expect(row(page, 'trabalho')).toHaveCount(2, { timeout: 20_000 })
    await expect(next).toHaveCount(0)
    await expect(card.getByTestId('conferencia')).toContainText('a pasta foi liberada só para ele')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('a próxima etapa: o botão diz o texto, a pergunta e o merge, e o clique começa só ela', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a proposta do prazo de entrega e leva até o merge')
    const next = page.getByRole('button', { name: 'Começar a próxima: Mostrar o prazo de entrega no resumo do pedido' })
    await expect(next).toBeVisible({ timeout: 45_000 })
    await expect(page.getByText('Antes, você decide: em dias úteis ou corridos? · Vai até o merge.')).toBeVisible()
    await expect(row(page, 'trabalho')).toHaveCount(1)
    await next.click()
    await expect(row(page, 'trabalho')).toHaveCount(2, { timeout: 20_000 })
    await expect(next).toHaveCount(0)
    await expect(page.getByText('começou num trabalho novo')).toBeVisible()
  } finally {
    await close()
  }
})

test('a ficha tem o mesmo botão da próxima etapa, com a pergunta e o merge', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a proposta do prazo de entrega e leva até o merge')
    const name = 'Começar a próxima: Mostrar o prazo de entrega no resumo do pedido'
    await expect(page.getByRole('button', { name })).toBeVisible({ timeout: 45_000 })
    await page.locator('.meio').getByRole('button', { name: 'Abrir' }).click()
    const sheet = page.getByTestId('ficha')
    await expect(sheet.getByText('Antes, você decide: em dias úteis ou corridos? · Vai até o merge.')).toBeVisible()
    // O botão diz o que falta, e a resposta acima não repete.
    await expect(sheet.getByText('Falta a próxima etapa:')).toHaveCount(0)
    // Embaixo da conversa dele, onde a ficha abre: acima, cada resposta o empurraria para fora de vista.
    // A conversa chega depois da ficha e se redesenha: sem lugar na tela ainda, a conta não passa e se refaz.
    const reply = sheet.getByText('A proposta tem três partes')
    await expect(reply).toBeVisible()
    const top = async (l: Locator) => (await l.boundingBox())?.y ?? Number.NaN
    await expect.poll(async () => (await top(sheet.getByRole('button', { name }))) - (await top(reply))).toBeGreaterThan(0)
    await sheet.getByRole('button', { name }).click()
    await expect(row(page, 'trabalho')).toHaveCount(2, { timeout: 20_000 })
    await expect(page.getByRole('button', { name })).toHaveCount(0)
  } finally {
    await close()
  }
})
