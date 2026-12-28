// A agenda no app de verdade, com o núcleo do demo: a ordem dada na conversa aparece no painel, a
// primeira vez fica quieta sem novidade, a novidade vira uma tarefa pronta, o lembrete chega na hora
// com o som de «precisa de você», o que passou com o leme fechado vira uma linha ao abrir, e os tetos
// de custo se mudam nas configurações. O som se confere espiando o Web Audio, nunca ouvindo, e a
// notificação do sistema pelo que o processo principal do demo anota em notificacoes.txt.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, is, launch, order, removeDir, row } from './app'

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.getByTestId('rodape')).toHaveCount(done, { timeout: 30_000 })
}

/** As configurações inteiras, pelo painel delas, na seção pedida. */
async function settings(page: Page, section: string) {
  await page.getByRole('button', { name: 'Configurações', exact: true }).click()
  await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  await dialog.getByRole('navigation').getByRole('button', { name: section, exact: true }).click()
  return dialog
}

/** As ordens agendadas na barra. */
const orders = (page: Page) => page.getByTestId('grupo-rodando').locator('[data-testid^="agendada-"]')

/** As notificações que a tela pediu ao processo principal, na ordem. */
function notices(demo: string): { group: string; title: string; body: string; to: { k: string; id: string } }[] {
  const f = path.join(demo, 'notificacoes.txt')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []
}

