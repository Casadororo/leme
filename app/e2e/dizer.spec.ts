import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import { demoDir, launch } from './app'

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('a conversa com o trabalho: direta, em qualquer estado, e inteira ao reabrir o app', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  const { page } = first
  const talk = (p: Page) => p.locator('.column > .mine, .column > .text')
  const said = ['só o backend', 'a tela de configurações fica para outro PR', 'Anotado: só o backend; a tela de configurações fica para outro PR. Sigo só com o backend das settings; a tela de configurações fica para outro PR.', 'Pronto: abri o acme/loja#93 só com o backend das settings, e os testes passam.', 'qual modelo foi usado?', 'Estou no Sonnet 5.6, com esforço alto.']
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho nas settings')
    // O trabalho do demo roda um teste demorado do passo 2 ao 3 (de 1,5 s a 14 s): não há pausa nesse meio.
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.now')).toHaveText('mudando o backend das settings e rodando os testes.', { timeout: 25_000 })
    // Pela conversa principal: o leme leva as palavras do operador ao trabalho.
    await say(page, 'diz ao trabalho das settings: só o backend')
    await expect(page.locator('.text').last()).toHaveText('Deixei para o trabalho das settings: vai na próxima pausa dele.')

    // Pela dele: cada mensagem aparece na hora, sem nota nenhuma do leme no meio. O «A fundo» e a imagem
    // que estavam na caixa são da conversa com o leme: não vão ao trabalho nem a levam a outro lugar.
    await page.getByRole('button', { name: 'A fundo' }).click()
    await page.getByTestId('anexar').setInputFiles({ name: 'ponto.png', mimeType: 'image/png', buffer: Buffer.from(PNG, 'base64') })
    await expect(page.getByTestId('na-caixa')).toBeVisible()
    await block.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.locator('.state-pill')).toHaveText('rodando')
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Mensagem para o trabalho')
    await expect(page.getByRole('button', { name: 'A fundo' })).toHaveCount(0)
    await expect(page.getByTestId('na-caixa')).toHaveCount(0)
    await say(page, 'a tela fica para outro PR')
    await say(page, 'e roda o lint também')
    await expect(talk(page)).toHaveText(['só o backend', 'a tela fica para outro PR', 'e roda o lint também'])
    await expect(page.getByTestId('escrevendo')).toHaveText('escrevendo…')

    // Antes de ele receber, edita-se e tira-se.
    await page.getByTestId('dito-2').getByRole('button', { name: 'editar' }).click()
    const edit = page.getByLabel('editar a mensagem')
    await edit.fill('a tela de configurações fica para outro PR')
    await edit.press('Enter')
    await page.getByTestId('dito-3').getByRole('button', { name: 'tirar' }).click()
    await expect(talk(page)).toHaveText(said.slice(0, 2))

    // Na pausa (o teste voltou), as duas vão juntas, ele responde e segue até o fim.
    await expect(talk(page)).toHaveText(said.slice(0, 4), { timeout: 40_000 })
    await expect(page.locator('[data-testid^="dito-"]')).toHaveCount(0)
    await expect(opened.locator('.state-pill')).toHaveText('pronto')
    await expect(page.getByTestId('escrevendo')).toHaveCount(0)
    await expect(opened.getByTestId('plano').locator('summary')).toHaveText('plano · 4 passos')

    // Acabado, ele ainda responde, e o resultado continua no lugar.
    await say(page, 'qual modelo foi usado?')
    await expect(page.getByTestId('escrevendo')).toBeVisible()
    await expect(talk(page)).toHaveText(said, { timeout: 20_000 })
    await expect(opened.locator('.state-pill')).toHaveText('pronto', { timeout: 20_000 })
    await expect(page.locator('.note')).toHaveCount(0)
    await expect(page.locator('[data-testid^="tarefa-"]').filter({ hasText: 'pesquisa' })).toHaveCount(0)
    const body = await page.locator('.main').innerText()
    expect(body).not.toMatch(/levei a sua|próxima pausa|os error|d0c0|sessão|Claude Code|claude stop|--resume|background|worktree|agente/i)
    await page.reload()
    await expect(talk(page)).toHaveText(said)
  } finally {
    await first.close()
  }
  const again = await launch({ demo })
  try {
    const p = again.page
    await expect(p.getByTestId('link')).toHaveText('ligado')
    await p.locator('[data-testid^="tarefa-trabalho:"]').getByRole('button', { name: 'abrir' }).click()
    await expect(talk(p)).toHaveText(said)
  } finally {
    await again.close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})

test('dizer à pesquisa que roda: a mensagem entra depois da leitura de agora e fica lida', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a importação em lote duplica?')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    await block.getByRole('button', { name: 'abrir a conversa da pesquisa' }).click()
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Dizer à pesquisa · vai na próxima pausa')
    await say(page, 'olha só o backend')
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.getByTestId('dito')).toHaveText('você disse «olha só o backend»· lida', { timeout: 15_000 })
    await expect(opened.locator('.state-pill')).toHaveText('pronto', { timeout: 20_000 })
    // Acabada, a conversa volta a ser a do resultado.
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Mensagem para o leme')
  } finally {
    await close()
  }
})
