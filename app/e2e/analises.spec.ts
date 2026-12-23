// A análise na pasta de um repositório, no app de verdade com o núcleo do demo: o leme abre uma na
// loja, diz isso e segue livre; quando ela acaba, responde ele mesmo; o painel lista as análises; com o
// máximo de abertas em 1 nas configurações, a segunda para a primeira, que fica para retomar; o
// «retomar» a traz de volta (e para a outra) e o «encerrar» a tira do painel. Em nenhum lugar a tela
// fala de como ela roda.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.getByTestId('rodape')).toHaveCount(done, { timeout: 30_000 })
}

/** A linha de uma análise na barra, rodando ou não; o clique a abre (onde é, o custo, retomar e encerrar). */
const analysis = (page: Page, subject: string) => page.getByTestId('lateral').locator('[data-testid^="analise-s"]', { hasText: subject })
const open = async (page: Page, subject: string) => {
  const cover = analysis(page, subject).locator('.cobre')
  if ((await cover.getAttribute('aria-expanded')) !== 'true') await cover.click()
}

test('a análise na pasta: o passo, o painel, parar por falta de vaga, retomar e encerrar', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await ask(page, 'investiga na loja por que a importação em lote está lenta', 2)
    // O rodapé da resposta não repete a análise: a linha dela já a diz.
    await expect(page.getByTestId('rodape').last()).not.toContainText(/análise no loja \(\d+ s/)
    await expect(page.locator('.nota.analise').first()).toHaveText('Análise «importação lenta» no loja')
    await expect(page.locator('.column .resposta > .text').last()).toContainText('500 consultas')

    const slow = analysis(page, 'importação lenta')
    await open(page, 'importação lenta')
    await expect(slow).toContainText('loja · frente')
    await expect(slow).toContainText('ativa · agora · US$ 0,12')
    await expect(slow.getByRole('button', { name: 'Encerrar importação lenta' })).toBeVisible()
    await expect(slow.getByRole('button', { name: 'Retomar importação lenta' })).toHaveCount(0)
    // Soft: o tempo e o custo do turno ficam nos passos da resposta; a resposta sem passos não os mostra em lugar
    // nenhum (defeito anotado).
    await expect.soft(page.locator('.column .resposta').last()).toContainText('US$ 0,15', { timeout: 2000 })

    // Uma aberta por vez: a segunda análise para a primeira, que escreve o resumo e fica para retomar.
    await page.getByRole('button', { name: 'Configurações', exact: true }).click()
    await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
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
    const hook = analysis(page, 'webhook repetido')
    await expect(hook).toContainText('ativa · agora')
    await open(page, 'importação lenta')
    await expect(slow).toContainText('parada agora · US$ 0,24', { timeout: 15_000 })

    await slow.getByRole('button', { name: 'Retomar importação lenta' }).click()
    await expect(page.locator('.nota', { hasText: 'retomei a análise «importação lenta» no acme/loja' })).toBeVisible()
    await expect(slow).toContainText('ativa · agora', { timeout: 15_000 })
    await expect(hook).toContainText('parada agora', { timeout: 15_000 })

    await open(page, 'importação lenta')
    await slow.getByRole('button', { name: 'Encerrar importação lenta' }).click()
    await expect(page.locator('.nota', { hasText: 'encerrei a análise «importação lenta» no acme/loja' })).toBeVisible()
    await expect(slow).toHaveCount(0)
    await expect(hook).toBeVisible()
    await expect(page.locator('.corpo')).not.toContainText(/claude code|sessão|sessões|opus|sonnet/i)
  } finally {
    await close()
    await removeDir(demo)
  }
})

