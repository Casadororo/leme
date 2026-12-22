// A análise na pasta de um repositório, no app de verdade com o núcleo do demo: o leme abre uma na
// loja, diz isso e segue livre; quando ela acaba, responde ele mesmo; o painel lista as análises; com o
// máximo de abertas em 1 nas configurações, a segunda para a primeira, que fica para retomar; o
// «retomar» a traz de volta (e para a outra) e o «encerrar» a tira do painel. Em nenhum lugar a tela
// fala de como ela roda.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.locator('.done')).toHaveCount(done, { timeout: 30_000 })
}

test('a análise na pasta: o passo, o painel, parar por falta de vaga, retomar e encerrar', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await ask(page, 'investiga na loja por que a importação em lote está lenta', 2)
    const done = page.locator('.done')
    // A linha do fim não repete a análise: a caixa recolhida dela já diz o assunto, o tempo e o custo.
    await expect(done.last()).not.toContainText(/análise no loja \(\d+ s/)
    await expect(done.last()).toContainText(/^\d+,\d s · US\$ 0,150/)
    await expect(page.locator('.folded.analysis').first()).toContainText(/análise «importação lenta» no loja · \d+ s · US\$ 0,12/)
    await expect(page.locator('.column > .text:not(.partial):not(.note)').last()).toContainText('500 consultas')

    const panel = page.getByTestId('analises')
    const slow = panel.locator('.sched', { hasText: 'importação lenta' })
    await expect(slow).toContainText('loja · frente')
    await expect(slow).toContainText('ativa · agora · US$ 0,12')
    await expect(slow.getByRole('button', { name: 'Retomar importação lenta' })).toHaveCount(0)

    // Uma aberta por vez: a segunda análise para a primeira, que escreve o resumo e fica para retomar.
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const settings = page.getByRole('dialog', { name: 'Configurações' })
    await settings.getByRole('navigation').getByRole('button', { name: 'Análises', exact: true }).click()
    const idle = settings.getByLabel('Para depois de')
    await expect(idle).toHaveValue('15')
    const most = settings.getByLabel('Abertas ao mesmo tempo')
    await most.fill('1')
    await most.press('Enter')
    // O arquivo nasce no primeiro salvamento: antes dele, lê como vazio (e o poll tenta de novo).
    const saved = () => (fs.existsSync(path.join(demo, 'config', 'app.toml')) ? fs.readFileSync(path.join(demo, 'config', 'app.toml'), 'utf8') : '')
    await expect.poll(saved).toContain('max_alive = 1')
    // O núcleo guarda de 1 a 240 minutos, e a tela mostra o que ele guardou.
    await idle.fill('0')
    await idle.press('Enter')
    await expect(idle).toHaveValue('1')
    await idle.fill('15')
    await idle.press('Enter')
    await expect.poll(saved).toContain('idle_min = 15')
    await settings.getByRole('button', { name: 'Fechar' }).click()

    await ask(page, 'investiga na loja por que o webhook repete', 4)
    const hook = panel.locator('.sched', { hasText: 'webhook repetido' })
    await expect(hook).toContainText('ativa · agora')
    await expect(slow).toContainText('parada agora · US$ 0,24', { timeout: 15_000 })

    await slow.getByRole('button', { name: 'Retomar importação lenta' }).click()
    await expect(page.locator('.note', { hasText: 'retomei a análise «importação lenta» no acme/loja' })).toBeVisible()
    await expect(slow).toContainText('ativa · agora', { timeout: 15_000 })
    await expect(hook).toContainText('parada agora', { timeout: 15_000 })

    await slow.getByRole('button', { name: 'Encerrar importação lenta' }).click()
    await expect(page.locator('.note', { hasText: 'encerrei a análise «importação lenta» no acme/loja' })).toBeVisible()
    await expect(slow).toHaveCount(0)
    await expect(hook).toBeVisible()
    await expect(page.locator('.app')).not.toContainText(/claude code|sessão|sessões|opus|sonnet/i)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

// A análise que roda é a caixa viva da conversa (a mesma da pesquisa e do trabalho): aparece assim que
// começa, mostra uma linha só que troca no lugar (a altura não cresce), o tempo anda sozinho, e no fim
// recolhe numa linha antes da resposta do leme. Reaberto o leme, é a mesma linha.
test('a análise que roda: a caixa viva, a linha que troca no lugar, o recolhido e o mesmo depois de reabrir', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  const line = /análise «importação lenta» no loja · \d+ s · US\$ 0,12/
  try {
    const { page } = first
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que a importação em lote está lenta')
    await box.press('Enter')
    const live = page.locator('.block.analysis.is-live')
    await expect(live).toBeVisible({ timeout: 15_000 })
    await expect(live).toContainText('Analisando')
    await expect(live).toContainText('importação lenta')
    await expect(live).toContainText('loja')
    // O topo e o cabeçalho do painel contam a análise que roda, e o painel não mostra custo falso.
    await expect(page.getByTestId('contador')).toHaveText('1 rodando')
    await expect(page.getByTestId('analises').locator('.sched', { hasText: 'importação lenta' })).not.toContainText('US$ 0,00')
    // O «Pensando» não repete o que a caixa mostra.
    await expect(page.getByTestId('live')).toHaveCount(0)
    const heights = new Set<number>()
    const steps = new Set<string>()
    const times = new Set<string>()
    while (await live.count()) {
      const h = (await live.boundingBox({ timeout: 300 }).catch(() => null))?.height
      const s = await live.getByTestId('passo').innerText({ timeout: 300 }).catch(() => '')
      const t = await live.getByTestId('tempo').innerText({ timeout: 300 }).catch(() => '')
      if (h) heights.add(Math.round(h))
      if (s) steps.add(s)
      if (t) times.add(t)
      await page.waitForTimeout(150)
    }
    // O passo trocou na mesma linha: vários textos, sempre uma linha só, e a altura nunca mudou.
    expect(steps.size).toBeGreaterThanOrEqual(3)
    expect([...steps].some((s) => /leu \d+ arquivo/.test(s))).toBe(true)
    expect([...steps].every((s) => !s.includes('\n'))).toBe(true)
    expect([...heights]).toHaveLength(1)
    expect(times.size).toBeGreaterThanOrEqual(2)
    // Com ela rodando, a conversa seguiu: o turno que a abriu já tinha acabado.
    await expect(page.getByText('Eu respondo aqui com o que ela achar')).toBeVisible()
    // No fim, uma linha, e a resposta do leme vem embaixo dela.
    const folded = page.locator('.folded.analysis')
    await expect(folded).toHaveCount(1)
    await expect(folded).toContainText(line)
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 30_000 })
    const reply = page.locator('.column > .text:not(.partial):not(.note)').last()
    await expect(reply).toContainText('500 consultas')
    expect((await folded.boundingBox())!.y).toBeLessThan((await reply.boundingBox())!.y)
    // A caixa não vira tarefa do painel: a seção «Análises» segue como é.
    await expect(page.getByTestId('analises').locator('.sched', { hasText: 'importação lenta' })).toBeVisible()
    await expect(page.getByTestId('contador')).toHaveText('nada rodando')
    await expect(page.locator('.app')).not.toContainText(/claude code|sessão|sessões|opus|sonnet/i)

    // O seguimento na mesma análise: a caixa de novo, com o mesmo assunto, sem virar outra análise.
    await box.fill('investiga na loja por que a importação em lote está lenta, e confere de novo')
    await box.press('Enter')
    await expect(live).toBeVisible({ timeout: 15_000 })
    await expect(live).toContainText('importação lenta')
    await expect(page.locator('.folded.analysis')).toHaveCount(3, { timeout: 40_000 })
    await expect(page.locator('.done')).toHaveCount(5, { timeout: 30_000 })
    await expect(page.getByTestId('analises').locator('.sched')).toHaveCount(2)
  } finally {
    await first.close()
  }
  // Reaberto: a mesma conversa, com as mesmas linhas recolhidas.
  const again = await launch({ demo })
  try {
    const folded = again.page.locator('.folded.analysis')
    await expect(folded.first()).toContainText(line)
    await expect(again.page.locator('.block.analysis.is-live')).toHaveCount(0)
  } finally {
    await again.close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('parar a caixa da análise: para só aquele pedido, e a conversa dela fica para retomar', async () => {
  const { page, close } = await launch()
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que o webhook repete')
    await box.press('Enter')
    const live = page.locator('.block.analysis.is-live')
    await expect(live).toBeVisible({ timeout: 15_000 })
    await expect(live.getByTestId('passo')).toContainText(/lendo|buscando|rodando/)
    await live.getByRole('button', { name: 'parar' }).click()
    await expect(page.locator('.folded.analysis')).toContainText(/análise «webhook repetido» no loja · parada · \d+ s/, { timeout: 30_000 })
    const hook = page.getByTestId('analises').locator('.sched', { hasText: 'webhook repetido' })
    await expect(hook).toBeVisible()
    // Quem parou não recebe resposta dela: a conversa fica com o turno que a abriu.
    await box.fill('oi')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 15_000 })
    await expect(page.getByText('dedup confere a chave fora da transação')).toHaveCount(0)
  } finally {
    await close()
  }
})
