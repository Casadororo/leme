import { expect, test } from '@playwright/test'
import { is, launch, openRow, row, say } from './app'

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
    await expect(page.getByTestId('ficha').locator('header p')).toHaveText(/^loja · há \d+ s$/)
    await page.keyboard.press('Escape')

    // A ideia é do leme: uma frase de oferta no fim da resposta, sem cartão e sem botão.
    await say(page, 'sugira um trabalho para a importação em lote')
    const reply = page.locator('.column > .resposta:not(.escreve) .text').last()
    await expect(reply).toHaveText(/Se for para corrigir já, abro um trabalho na acme\/loja/)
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
    // Na conversa, o resultado com o resumo, sem outra linha.
    const result = page.locator(block)
    await expect(result.locator('header')).toHaveText(/^contar os arquivosem \d+ s$/)
    await expect(result.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    // Aberto: o resumo, o modelo e a última mensagem inteira.
    await result.getByRole('button', { name: 'Abrir' }).click()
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
    // Na conversa dele: o que o leme devolveu, uma vez, e o resultado com o que ficou de fora.
    await result.getByRole('button', { name: 'Abrir' }).click()
    await expect(sheet.locator('.nota').filter({ hasText: 'O leme conferiu e devolveu o que falta' })).toHaveCount(1)
    await expect(sheet.locator('.text').last()).toContainText('O que ficou de fora:')
    await expect(sheet.locator('header p')).toHaveText(/pronto em parte em /)
  } finally {
    await close()
  }
})
