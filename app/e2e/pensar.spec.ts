import { expect, test } from '@playwright/test'
import { launch, say } from './app'
import { WORDS } from '../src/words'

// O turno difícil: o leme pensa a fundo no meio do turno e responde ele mesmo. Na tela, só o passo
// «pensou a fundo» na linha do pensamento: nenhum outro agente, nenhum nome de modelo. A mensagem
// seguinte, simples, não pensa a fundo.
test('o turno difícil mostra «pensou a fundo» e a resposta é do leme', async () => {
  const { page, close } = await launch()
  try {
    // O demo grava o resumo do acme/loja#31 1,5 s depois de subir. Chegando no meio dos dois turnos, ele
    // entra no pedido do «valeu», e a resposta vira outra: o teste espera ele chegar antes de começar.
    await expect(page.getByText('1 PR mergeado (acme/loja#31)')).toBeVisible()
    const box = page.getByLabel('mensagem')
    await box.fill('me dá a consulta genérica dos pedidos repetidos por chave')
    await box.press('Enter')
    const done = page.getByTestId('rodape')
    await expect(done).toHaveCount(1, { timeout: 30_000 })
    await expect(done.first()).toContainText('pensou a fundo 1 vez')
    await done.first().getByRole('button', { name: 'pensou a fundo 1 vez' }).click()
    await expect(page.getByTestId('passos-da-resposta').first().locator('li').first()).toHaveText('pensou a fundo')
    await expect(page.locator('.column .resposta > .text:not([data-testid="partial"])').last()).toContainText('-- consulta genérica: pedidos repetidos por chave')
    await box.fill('valeu')
    await box.press('Enter')
    await expect(done).toHaveCount(2, { timeout: 30_000 })
    await expect(done.nth(1)).not.toContainText('pensou a fundo')
    await expect(page.locator('.corpo')).not.toContainText(/opus|sonnet|modelo forte/i)
  } finally {
    await close()
  }
})

test('enquanto pensa, o timão gira e a palavra troca; ao acabar, os dois param', async () => {
  const { page, close } = await launch({ motion: true, env: { LEME_DEMO_LENTO_PENSAR: '8' } })
  try {
    const logo = page.locator('.marca-leme .timao')
    await expect(logo).not.toHaveClass(/gira/)
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    const word = page.getByTestId('palavra')
    await expect(word).toBeVisible()
    await expect(logo).toHaveClass(/gira/)
    await expect(page.getByTestId('live').locator('.timao')).toHaveClass(/gira/)
    // O passo de verdade vem antes, e um passo novo não troca a palavra.
    const first = await word.textContent()
    await expect(page.getByTestId('live')).toHaveText(`consultou a memória${first}`)
    await expect(word).not.toHaveText(first!, { timeout: 6_000 })
    for (const w of [first, await word.textContent()]) expect(WORDS).toContain(w!.replace('…', ''))
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(word).toHaveCount(0)
    await expect(logo).not.toHaveClass(/gira/)
  } finally {
    await close()
  }
})

test('com o movimento reduzido, nada gira e a palavra fica', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_PENSAR: '7' } })
  try {
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    const word = page.getByTestId('palavra')
    const first = await word.textContent()
    await page.waitForTimeout(4_500)
    await expect(word).toHaveText(first!, { timeout: 500 })
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0)
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.locator('.timao.gira')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('com a janela minimizada no meio do turno, a palavra para, e o timão não fica girando', async () => {
  const { page, main, close } = await launch({ motion: true, inspect: true, env: { LEME_DEMO_LENTO_PENSAR: '7' } })
  try {
    await say(page, 'a tabela_pedidos voltou a duplicar?')
    const word = page.getByTestId('palavra')
    await expect(page.locator('.marca-leme .timao')).toHaveClass(/gira/)
    await main("require('electron').BrowserWindow.getAllWindows()[0].emit('minimize')")
    await expect(page.locator('html')).toHaveAttribute('data-hidden', '')
    const first = await word.textContent()
    await page.waitForTimeout(4_500)
    await expect(word).toHaveText(first!, { timeout: 500 })
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.locator('.timao.gira')).toHaveCount(0)
  } finally {
    await close()
  }
})