// A análise que roda aparece na barra assim que começa, com o passo e o tempo andando sem a linha crescer,
// e no fim deixa uma linha na conversa antes da resposta do leme. Reaberto o leme, é a mesma linha.
test('a análise que roda: a linha na barra, o passo que troca no lugar, a linha do fim e o mesmo depois de reabrir', async () => {
  const demo = demoDir()
  const first = await launch({ demo })
  const line = 'Análise «importação lenta» no loja'
  try {
    const { page } = first
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que a importação em lote está lenta')
    await box.press('Enter')
    const live = page.getByTestId('grupo-rodando').locator('[data-testid^="analise-s"]')
    await expect(live).toBeVisible({ timeout: 15_000 })
    await expect(live).toContainText('trabalhando')
    await expect(live).toContainText('importação lenta')
    // A barra conta a análise que roda, e não mostra custo falso.
    await expect(page.getByTestId('grupo-rodando').locator('h3')).toContainText('Em andamento')
    await expect(live).not.toContainText('US$ 0,00')
    // O «pensando» não se repete enquanto a análise roda.
    await expect(page.getByTestId('live')).toHaveCount(0)
    const heights = new Set<number>()
    const steps = new Set<string>()
    const times = new Set<string>()
    while (await live.count()) {
      const h = (await live.boundingBox({ timeout: 300 }).catch(() => null))?.height
      const s = (await live.locator('.agora').allInnerTexts().catch(() => [])).join(' | ')
      const t = await live.locator('.tempo').innerText({ timeout: 100 }).catch(() => '')
      if (h) heights.add(Math.round(h))
      if (s) steps.add(s)
      if (t) times.add(t)
      await page.waitForTimeout(150)
    }
    expect([...heights]).toHaveLength(1)
    // Soft: a barra diz só «trabalhando agora», sem o passo nem o tempo, e a análise não tem ficha (defeito anotado).
    expect.soft(steps.size, `passos vistos: ${[...steps].join(' / ')}`).toBeGreaterThanOrEqual(3)
    expect.soft([...steps].some((s) => /leu \d+ arquivo/.test(s))).toBe(true)
    expect.soft(times.size, 'o tempo da análise que roda').toBeGreaterThanOrEqual(2)
    // Com ela rodando, a conversa seguiu: o turno que a abriu já tinha acabado.
    await expect(page.getByText('Eu respondo aqui com o que ela achar')).toBeVisible()
    // No fim, uma linha, e a resposta do leme vem embaixo dela.
    const folded = page.locator('.nota.analise')
    await expect(folded).toHaveCount(1)
    await expect(folded).toHaveText(line)
    await expect(page.getByTestId('rodape')).toHaveCount(2, { timeout: 30_000 })
    const reply = page.locator('.column .resposta > .text').last()
    await expect(reply).toContainText('500 consultas')
    expect((await folded.boundingBox())!.y).toBeLessThan((await reply.boundingBox())!.y)
    // Ela não vira tarefa da barra: segue como análise.
    await expect(analysis(page, 'importação lenta')).toBeVisible()
    await expect(page.locator('[data-testid^="tarefa-"]')).toHaveCount(0)
    await expect(live).toHaveCount(0)
    await expect(page.locator('.corpo')).not.toContainText(/claude code|sessão|sessões|opus|sonnet/i)

    // O seguimento na mesma análise: roda de novo, com o mesmo assunto, sem virar outra análise.
    await box.fill('investiga na loja por que a importação em lote está lenta, e confere de novo')
    await box.press('Enter')
    await expect(live).toBeVisible({ timeout: 15_000 })
    await expect(live).toContainText('importação lenta')
    await expect(page.locator('.nota.analise')).toHaveCount(3, { timeout: 40_000 })
    await expect(page.getByTestId('rodape')).toHaveCount(5, { timeout: 30_000 })
    await expect(page.locator('[data-testid^="analise-s"]')).toHaveCount(2)
  } finally {
    await first.close()
  }
  // Reaberto: a mesma conversa, com as mesmas linhas.
  const again = await launch({ demo })
  try {
    await expect(again.page.locator('.nota.analise').first()).toHaveText(line)
    await expect(again.page.getByTestId('grupo-rodando').locator('[data-testid^="analise-s"]')).toHaveCount(0)
  } finally {
    await again.close()
    await removeDir(demo)
  }
})

test('parar a análise que roda: para só aquele pedido, e a conversa dela fica para retomar', async () => {
  const { page, close } = await launch()
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que o webhook repete')
    await box.press('Enter')
    const live = page.getByTestId('grupo-rodando').locator('[data-testid^="analise-s"]')
    await expect(live).toBeVisible({ timeout: 15_000 })
    // Parar é diferente de «Encerrar», que tira a análise da barra.
    await live.getByRole('button', { name: /^parar/i }).click({ timeout: 5000 })
    await expect(page.locator('.nota.analise')).toHaveText('Análise «webhook repetido» no loja · parada', { timeout: 30_000 })
    await expect(analysis(page, 'webhook repetido')).toBeVisible()
    // Quem parou não recebe resposta dela: a conversa fica com o turno que a abriu.
    await box.fill('oi')
    await box.press('Enter')
    await expect(page.getByTestId('rodape')).toHaveCount(2, { timeout: 15_000 })
    await expect(page.getByText('dedup confere a chave fora da transação')).toHaveCount(0)
  } finally {
    await close()
  }
})
