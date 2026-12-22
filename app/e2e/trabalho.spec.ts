import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { closed, demoDir, launch, removeDir, stuck } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

const jobs = (page: Page) => page.locator('[data-testid^="tarefa-trabalho:"]')

test('começar um trabalho: direto quando o operador pede; a ideia do leme é uma frase, e o «pode» a começa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // O operador pede: o trabalho começa na hora, a linha chega na conversa e ele entra no painel com
    // a frente, sem nome de programa nem id.
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.title')).toHaveText('listar a raiz')
    await expect(block.locator('.verb')).toHaveText('Trabalhando')
    const job = jobs(page)
    await expect(job.locator('.title')).toHaveText('listar a raiz')
    await expect(job.locator('.state')).toHaveText('rodando')
    await expect(job.locator('.where')).toHaveText('trabalho · loja · geral · agora')
    await expect(page.getByTestId('tarefas-conta')).toHaveText('1 rodando')

    // A ideia é do leme: uma frase de oferta no fim da resposta, sem cartão e sem botão.
    await say(page, 'sugira um trabalho para a importação em lote')
    const reply = page.locator('.column > .text:not(.partial):not(.note)').last()
    await expect(reply).toHaveText(/Se for para corrigir já, abro um trabalho na acme\/loja/)
    await expect(page.locator('[data-testid^="proposta-"]')).toHaveCount(0)
    await expect(jobs(page)).toHaveCount(1)
    // O «pode» do operador começa o trabalho como pedido dele, sem cartão.
    await say(page, 'pode')
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .title').filter({ hasText: 'importação em lote' })).toBeVisible()
    await expect(jobs(page)).toHaveCount(2)
    await expect(page.getByTestId('tarefas-conta')).toHaveText('2 rodando')
    await expect(page.locator('[data-testid^="proposta-"]')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o trabalho que terminou: pronto no painel com o resumo, e uma linha na conversa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    // O demo termina o trabalho em 3 s; o leme lê o fim, o modelo leve resume e a tarefa fica pronta.
    const job = jobs(page)
    await expect(job.locator('.title')).toHaveText('contar os arquivos')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await expect(job.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    // Na conversa, o bloco que começou com ele mostra o fim e o resumo, sem outra linha.
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.verb')).toHaveText('Pronto')
    await expect(block.locator('.summary')).toHaveText('Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.')
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    await expect(job.getByRole('button', { name: 'abrir' })).toBeVisible()
    await expect(job.getByRole('button', { name: 'parar' })).toHaveCount(0)
    // O clique mostra o modelo no detalhe e a última mensagem inteira.
    await job.locator('.title').click()
    await expect(job.locator('.detail')).toContainText('modelo sonnet')
    await expect(job.locator('blockquote')).toHaveText('Pronto: a raiz da loja tem 3 itens (README.md, src/ e docs/). Não mudei nada.')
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
    await expect(jobs(page)).toHaveCount(0)
    await card.getByRole('button', { name: /^Liberar e começar/ }).click()
    await expect(jobs(page).locator('.title')).toHaveText('contar os arquivos', { timeout: 20_000 })
    await expect(jobs(page)).toHaveCount(1)
    // Um trabalho não tem conferência atrás: o cartão diz o que aconteceu, e não «conferindo…» para sempre.
    await expect(card.getByTestId('conferencia')).toHaveText(/^comecei «contar os arquivos»/)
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
    await expect(page.locator('.done')).not.toContainText('subiu')
    await expect(page.getByRole('button', { name: /^(responder|parar)$/ })).toHaveCount(0)
    await ask.getByRole('button', { name: 'tentar de novo' }).click()
    await expect(jobs(page).locator('.state')).toHaveText('pronto', { timeout: 30_000 })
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
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    // O pedido em itens, desde o começo.
    await expect(block.getByTestId('pedido').locator('summary')).toHaveText('pedido · 3 itens')
    // O trabalho parou, e o leme cuida: ninguém precisa do operador, e nada termina ainda.
    await expect(block.locator('.verb')).toHaveText('Pronto em parte', { timeout: 45_000 })
    const items = block.getByTestId('pedido')
    await expect(items.locator('summary')).toHaveText('pedido · 2 de 3 itens feitos')
    await expect(items.locator('li').nth(1)).toContainText('a base de homologação está ocupada')
    await expect(jobs(page).locator('.state')).toHaveText('pronto em parte')
    await expect(page.locator('.event').filter({ hasText: 'trabalho terminou' })).toHaveCount(0)
    // Na conversa dele: o que o leme devolveu, uma vez, e o resultado com o que ficou de fora.
    await block.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    await expect(page.locator('.note').filter({ hasText: 'O leme conferiu e devolveu o que falta' })).toHaveCount(1)
    await expect(page.locator('.text').last()).toContainText('O que ficou de fora:')
    await expect(page.getByTestId('tarefa-aberta').locator('.state-pill')).toHaveText('pronto em parte')
  } finally {
    await close()
  }
})
