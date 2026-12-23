// O ciclo da pesquisa: ela anda na barra, com o plano e as fontes que leu, e no fim o resultado chega à conversa, no
// lugar em que ela começou; a que esbarra numa parede termina sem conclusão e diz onde parou.
import { expect, test } from '@playwright/test'
import { is, launch, openRow, row, say } from './app'

test('o ciclo da pesquisa: a linha viva com o plano e as fontes, e o resultado na conversa', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
    const live = row(page, 'pesquisa')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    // Viva, só na barra: o passo de agora, um só, e as fontes chegando.
    await is(live, 'rodando')
    await expect(live.locator('.passos .p-agora')).toHaveCount(1)
    await expect(live.getByTestId('fontes').locator('li').first()).toBeVisible()
    await expect(block).toHaveCount(0)
    // Pronta: o resultado na conversa, com o resumo, e a linha da barra em «Hoje».
    await expect(block.locator('.summary')).toHaveText(/^A importação em lote duplica porque grava o pedido antes de conferir a chave/, { timeout: 30_000 })
    await expect(block.locator('header b')).toHaveText('Por que a importação em lote duplica pedido e o webhook não?')
    await is(page.getByTestId('grupo-terminado').locator('[data-testid^="tarefa-pesquisa:"]'), 'pronto')
    // As fontes ficam na ficha dela.
    await block.getByRole('button', { name: 'Abrir' }).click()
    const sources = page.getByTestId('ficha').getByTestId('fontes').locator('li')
    expect(await sources.count()).toBeGreaterThan(0)
    await expect(sources.first()).toHaveText(/importacao\.rs|webhook\.rs|acme\/loja#12|histórico/)
  } finally {
    await close()
  }
})

test('a pesquisa sem conclusão: o resultado diz que não achou, e a ficha, o passo que falhou e o motivo', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo a remoção de 09/12 está na release?')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    await expect(block).toHaveClass(/r-inconclusivo/, { timeout: 30_000 })
    await expect(block.locator('header')).toContainText('sem conclusão')
    // Na barra, o estado é o mesmo.
    await is(row(page, 'pesquisa'), 'sem conclusão')
    await openRow(row(page, 'pesquisa'))
    const side = page.getByTestId('ficha')
    await side.getByRole('button', { name: /^Como foi/ }).click()
    await expect(side.locator('.passos .p-falhou').first()).toContainText('acme/pagamentos')
    await expect(side.locator('.passos .p-falhou em').first()).toBeVisible()
  } finally {
    await close()
  }
})