/** A janela sai de foco (true) ou volta a ele (false): sem tela, a página finge o que o sistema faria. */
async function away(page: Page, on: boolean) {
  await page.evaluate((on) => {
    document.hasFocus = () => !on
    window.dispatchEvent(new Event(on ? 'blur' : 'focus'))
  }, on)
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

/** O fuso que põe o núcleo do demo por volta do meio-dia. Perto da meia-noite, a ordem sem «até»
 * acaba na primeira vez, e o que venceu há 10 min já não é de «hoje». */
const noon = () => ({ LEME_DEMO_FUSO: String(12 - new Date().getUTCHours()) })

test('a ordem dada na conversa: no painel, quieta sem novidade, listada e cancelada pelo painel', async () => {
  const { page, close } = await launch({ env: noon() })
  try {
    await ask(page, 'de 15 em 15 minutos, confere a versão no ar e me chama quando subir', 1)
    const row = orders(page).filter({ hasText: 'deploy de hoje' })
    await expect(row).toContainText('a cada 15 min até achar ou 23:59')
    // A próxima e a última vez ficam na barra larga.
    await page.getByRole('button', { name: 'alargar a barra' }).click()
    // A primeira vez roda agora, escondida: sem novidade, nada na conversa nem nas tarefas.
    await expect(row).toContainText(/próxima às \d\d:\d\d · última \d\d:\d\d · sem novidade/, { timeout: 20_000 })
    await expect(page.locator('[data-testid^="tarefa-"], [data-testid^="bloco-"]')).toHaveCount(0)
    await expect(page.locator('.event', { hasText: 'deploy de hoje' })).toHaveCount(0)

    await ask(page, 'o que está agendado?', 2)
    await expect(page.getByText(/1 ordem agendada/)).toBeVisible()

    await row.getByRole('button', { name: 'Cancelar deploy de hoje' }).click()
    await expect(page.locator('.nota', { hasText: 'cancelei «deploy de hoje»' })).toBeVisible()
    await expect(orders(page)).toHaveCount(0)
  } finally {
    await close()
  }
})

test('a novidade vira tarefa pronta, e o lembrete chega na hora, com o som e a notificação de «precisa de você»', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await page.addInitScript(spy)
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const tones = () => page.evaluate(() => (window as unknown as { tones: number }).tones)
    // O resumo que o demo grava ao subir vem antes: os avisos seguidos viram uma linha só.
    await expect(page.locator('.event', { hasText: '1 PR mergeado (acme/loja#31)' })).toBeVisible()
    await away(page, true)

    await ask(page, 'a cada 30 min, confere se o acme/loja#91 foi mergeado e me chama', 1)
    const task = row(page, 'pesquisa').filter({ hasText: 'merge do #91' })
    await is(task, 'pronto')
    // O resultado, na conversa.
    await expect(page.locator('[data-testid^="bloco-pesquisa:"]', { hasText: 'merge do #91' })).toContainText('foi mergeado às 14:02')
    // Na conversa, a novidade é o resultado da tarefa, uma vez só e sem a linha de aviso repetindo.
    await expect(page.locator('[data-testid^="bloco-pesquisa:"]', { hasText: 'merge do #91' })).toHaveCount(1)
    // «Até achar»: achou, acabou.
    await expect(orders(page)).toHaveCount(0)
    // Fora de foco, a novidade notifica no grupo de «precisa de você», e o clique leva à tarefa.
    await expect.poll(() => notices(demo).length).toBe(1)
    const [news] = notices(demo)
    expect(news).toMatchObject({ group: 'precisa', title: 'Novidade · merge do #91', to: { k: 'agenda' } })
    expect(news.body).toContain('foi mergeado às 14:02')
    expect(news.to.id).toMatch(/^pesquisa:/)
    // De volta à janela, o que se juntou foi visto: o lembrete abre uma notificação nova.
    await away(page, false)
    await away(page, true)

    await page.waitForTimeout(500)
    const before = await tones()
    order(demo, { id: 'agenda:e2e', kind: 'lembrete', title: 'conferir a versão no ar', next: Date.now() + 1500 })
    const line = page.locator('.event.lembrete')
    await expect(line).toContainText('Lembrete: conferir a versão no ar', { timeout: 10_000 })
    await expect(line.locator('.ev-line')).toHaveAttribute('title', /\d\d:\d\d · .*lembrete: conferir a versão no ar/)
    await expect(line).toHaveCount(1)
    await expect.poll(tones).toBeGreaterThan(before)
    await expect.poll(() => notices(demo).length).toBe(2)
    expect(notices(demo)[1]).toMatchObject({ group: 'precisa', title: 'Lembrete · conferir a versão no ar', body: '', to: { k: 'agenda' } })
    expect(notices(demo)[1].to.id).toMatch(/^agenda:e2e@/)

    // A espera: aconteceu, uma linha com o link e a notificação.
    await away(page, false)
    await away(page, true)
    order(demo, { id: 'agenda:espera', kind: 'espera', title: 'protótipo do card 12', target: 'card 12', next: Date.now() + 1500 })
    const found = page.locator('.event.espera')
    await expect(found).toContainText('protótipo do card 12', { timeout: 15_000 })
    await expect(found.getByTestId('abrir-link')).toHaveAttribute('href', 'https://itens.example.test/c/12')
    await expect.poll(() => notices(demo).length).toBe(3)
    expect(notices(demo)[2]).toMatchObject({ group: 'precisa', title: 'Aconteceu o que você esperava: protótipo do card 12', to: { k: 'agenda' } })
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('com o leme fechado nada roda: ao abrir, uma linha diz o que passou', async () => {
  const demo = demoDir()
  order(demo, { id: 'agenda:passou', kind: 'lembrete', title: 'revisar o PR do frete', next: Date.now() - 10 * 60_000 })
  const { page, close } = await launch({ demo, env: noon() })
  try {
    await expect(page.locator('.nota', { hasText: 'com o leme fechado: o lembrete «revisar o PR do frete» era hoje às' })).toBeVisible({ timeout: 10_000 })
    await expect(page.locator('.event.lembrete')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('os tetos de custo da agenda nas configurações vão ao app.toml', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    const dialog = await settings(page, 'Agenda')
    const run = dialog.getByLabel('Teto por vez')
    await expect(run).toHaveValue('0,30')
    await run.fill('0,5')
    await run.press('Enter')
    const day = dialog.getByLabel('Teto por dia')
    await day.fill('99')
    await day.press('Enter')
    const toml = path.join(demo, 'config', 'app.toml')
    const saved = () => (fs.existsSync(toml) ? fs.readFileSync(toml, 'utf8') : '')
    await expect.poll(saved).toContain('per_run_usd = 0.5')
    // O núcleo guarda até 50 por dia, e a tela mostra o que ele guardou.
    await expect.poll(saved).toContain('per_day_usd = 50.0')
    await expect(day).toHaveValue('50,00')
  } finally {
    await close()
    await removeDir(demo)
  }
})
