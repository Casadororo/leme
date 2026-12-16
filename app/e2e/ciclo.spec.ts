// O ciclo da pesquisa na conversa: o bloco vivo nasce onde ela começou, anda pelo plano com as
// fontes que leu e, no fim, vira o cartão do resultado com as fontes em blocos; a que esbarra numa
// parede termina sem conclusão e diz onde parou.
import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o ciclo da pesquisa: o bloco vivo com o plano e as fontes vira o cartão do resultado', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    // Vivo: o verbo, o passo de agora («passo N de M») e as fontes chegando. (Só um passo de agora e
    // a altura máxima, no trabalho que não termina: volume.spec.ts.)
    await expect(block.locator('.verb')).toHaveText('Pesquisando')
    await expect(block.locator('.step-of')).toHaveText(/^ · passo \d de \d$/)
    await expect(block.locator('.src').first()).toBeVisible()
    // Pronta: o mesmo lugar vira o cartão, com o resumo e as fontes em blocos (até 4).
    await expect(block.locator('.rc-kind')).toHaveText('Pesquisa pronta', { timeout: 30_000 })
    await expect(block.locator('.summary')).toHaveText(/^A importação em lote duplica porque grava o pedido antes de conferir a chave/)
    const tiles = await block.locator('.src-tile').count()
    expect(tiles).toBeGreaterThan(0)
    expect(tiles).toBeLessThanOrEqual(4)
    await expect(block.locator('.src-tile b').first()).toHaveText(/importacao\.rs|webhook\.rs|acme\/loja#12|histórico/)
    await expect(block.getByRole('button', { name: 'abrir a conversa da pesquisa' })).toBeVisible()
  } finally {
    await close()
  }
})

test('a pesquisa sem conclusão: o cartão diz onde parou, com o passo que falhou e o motivo', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo a remoção de 09/12 está na rcb?')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    await expect(block.locator('.rc-kind')).toHaveText('Pesquisa sem conclusão', { timeout: 30_000 })
    await expect(block).toHaveClass(/inconclusivo/)
    await expect(block.locator('.steps li.falhou').first()).toContainText('acme/pagamentos')
    // No painel, o estado é o mesmo, em âmbar.
    await expect(page.locator('[data-testid^="tarefa-pesquisa:"] .state')).toHaveText('sem conclusão')
  } finally {
    await close()
  }
})
