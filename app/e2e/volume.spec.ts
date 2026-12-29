// O volume: nada cresce sem teto. No dia cheio (12 trabalhos, 2 pesquisas, 12 prontas, 30 PRs), a conversa junta o que
// veio seguido e a barra agrupa, com o que precisa de você no topo e o que não cabe atrás de um botão.
import { expect, test } from '@playwright/test'
import { launch, row, say } from './app'

test('o dia cheio legível: avisos juntos, os prontos juntos, a pergunta, e a barra em grupos', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    // A conversa: os 4 fins de antes juntos, uma linha cada, e a pergunta.
    const ends = page.getByTestId('lote')
    await expect(ends).toHaveCount(1)
    await expect(ends.locator('.linha')).toHaveCount(4)
    await ends.locator('.linha').first().click()
    await expect(ends.locator('.resultado')).toHaveCount(1)
    await expect(page.locator('[data-testid^="pergunta-"]')).toHaveCount(1)
    // Nenhum começo e nenhum fim solto: o que aparece é o que o leme juntou.
    await expect(page.locator('.column > .aviso')).toHaveCount(0)
    await expect(page.getByTestId('aviso-contador')).toHaveText('1 precisa de você')

    // A barra: o que precisa de você no topo.
    const side = page.getByTestId('lateral')
    const asks = side.getByTestId('grupo-precisa')
    await expect(asks.locator('.item')).toHaveCount(1)
    await expect(side.locator('section').first()).toHaveAttribute('data-testid', 'grupo-precisa')
    // Rodando: cada um só com o nome (que quebra em duas linhas, no máximo), sem os passos.
    const running = side.getByTestId('grupo-rodando')
    await expect(running.locator('h3')).toHaveText('Em andamento 13')
    await expect(running.locator('.item')).toHaveCount(13)
    await expect(running.locator('.passos')).toHaveCount(0)
    expect((await running.locator('.item').first().boundingBox())!.height).toBeLessThanOrEqual(50)
    // Hoje: as mais novas e a que não terminou bem; o resto, no botão.
    const done = side.getByTestId('grupo-terminado')
    const all = Number((await done.locator('h3 span').textContent()) ?? 0)
    const few = await done.locator('.item').count()
    expect(few).toBeLessThan(all)
    const bad = await done.locator('.item:not(.r-pronto)').count()
    expect(bad).toBeGreaterThan(0)
    await done.getByRole('button', { name: `Mostrar as ${all}` }).click()
    await expect(done.locator('.item')).toHaveCount(all)
    await expect(done.locator('.item:not(.r-pronto)')).toHaveCount(bad)
    await done.getByRole('button', { name: 'Mostrar menos' }).click()
    await expect(done.locator('.item')).toHaveCount(few)
    // Os PRs vêm do vigia, não das tarefas: uma porta com a conta, sempre à vista embaixo.
    await expect(page.getByTestId('porta-prs')).toHaveText('Pull requests32')
    await expect(page.getByTestId('porta-prs')).toBeInViewport()
  } finally {
    await close()
  }
})

test('o trabalho vivo tem teto: uma linha do que faz agora, nada dele na conversa, e os arquivos na ficha', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para corrigir a importação')
    const job = row(page, 'trabalho')
    // Qualquer das três frases do roteiro: cada uma fica menos de 2 s, e a passada do núcleo pode pular a do meio.
    await expect(job.locator('.agora')).toContainText(/importação grava o pedido|conferir a chave|teste do lote/, { timeout: 30_000 })
    await expect(page.locator('[data-testid^="bloco-trabalho:"]')).toHaveCount(0)
    expect((await job.boundingBox())!.height).toBeLessThanOrEqual(340)
    await job.locator('.cobre').click()
    await expect(page.getByTestId('ficha').getByTestId('arquivos')).toContainText('src/importacao.rs', { timeout: 30_000 })
  } finally {
    await close()
  }
})

test('nada anda sozinho: parada, a tela não anima, e escondida ou com o movimento reduzido nem o que chega', async () => {
  const { page, main, close } = await launch({ inspect: true, motion: true })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
    // Com um trabalho rodando, a única animação sem fim é o brilho do relógio dele.
    const now = row(page, 'trabalho').locator('.agora .entra')
    await expect(now).toBeVisible({ timeout: 30_000 })
    const endless = () => page.evaluate(() => document.getAnimations().filter((a) => a.effect?.getComputedTiming().endTime === Infinity && !(a.effect as KeyframeEffect).target?.classList.contains('brilho')).length)
    // O timão gira só enquanto o leme responde.
    await expect(page.locator('.timao.gira')).toHaveCount(0)
    expect(await endless()).toBe(0)
    const state = () => now.evaluate((el) => getComputedStyle(el).animationName)
    expect(await state()).toBe('entra')
    // A janela minimizada ou escondida para tudo, pelos eventos dela no processo principal: com
    // `backgroundThrottling` desligado, a página sozinha nunca se vê escondida.
    const window = "require('electron').BrowserWindow.getAllWindows()[0]"
    for (const [gone, back] of [['minimize', 'restore'], ['hide', 'show'], ['minimize', 'enter-full-screen']]) {
      await main(`${window}.emit('${gone}')`)
      await expect.poll(state).toBe('none')
      await main(`${window}.emit('${back}')`)
      await expect.poll(state).toBe('entra')
    }
    // Recarregar com a janela minimizada: a página nova também nasce parada.
    await main(`${window}.emit('minimize')`)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('html')).toHaveAttribute('data-hidden', '')
    await expect.poll(state).toBe('none')
    await main(`${window}.emit('restore')`)
    await expect.poll(state).toBe('entra')
    // Com o movimento reduzido do sistema, nada anima.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    expect(await state()).toBe('none')
  } finally {
    await close()
  }
})
