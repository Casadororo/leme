// O trabalho que para numa pergunta: ela aparece na conversa, em âmbar, com as opções que ele deu;
// um clique responde ali mesmo, sem abrir nada, e o trabalho continua até o PR.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { asks, demoDir, gateLog, is, launch, openRow, removeDir, row, say, tell } from './app'

test('precisa de você, respondido na conversa: a opção leva a resposta e o trabalho termina com o PR', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para corrigir a importação')
    await box.press('Enter')
    const work = row(page, 'trabalho')
    await is(work, 'rodando')
    // O que ele muda aparece na ficha enquanto roda.
    await openRow(work)
    const sheet = page.getByTestId('ficha')
    await expect(sheet.getByTestId('arquivos')).toContainText('src/importacao.rs', { timeout: 30_000 })
    await sheet.getByRole('button', { name: 'Fechar' }).click()
    // A pergunta: a barra avisa e a pergunta vem na conversa, com as opções.
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.locator('.q')).toHaveText(
      'O lote de exemplo tem 2 pedidos com a mesma chave e valores diferentes. Fico com o primeiro ou com o último?',
      { timeout: 30_000 },
    )
    await expect(asks(page)).toContainText('pergunta')
    // Parado na pergunta, nada anda.
    await expect(page.locator('.marca.m-rodando')).toHaveCount(0)
    await expect(page.getByTestId('aviso-contador')).toHaveText('1 precisa de você')
    await ask.getByRole('button', { name: 'Ficar com o primeiro' }).click()
    // Respondida: fica o registro, sem nota nenhuma do leme.
    await expect(ask.locator('.balao')).toHaveText(/Fico com o primeiro ou com o último\?Ficar com o primeiro$/)
    await expect(ask.locator(':scope > span')).toHaveText('o trabalho continuou')
    await expect(ask.getByRole('button', { name: 'Ficar com o' })).toHaveCount(0)
    // A pergunta longa fica numa linha, dentro da largura da mensagem.
    const bubble = (await ask.locator('.balao').boundingBox())!
    expect(bubble.width).toBeLessThanOrEqual(560)
    expect(bubble.height).toBeLessThan(70)
    await expect(page.getByText(/levei a sua resposta|próxima pausa/)).toHaveCount(0)
    // Ele termina: o resultado na conversa mostra o resumo, os arquivos e o PR.
    await is(work, 'pronto', 30_000)
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.getByTestId('prs')).toContainText('loja#91')
    await expect(block.getByTestId('prs').getByRole('link')).toHaveAttribute('href', 'https://github.com/acme/loja/pull/91')
    await expect(block.getByTestId('arquivos')).toContainText('tests/importacao.rs')
    await expect(page.getByTestId('aviso-contador')).toHaveText('')
  } finally {
    await close()
  }
})

