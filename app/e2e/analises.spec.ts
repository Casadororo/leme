// A análise na pasta de um repositório, no app de verdade com o núcleo do demo: o leme abre uma na
// loja e responde ele mesmo, com o passo na linha do pensamento; o painel lista as análises; com o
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
    await ask(page, 'investiga na loja por que a importação em lote está lenta', 1)
    const done = page.locator('.done')
    await expect(done.first()).toContainText(/trabalhou numa análise no loja \(\d+ s · US\$ 0,12\)/)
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
    const saved = () => fs.readFileSync(path.join(demo, 'config', 'app.toml'), 'utf8')
    await expect.poll(saved).toContain('max_alive = 1')
    // O núcleo guarda de 1 a 240 minutos, e a tela mostra o que ele guardou.
    await idle.fill('0')
    await idle.press('Enter')
    await expect(idle).toHaveValue('1')
    await idle.fill('15')
    await idle.press('Enter')
    await expect.poll(saved).toContain('idle_min = 15')
    await settings.getByRole('button', { name: 'Fechar' }).click()

    await ask(page, 'investiga na loja por que o webhook repete', 2)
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
    fs.rmSync(demo, { recursive: true, force: true })
  }
})
