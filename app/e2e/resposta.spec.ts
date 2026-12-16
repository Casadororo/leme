// O trabalho que para numa pergunta: ela aparece na conversa, em âmbar, com as opções que ele deu;
// um clique responde ali mesmo, sem abrir nada, e o trabalho continua até o PR.
import { expect, test } from '@playwright/test'
import { launch } from './app'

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
    // Respondida: fica o registro, e o núcleo confirma que levou.
    await expect(ask.locator('header b')).toHaveText('Você respondeu')
    await expect(ask.locator('.a')).toHaveText('Ficar com o primeiro · o trabalho continuou')
    await expect(page.locator('.note').last()).toHaveText(/^levei a sua resposta a «importação confere a chave»/)
    // Ele termina: o bloco mostra o resumo, os arquivos e o PR.
    await expect(block.locator('.verb')).toHaveText('Pronto', { timeout: 30_000 })
    await expect(block.locator('.prs')).toContainText('acme/loja#91')
    await expect(block.locator('.diff')).toContainText('tests/importacao.rs')
    await expect(page.getByTestId('contador')).not.toHaveClass(/has-att/)
  } finally {
    await close()
  }
})
