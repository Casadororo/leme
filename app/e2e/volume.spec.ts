// O volume: nada cresce sem teto. No dia cheio (12 trabalhos, 2 pesquisas, 12 prontas, 30 PRs), a
// conversa junta o que veio seguido e o painel agrupa, com o que precisa de você no topo; o bloco
// vivo tem um passo de agora e altura máxima.
import { expect, test } from '@playwright/test'
import { launch } from './app'

test('o dia cheio legível: avisos juntos, um lote, a pergunta, e o painel em grupos com «+N»', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // A conversa: os 4 fins de antes numa linha, os 4 trabalhos do pedido num bloco, a pergunta.
    await expect(page.getByTestId('avisos').locator('.event b')).toHaveText('4 terminaram: 3 trabalhos e 1 pesquisa')
    await page.getByTestId('avisos').getByRole('button', { name: 'ver' }).click()
    await expect(page.getByTestId('avisos').locator('.evlist li')).toHaveCount(4)
    const batch = page.getByTestId('lote')
    await expect(batch.locator('.verb')).toHaveText('4 trabalhos')
    await expect(batch.locator('.b-rows li')).toHaveCount(4)
    await expect(batch.locator('.b-rows li').first()).toHaveClass(/precisa-de-voce/)
    await expect(page.locator('[data-testid^="pergunta-"]')).toHaveCount(1)
    // Nenhuma linha de começo ou de fim solta: o que aparece é o que o leme juntou.
    await expect(page.locator('.column > .event')).toHaveCount(0)
    await expect(page.getByTestId('contador')).toHaveText('1 precisa de você')

    const panel = page.getByTestId('tarefas')
    await expect(panel.getByTestId('tarefas-conta')).toHaveText('13 rodando · 1 precisa de você')
    // Precisa de você no topo, rica: a pergunta inteira e as opções.
    const asks = panel.getByTestId('grupo-precisa')
    await expect(asks.locator('.task')).toHaveCount(1)
    await expect(asks.locator('.opts button')).toHaveCount(2)
    // Rodando, por frente: 2 de cada e o resto no «+N em X».
    const running = panel.getByTestId('grupo-rodando')
    await expect(running.locator('h5')).toHaveCount(3)
    await expect(running.locator('.task')).toHaveCount(6)
    await running.getByRole('button', { name: '+3 em pedidos' }).click()
    await expect(running.locator('.task')).toHaveCount(9)
    // Terminado: 3 e o resto no «+N».
    const done = panel.getByTestId('grupo-terminado')
    await expect(done.locator('.task')).toHaveCount(3)
    await expect(done.getByRole('button', { name: /^\+\d+$/ })).toBeVisible()
    // «Esperam você» vem do vigia, não das tarefas: 2 PRs dele e os 30 reviews pedidos numa linha só.
    const esperam = panel.getByTestId('grupo-esperam')
    await expect(esperam.locator('li:not(.w-asked)')).toHaveCount(2)
    await expect(esperam.getByTestId('esperam-reviews')).toContainText('30 reviews pedidos')
    await expect(page.getByTestId('esperam').locator('.ev-line')).toHaveText('2 PRs suas travadas · 30 reviews pedidos')
    // O que parou fica fechado.
    const stopped = panel.getByTestId('grupo-parou')
    await expect(stopped.locator('.task')).toHaveCount(0)
    await stopped.getByRole('button', { name: /^Parou/ }).click()
    await expect(stopped.locator('.task')).toHaveCount(2)
  } finally {
    await close()
  }
})

test('o bloco vivo tem teto: um passo de agora, a linha do que falta e altura máxima', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para corrigir a importação')
    await box.press('Enter')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.diff')).toContainText('src/importacao.rs', { timeout: 30_000 })
    // Os passos do plano; os itens do pedido são outra lista, recolhida numa linha.
    const steps = block.locator('.steps.focus')
    await expect(steps.locator('li.depois')).toHaveText(/^\d depois: /)
    await expect(steps.locator('li.agora')).toHaveCount(1)
    expect(await steps.locator('li').count()).toBeLessThanOrEqual(4)
    const height = (await block.boundingBox())!.height
    expect(height).toBeLessThanOrEqual(340)
  } finally {
    await close()
  }
})

test('a animação só anda à vista: para com a janela minimizada ou escondida e com o movimento reduzido', async () => {
  const { page, main, close } = await launch({ inspect: true })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para listar os arquivos da raiz')
    await box.press('Enter')
    // O único giro da tela é o do passo de agora, no bloco vivo à vista.
    const spin = page.locator('[data-testid^="bloco-trabalho:"] .steps .spin')
    await expect(spin).toBeVisible({ timeout: 30_000 })
    await expect(page.locator('.spin')).toHaveCount(1)
    await expect(page.locator('[data-testid^="bloco-trabalho:"]')).not.toHaveAttribute('data-off')
    const state = () => spin.evaluate((el) => getComputedStyle(el).animationName)
    // O relógio comum a todos os giros: começam na origem da página, e não quando aparecem.
    const start = () => spin.evaluate((el) => el.getAnimations()[0]?.startTime)
    expect(await state()).toBe('rot')
    await expect.poll(start).toBe(0)
    await expect(spin).toHaveCSS('animation-duration', '1s')
    await expect(spin).toHaveCSS('animation-timing-function', 'steps(30)')
    // A janela minimizada ou escondida pausa tudo, pelos eventos dela no processo principal: com
    // `backgroundThrottling` desligado, a página sozinha nunca se vê escondida.
    const window = "require('electron').BrowserWindow.getAllWindows()[0]"
    for (const [gone, back] of [['minimize', 'restore'], ['hide', 'show'], ['minimize', 'enter-full-screen']]) {
      await main(`${window}.emit('${gone}')`)
      await expect.poll(state).toBe('none')
      await main(`${window}.emit('${back}')`)
      await expect.poll(state).toBe('rot')
      await expect.poll(start).toBe(0)
    }
    // Recarregar com a janela minimizada: a página nova também nasce parada.
    await main(`${window}.emit('minimize')`)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('html')).toHaveAttribute('data-hidden', '')
    await expect.poll(state).toBe('none')
    await main(`${window}.emit('restore')`)
    await expect.poll(state).toBe('rot')
    // Com o movimento reduzido do sistema, nada anima.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    expect(await spin.evaluate((el) => getComputedStyle(el).animationName)).toBe('none')
  } finally {
    await close()
  }
})
