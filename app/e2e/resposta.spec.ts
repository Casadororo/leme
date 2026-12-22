// O trabalho que para numa pergunta: ela aparece na conversa, em âmbar, com as opções que ele deu;
// um clique responde ali mesmo, sem abrir nada, e o trabalho continua até o PR.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'

test('precisa de você, respondido na conversa: a opção leva a resposta e o trabalho termina com o PR', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para corrigir a importação')
    await box.press('Enter')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.verb')).toHaveText('Trabalhando')
    // O que ele muda aparece no bloco enquanto roda.
    await expect(block.locator('.diff')).toContainText('src/importacao.rs', { timeout: 30_000 })
    // A pergunta: o bloco avisa e a pergunta vem logo abaixo, com as opções.
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.locator('.q')).toHaveText(
      'O lote de exemplo tem 2 pedidos com a mesma chave e valores diferentes. Fico com o primeiro ou com o último?',
      { timeout: 30_000 },
    )
    await expect(block.locator('.now')).toHaveText('parado numa pergunta · responda logo abaixo ↓')
    // Parado na pergunta, nada gira.
    await expect(block.locator('.spin')).toHaveCount(0)
    await expect(page.getByTestId('contador')).toHaveText('1 precisa de você')
    await expect(page.getByTestId('contador')).toHaveClass(/has-att/)
    await ask.getByRole('button', { name: 'Ficar com o primeiro' }).click()
    // Respondida: fica o registro, sem nota nenhuma do leme.
    await expect(ask.locator('header b')).toHaveText('Você respondeu')
    await expect(ask.locator('.a')).toHaveText('Ficar com o primeiro · o trabalho continuou')
    await expect(page.getByText(/levei a sua resposta|próxima pausa/)).toHaveCount(0)
    // Ele termina: o bloco mostra o resumo, os arquivos e o PR.
    await expect(block.locator('.verb')).toHaveText('Pronto', { timeout: 30_000 })
    await expect(block.locator('.prs')).toContainText('acme/loja#91')
    await expect(block.locator('.diff')).toContainText('tests/importacao.rs')
    await expect(page.getByTestId('contador')).not.toHaveClass(/has-att/)
  } finally {
    await close()
  }
})

for (const layout of ['fio', 'doca']) {
  test(`a resposta que não chega reabre a pergunta, com o motivo, e a seguinte chega (${layout})`, async () => {
    const demo = demoDir()
    fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
    fs.writeFileSync(path.join(demo, 'config', 'app.toml'), `layout = "${layout}"\n`)
    const { page, close } = await launch({ demo })
    try {
      const box = page.getByLabel('mensagem')
      await box.fill('começa um trabalho na loja para conferir a raiz')
      await box.press('Enter')
      const ask = page.locator('[data-testid^="pergunta-"]')
      await expect(ask.locator('header b')).toHaveText('Precisa de você', { timeout: 20_000 })
      // Sem a pasta do repositório, ele não acorda.
      const repo = path.join(demo, 'loja')
      // No Windows, ela fica presa por um instante depois que um processo sai dela.
      await expect(() => fs.renameSync(repo, `${repo}-fora`)).toPass({ timeout: 10_000 })
      await ask.getByRole('button', { name: 'Só as visíveis' }).click()
      await expect(ask.locator('.lost')).toHaveText(/^«Só as visíveis» não chegou: o trabalho não acordou\./, { timeout: 20_000 })
      await expect(ask.locator('header b')).toHaveText('Precisa de você')
      await expect(ask.getByRole('button')).toHaveText(['Só as visíveis', 'Incluir as ocultas'])
      await expect(page.getByText('o trabalho continuou')).toHaveCount(0)
      // De volta a pasta, a mesma resposta chega.
      fs.renameSync(`${repo}-fora`, repo)
      await ask.getByRole('button', { name: 'Só as visíveis' }).click()
      await expect(ask.locator('.a')).toHaveText('Só as visíveis · o trabalho continuou', { timeout: 20_000 })
      await expect(ask.locator('.lost')).toHaveCount(0)
    } finally {
      await close()
      await removeDir(demo)
    }
  })
}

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
    await expect(ask.first().locator('.a')).toHaveText('Só as visíveis · o trabalho continuou', { timeout: 20_000 })
    await ask.last().getByRole('button', { name: 'Incluir as ocultas' }).click()
    await expect(ask.last().locator('.a')).toHaveText('Incluir as ocultas · entregando…')
    await page.waitForTimeout(1_500) // o núcleo já disse que ela está na fila
    await page.clock.fastForward(60_000)
    await page.waitForTimeout(500)
    await expect(ask.last().locator('.a')).toHaveText('Incluir as ocultas · entregando…')
    await expect(ask.last().getByRole('button')).toHaveCount(0)
    await expect(ask.last().locator('.a')).toHaveText('Incluir as ocultas · o trabalho continuou', { timeout: 30_000 })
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
    await page.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    await expect(box).toHaveAttribute('placeholder', 'Mensagem para o trabalho')
    await box.fill('Só as visíveis')
    await box.press('Enter')
    // Com a primeira a caminho, a segunda espera a vez.
    await expect(page.getByTestId('tarefa-aberta').locator('.state-pill')).toHaveText('rodando')
    await box.fill('obrigado, quanto tempo levou?')
    await box.press('Enter')
    await expect(page.locator('.column > .mine').last()).toHaveText('obrigado, quanto tempo levou?')
    await page.getByRole('button', { name: '← conversa principal' }).click()
    await expect(ask.locator('.a')).toContainText('o trabalho continuou')
    await expect(ask.locator('.a')).toHaveText('o trabalho continuou', { timeout: 500 })
  } finally {
    await close()
  }
})
