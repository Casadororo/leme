// A agenda no app de verdade, com o núcleo do demo: a ordem dada na conversa aparece no painel, a
// primeira vez fica quieta sem novidade, a novidade vira uma tarefa pronta, o lembrete chega na hora
// com o som de «precisa de você», o que passou com o leme fechado vira uma linha ao abrir, e os tetos
// de custo se mudam nas configurações. O som se confere espiando o Web Audio, nunca ouvindo.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, order } from './app'

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.locator('.done')).toHaveCount(done, { timeout: 30_000 })
}

/** Conta cada nota tocada pelo Web Audio, desde o carregamento da página. */
function spy() {
  const w = window as unknown as { tones: number }
  w.tones = 0
  const start = OscillatorNode.prototype.start
  OscillatorNode.prototype.start = function (...a: Parameters<typeof start>) {
    w.tones++
    return start.apply(this, a)
  }
}

test('a ordem dada na conversa: no painel, quieta sem novidade, listada e cancelada pelo painel', async () => {
  const { page, close } = await launch()
  try {
    await ask(page, 'de 15 em 15 minutos, confere a versão no ar e me chama quando subir', 1)
    const agenda = page.getByTestId('agendado')
    const row = agenda.locator('.sched', { hasText: 'deploy de hoje' })
    await expect(row).toContainText('a cada 15 min até achar ou 23:59')
    // A primeira vez roda agora, escondida: sem novidade, nada na conversa nem nas tarefas.
    await expect(row).toContainText(/próxima às \d\d:\d\d · última \d\d:\d\d · sem novidade/, { timeout: 20_000 })
    await expect(page.locator('.task')).toHaveCount(0)
    await expect(page.locator('.event', { hasText: 'deploy de hoje' })).toHaveCount(0)

    await ask(page, 'o que está agendado?', 2)
    await expect(page.getByText(/1 ordem agendada/)).toBeVisible()

    await agenda.getByRole('button', { name: 'Cancelar deploy de hoje' }).click()
    await expect(page.locator('.note', { hasText: 'cancelei «deploy de hoje»' })).toBeVisible()
    await expect(agenda).toBeHidden()
  } finally {
    await close()
  }
})

test('a novidade vira tarefa pronta, e o lembrete chega na hora com o som de «precisa de você»', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.addInitScript(spy)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const tones = () => page.evaluate(() => (window as unknown as { tones: number }).tones)
    // O merge que o demo grava ao subir vem antes: os avisos seguidos viram uma linha só.
    await expect(page.locator('.event', { hasText: 'merge acme/loja#31' })).toBeVisible()

    await ask(page, 'a cada 30 min, confere se o acme/loja#91 foi mergeado e me chama', 1)
    const task = page.locator('.task', { hasText: 'merge do #91' })
    await expect(task).toContainText('pronto', { timeout: 20_000 })
    await expect(task).toContainText('foi mergeado às 14:02')
    await expect(page.locator('.event', { hasText: 'a ordem «merge do #91» achou novidade' })).toBeVisible()
    // «Até achar»: achou, acabou.
    await expect(page.getByTestId('agendado')).toBeHidden()

    await page.waitForTimeout(500)
    const before = await tones()
    order(demo, { id: 'agenda:e2e', kind: 'lembrete', title: 'conferir a versão no ar', next: Date.now() + 1500 })
    const line = page.locator('.event.lembrete')
    await expect(line).toContainText('lembrete: conferir a versão no ar', { timeout: 10_000 })
    await expect(line).toHaveCount(1)
    await expect.poll(tones).toBeGreaterThan(before)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})

test('com o leme fechado nada roda: ao abrir, uma linha diz o que passou', async () => {
  const demo = demoDir()
  order(demo, { id: 'agenda:passou', kind: 'lembrete', title: 'revisar o PR do frete', next: Date.now() - 10 * 60_000 })
  const { page, close } = await launch({ demo })
  try {
    await expect(page.locator('.note', { hasText: 'com o leme fechado: o lembrete «revisar o PR do frete» era hoje às' })).toBeVisible({ timeout: 10_000 })
    await expect(page.locator('.event.lembrete')).toHaveCount(0)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})

test('os tetos de custo da agenda nas configurações vão ao app.toml', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Agenda', exact: true }).click()
    const run = dialog.getByLabel('Teto por vez')
    await expect(run).toHaveValue('0,30')
    await run.fill('0,5')
    await run.press('Enter')
    const day = dialog.getByLabel('Teto por dia')
    await day.fill('99')
    await day.press('Enter')
    const saved = () => fs.readFileSync(path.join(demo, 'config', 'app.toml'), 'utf8')
    await expect.poll(saved).toContain('per_run_usd = 0.5')
    // O núcleo guarda até 50 por dia, e a tela mostra o que ele guardou.
    await expect.poll(saved).toContain('per_day_usd = 50.0')
    await expect(day).toHaveValue('50,00')
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})
