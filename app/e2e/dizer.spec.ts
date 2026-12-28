import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, is, launch, openRow, removeDir, row, say, tell } from './app'

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

test('a conversa com o trabalho: direta, em qualquer estado, e inteira ao reabrir o app', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  const { page } = first
  const talk = (p: Page) => p.getByTestId('ficha').locator('.mine, .resposta .text')
  const said = ['só o backend', 'a tela de configurações fica para outro PR', 'Anotado: só o backend; a tela de configurações fica para outro PR. Sigo só com o backend das settings; a tela de configurações fica para outro PR.', 'Pronto: abri o acme/loja#93 só com o backend das settings, e os testes passam.', 'qual modelo foi usado?', 'Estou no Sonnet 5.6, com esforço alto.']
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho nas settings')
    // O trabalho do demo roda um teste demorado do passo 2 ao 3 (de 1,5 s a 14 s): não há pausa nesse meio.
    const job = row(page, 'trabalho')
    await expect(job.locator('.agora')).toHaveText('mudando o backend das settings e rodando os testes.', { timeout: 25_000 })
    // Pela conversa principal: o leme leva as palavras do operador ao trabalho.
    await say(page, 'diz ao trabalho das settings: só o backend')
    await expect(page.locator('.meio .resposta .text').last()).toHaveText('Deixei para o trabalho das settings: vai na próxima pausa dele.')

    // Pela dele: cada mensagem aparece na hora, sem nota nenhuma do leme no meio. O «A fundo» e a imagem
    // que estavam na caixa são da conversa com o leme: não vão ao trabalho, e continuam lá.
    await page.getByRole('button', { name: 'A fundo' }).click()
    await page.getByTestId('anexar').setInputFiles({ name: 'ponto.png', mimeType: 'image/png', buffer: Buffer.from(PNG, 'base64') })
    await expect(page.getByTestId('na-caixa')).toBeVisible()
    await openRow(job)
    const side = page.getByTestId('ficha')
    await expect(side.getByLabel(/^perguntar sobre /)).toHaveAttribute('placeholder', 'Pergunte sobre isto')
    await expect(side.getByRole('button', { name: 'A fundo' })).toHaveCount(0)
    await tell(page, 'a tela fica para outro PR')
    await tell(page, 'e roda o lint também')
    await expect(talk(page)).toHaveText(['só o backend', 'a tela fica para outro PR', 'e roda o lint também'])
    await expect(side.locator('.fotos')).toHaveCount(0)
    await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(1)
    await expect(page.getByRole('button', { name: 'A fundo' })).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByTestId('escrevendo').locator('.timao')).toHaveClass(/gira/)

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
    await is(job, 'pronto')
    await expect(page.getByTestId('escrevendo')).toHaveCount(0)
    await expect(side.getByRole('button', { name: /^Como foi/ })).toHaveCount(0)

    // Acabado, ele ainda responde, e o resultado continua no lugar.
    await tell(page, 'qual modelo foi usado?')
    await expect(page.getByTestId('escrevendo')).toBeVisible()
    await expect(talk(page)).toHaveText(said, { timeout: 20_000 })
    await is(job, 'pronto')
    await expect(side.locator('.nota')).toHaveCount(0)
    await expect(row(page, 'pesquisa')).toHaveCount(0)
    const body = await side.innerText()
    expect(body).not.toMatch(/levei a sua|próxima pausa|os error|d0c0|sessão|Claude Code|claude stop|--resume|background|worktree|agente/i)
    await page.reload()
    await openRow(job)
    await expect(talk(page)).toHaveText(said)
  } finally {
    await first.close()
  }
  const again = await launch({ demo })
  try {
    const p = again.page
    await expect(p.getByTestId('link')).toHaveText('ligado')
    await openRow(row(p, 'trabalho'))
    await expect(talk(p)).toHaveText(said)
  } finally {
    await again.close()
    await removeDir(demo)
  }
})

test('dizer à pesquisa que roda: a mensagem entra depois da leitura de agora e fica lida', async () => {
  // Sem segurar a pesquisa, a mensagem fica menos de um segundo na fila, e o teste pode nem a ver.
  const demo = demoDir()
  const hold = path.join(demo, 'segura-a-pesquisa')
  fs.writeFileSync(hold, '')
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a importação em lote duplica?')
    const job = row(page, 'pesquisa')
    await openRow(job)
    await tell(page, 'olha só o backend')
    // Sobre a caixa enquanto espera a pausa; lida, sai da fila.
    const line = page.getByTestId('dizer-fila')
    await expect(line).toContainText('olha só o backend')
    await expect(line).toContainText('vai na próxima pausa')
    fs.rmSync(hold)
    await expect(line).toHaveCount(0, { timeout: 15_000 })
    await is(job, 'pronto')
    // Acabada, a caixa da ficha pergunta ao leme sobre o resultado.
    await tell(page, 'e o webhook, precisa mudar também?')
    await expect(page.getByTestId('ficha').locator('.mine')).toHaveText(['e o webhook, precisa mudar também?'])
    await expect(page.getByTestId('ficha').getByTestId('rodape')).toHaveCount(1, { timeout: 20_000 })
    // Ao recarregar, a conversa volta antes de a ficha abrir: ela continua da pesquisa, e não vai para a principal.
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('main .mine')).toHaveText(['/fundo por que a importação em lote duplica?'])
    await openRow(job)
    await expect(page.getByTestId('ficha').locator('.mine')).toHaveText(['e o webhook, precisa mudar também?'])
    await expect(page.getByTestId('ficha').getByTestId('rodape')).toHaveCount(1)
  } finally {
    await close()
    await removeDir(demo)
  }
})