test('a resposta que não chega reabre a pergunta, com o motivo, e a seguinte chega', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.locator('header')).toContainText('precisa de você', { timeout: 20_000 })
    // Sem a pasta do repositório, ele não acorda.
    const repo = path.join(demo, 'loja')
    // No Windows, ela fica presa por um instante depois que um processo sai dela.
    await expect(() => fs.renameSync(repo, `${repo}-fora`)).toPass({ timeout: 10_000 })
    await ask.getByRole('button', { name: 'Só as visíveis' }).click()
    await expect(ask.locator('.perdida')).toHaveText(/^«Só as visíveis» não chegou: o trabalho não acordou\./, { timeout: 20_000 })
    await expect(ask.locator('header')).toContainText('precisa de você')
    await expect(ask.locator('.acoes button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
    await expect(page.getByText('o trabalho continuou')).toHaveCount(0)
    // De volta a pasta, a mesma resposta chega.
    fs.renameSync(`${repo}-fora`, repo)
    await ask.getByRole('button', { name: 'Só as visíveis' }).click()
    await expect(ask.locator(':scope > span')).toHaveText('o trabalho continuou', { timeout: 20_000 })
    await expect(ask.locator('.balao')).toHaveText(/Só as visíveis$/)
    await expect(ask.locator('.perdida')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('a resposta que espera a vez na fila não reabre a pergunta, demore o que demorar', async () => {
  // Acordar o primeiro segura a fila: a resposta ao segundo espera por ele.
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_ACORDAR: '8' } })
  try {
    await page.clock.install()
    const box = page.getByLabel('mensagem')
    const ask = page.locator('[data-testid^="pergunta-"]')
    for (const [n, more] of [[1, ''], [2, ' de novo']] as const) {
      await box.fill(`começa um trabalho na loja para conferir a raiz${more}`)
      await box.press('Enter')
      // A pergunta do primeiro já está na conversa, e é texto dele: o segundo pede o Enter.
      if (n === 2) await page.getByRole('button', { name: /^Subir/ }).click()
      await expect(ask).toHaveCount(n, { timeout: 30_000 })
    }
    await ask.first().getByRole('button', { name: 'Só as visíveis' }).click()
    await expect(ask.first().locator(':scope > span')).toHaveText('o trabalho continuou', { timeout: 20_000 })
    await expect(ask.first().locator('.balao')).toHaveText(/Só as visíveis$/)
    await ask.last().getByRole('button', { name: 'Incluir as ocultas' }).click()
    await expect(ask.last().locator('.balao')).toHaveText(/Incluir as ocultas$/)
    await expect(ask.last().locator(':scope > span')).toHaveText('entregando')
    await page.waitForTimeout(1_500) // o núcleo já disse que ela está na fila
    await page.clock.fastForward(60_000)
    await page.waitForTimeout(500)
    await expect(ask.last().locator(':scope > span')).toHaveText('entregando')
    await expect(ask.last().getByRole('button', { name: 'Incluir as ocultas' })).toHaveCount(0)
    await expect(ask.last().locator(':scope > span')).toHaveText('o trabalho continuou', { timeout: 30_000 })
    await expect(ask.last().locator('.balao')).toHaveText(/Incluir as ocultas$/)
  } finally {
    await close()
  }
})

test('respondida na conversa do trabalho, a pergunta não mostra a mensagem seguinte como a resposta', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_ACORDAR: '5' } })
  try {
    const box = page.getByLabel('mensagem')
    const ask = page.locator('[data-testid^="pergunta-"]')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    await expect(ask).toHaveCount(1, { timeout: 30_000 })
    await ask.getByRole('button', { name: 'Abrir' }).click()
    const sheet = page.getByTestId('ficha')
    await tell(page, 'Só as visíveis')
    // Com a primeira a caminho, a segunda espera a vez.
    await is(row(page, 'trabalho'), 'rodando')
    await tell(page, 'obrigado, quanto tempo levou?')
    await expect(sheet.locator('.mine').last()).toHaveText('obrigado, quanto tempo levou?')
    await sheet.getByRole('button', { name: 'Fechar' }).click()
    await expect(ask.locator(':scope > span')).toHaveText('o trabalho continuou')
    // Nem a primeira nem a segunda mensagem aparecem como a resposta: a pergunta fica só citada.
    await expect(ask.locator('.balao')).toHaveText(/\?$/, { timeout: 500 })
  } finally {
    await close()
  }
})

test('o que o leme segurou aparece uma vez no resultado, na lista junto do botão', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho para a conferência do fechamento')
    // A recusa do portão, como ele a grava quando o trabalho tenta.
    const held = { vez: 1, tool: 'Bash', falta: { acao: 'deploy', alvo: 'acme/loja@homologação' }, erro: '' }
    fs.appendFileSync(await gateLog(demo), JSON.stringify(held) + '\n')
    await is(row(page, 'trabalho'), 'pronto em parte', 45_000)
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.getByText('Liberar o deploy de acme/loja em homologação')).toHaveCount(1)
    await expect(block).not.toContainText('O leme segurou')
  } finally {
    await close()
    await removeDir(demo)
  }
})
