// A memória à vista: a tela «Memória» (as frentes com o cartão para editar, os fatos com o selo e o
// histórico, as entidades e a busca), o «lembrou N» da resposta abrindo o que pesou nela com o «não
// vale mais», e a pergunta «o que você lembra sobre…» pela conversa. O núcleo do demo traz fatos e
// trechos sintéticos; o `gh` dele diz que o acme/loja#12 e o acme/fretes#215 estão mergeados.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { heard } from '../src/chat'
import type { Memory } from '../src/protocol/Memory'
import { demoDir, launch, removeDir } from './app'

async function ask(page: Page, text: string, done: number) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
  await expect(page.getByTestId('rodape')).toHaveCount(done, { timeout: 30_000 })
}

/** As linhas `invalid` que o núcleo gravou no log do demo (a verdade, que o `rebuild` refaz). */
function marks(demo: string): { kind: string; id: string; back: boolean }[] {
  const dir = path.join(demo, 'data', 'log')
  return fs
    .readdirSync(dir)
    .filter((f) => /^\d{4}-\d{2}\.jsonl$/.test(f))
    .flatMap((f) => fs.readFileSync(path.join(dir, f), 'utf8').trim().split('\n'))
    .map((l) => JSON.parse(l))
    .filter((v) => v.t === 'invalid')
}

test('a lista inteira e a da resposta não se perdem, também quando chegam no mesmo quadro', () => {
  const [all, turn] = [{ query: '', turn: false } as Memory, { query: '', turn: true } as Memory]
  expect(heard(heard({}, all), turn)).toEqual({ last: turn, all, turn })
  expect(heard(heard({}, turn), all)).toEqual({ last: all, all, turn })
})

test('uma lembrança se lê sem crase solta e com a data de sempre, também no selo e no cartão da frente', async () => {
  const { page, main, close } = await launch({ inspect: true })
  try {
    await page.getByRole('button', { name: 'Memória', exact: true }).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await expect(dialog.getByRole('heading', { name: 'O que eu sei' })).toBeVisible()
    const fact = { id: 9001, kind: 'correção', text: 'A `tabela_pedidos` mudou em 2026-12-22. Branch fix/2026-12-20-lote, https://x.test/r?dia=2026-12-19, pedido 4500-12-34, e o `corte no', date: '22/12/2026', origin: 'GitHub', source: null, link: null, seal: 'mergeado ✓ 2026-12-22', checked: '2026-12-23 02:14', gone: null, back: false }
    const front = { id: 'pedidos', name: 'Pedidos', state: 'aberta', ago: 'agora', card: 'Desde 2026-12-21, a `chave` vale: `dia = 2026-12-20`, [o painel](https://x.test/r?dia=2026-12-19) e https://x.test/2026-12-18.' }
    const memory = { query: '', turn: false, fronts: [front], facts: [fact], facts_total: 1, entities: [], entities_total: 0, excerpts: [], note: null }
    // O núcleo manda a lista de novo quando os selos chegam: daqui em diante ela não passa, ou apagaria a deste teste.
    await main(`(() => {
      const w = require('electron').BrowserWindow.getAllWindows()[0].webContents
      const send = w.send.bind(w)
      w.send = (to, o) => o?.t === 'memory' || send(to, o)
      send('leme:out', ${JSON.stringify({ t: 'memory', memory })})
    })()`)
    const row = dialog.getByTestId('fato-9001')
    await expect(row.locator('.fato')).toHaveText('A tabela_pedidos mudou em 22/12/2026. Branch fix/2026-12-20-lote, https://x.test/r?dia=2026-12-19, pedido 4500-12-34, e o corte no')
    await expect(row.locator('code')).toHaveText('tabela_pedidos')
    await expect(row.getByTitle('conferido em 23/12/2026 02:14')).toHaveText('mergeado ✓ 22/12/2026')
    await dialog.locator('summary', { hasText: 'Frentes' }).click()
    await dialog.getByTestId('frente-pedidos').locator('summary').click()
    await expect(dialog.locator('.cartao-frente')).toHaveText('Desde 21/12/2026, a chave vale: dia = 2026-12-20, o painel e https://x.test/2026-12-18.')
    await expect(dialog.locator('.cartao-frente').getByRole('link', { name: 'o painel' })).toHaveAttribute('href', 'https://x.test/r?dia=2026-12-19')
  } finally {
    await close()
  }
})

test('a tela de memória: as frentes e o cartão, os fatos com o selo e o histórico, as entidades e a busca', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    // Pelo botão da barra; Esc fecha, e o Ctrl+M abre de novo.
    await page.getByRole('button', { name: 'Memória', exact: true }).click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await expect(dialog.getByRole('heading', { name: 'Frentes' })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await page.keyboard.press('Control+M')
    await expect(dialog.getByRole('heading', { name: 'Frentes' })).toBeVisible()

    // O cartão da frente se lê e se edita ali, e o núcleo grava no arquivo da frente.
    await dialog.locator('summary', { hasText: 'Frentes' }).click()
    const front = dialog.getByTestId('frente-pedidos')
    await front.locator('summary').click()
    await expect(front.locator('.cartao-frente')).toContainText('falta a importação em lote')
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    const text = front.getByRole('textbox', { name: 'Cartão de Pedidos duplicados' })
    await text.fill('# Pedidos duplicados\n\n## Estado\n\nA importação em lote confere a chave desde hoje.\n')
    await front.getByRole('button', { name: 'Salvar' }).click()
    await expect(front.locator('.cartao-frente')).toContainText('confere a chave desde hoje')
    const file = path.join(demo, 'data', 'cards', 'pedidos.md')
    expect(fs.readFileSync(file, 'utf8')).toContain('confere a chave desde hoje')
    // Mudou no arquivo enquanto a tela editava: nada se grava, o aviso aparece e o texto fica na caixa.
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    fs.writeFileSync(file, '# Pedidos duplicados\n\nMudou num editor.\n')
    await text.fill('# Pedidos duplicados\n\nA minha versão.\n')
    await front.getByRole('button', { name: 'Salvar' }).click()
    await expect(dialog.getByRole('status')).toContainText('o cartão mudou fora desta tela')
    expect(fs.readFileSync(file, 'utf8')).toContain('Mudou num editor')
    await expect(text).toHaveValue(/A minha versão/)
    // Salvar de novo grava por cima da versão de agora.
    await front.getByRole('button', { name: 'Salvar' }).click()
    await expect.poll(() => fs.readFileSync(file, 'utf8')).toContain('A minha versão')

    // Os fatos: o selo chega da conferência, a fonte é o PR, e o que não vale mais fica no histórico.
    const dedup = dialog.getByTestId('fato-1')
    await expect(dedup.locator('.ok')).toHaveText(/^mergeado ✓/, { timeout: 20_000 })
    await expect(dedup.getByRole('link', { name: 'acme/loja#12' })).toBeVisible()
    const old = dialog.getByTestId('fato-6')
    await expect(old).toHaveClass(/fora/)
    await expect(old).toContainText(/não vale mais desde \d\d\/\d\d\/\d{4}/)
    // «Não vale mais» num fato, e a volta.
    const lot = dialog.getByTestId('fato-2')
    await lot.getByRole('button', { name: 'Não vale mais' }).click()
    await expect(lot).toHaveClass(/fora/)
    await lot.getByRole('button', { name: 'Voltar a valer' }).click()
    await expect(lot).not.toHaveClass(/fora/)
    expect(marks(demo).filter((m) => m.kind === 'fato' && m.id === '2').map((m) => m.back)).toEqual([false, true])

    // As entidades: o clique busca por ela, e a busca traz os fatos e os trechos dela.
    await dialog.locator('summary', { hasText: 'Entidades' }).click()
    await dialog.getByRole('button', { name: /^pr:acme\/fretes#215/ }).click()
    await expect(dialog.getByLabel('Buscar na memória')).toHaveValue('pr:acme/fretes#215')
    await expect(dialog.getByRole('heading', { name: 'Fatos' })).toBeVisible()
    await expect(dialog.getByTestId('fato-4')).toBeVisible()
    await expect(dialog.getByTestId('fato-5')).toBeVisible()
    await expect(dialog.getByTestId('trecho-demo-4')).toBeVisible()
    // A busca em texto livre.
    await dialog.getByLabel('Buscar na memória').fill('fila de e-mails')
    await expect(dialog.getByTestId('fato-2')).toBeVisible()
    await expect(dialog.getByTestId('trecho-demo-3')).toBeVisible()
    await expect(dialog.getByTestId('fato-4')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o «lembrou N» abre o que pesou na resposta, e o que não vale mais sai da próxima', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    await ask(page, 'a tabela_pedidos voltou a duplicar linha?', 1)
    const recalled = page.getByTestId('lembrou')
    await expect(recalled).toHaveText('lembrou 5')
    // O clique abre a memória, e não os passos do pensamento.
    await recalled.click()
    await expect(page.locator('.column .dobra.on')).toHaveCount(0)
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await expect(dialog.getByRole('heading', { name: 'Pesou nesta resposta' })).toBeVisible()
    const lot = dialog.getByTestId('fato-2')
    await expect(lot).toContainText('fila de e-mails no lote antigo')
    await expect(dialog.getByTestId('trecho-demo-1')).toBeVisible()
    await lot.getByRole('button', { name: 'Não vale mais' }).click()
    await expect(lot).toHaveClass(/fora/)
    // O trecho também sai.
    await dialog.getByTestId('trecho-demo-3').getByRole('button', { name: 'Não vale mais' }).click()
    await expect(dialog.getByTestId('trecho-demo-3')).toHaveClass(/fora/)
    await page.keyboard.press('Escape')

    // A mesma pergunta de novo: o fato e o trecho que não valem mais não pesam nela.
    await ask(page, 'a tabela_pedidos voltou a duplicar linha?', 2)
    await page.getByTestId('lembrou').nth(1).click()
    // Só o que pesou nesta: o resto do que ele sabe vem embaixo, em «Também sei».
    const weighed = dialog.locator('h3:has-text("Pesou nesta resposta") + ul')
    await expect(weighed.getByTestId('fato-3')).toBeVisible()
    await expect(weighed.getByTestId('fato-2')).toHaveCount(0)
    await expect(dialog.getByTestId('trecho-demo-3')).toHaveCount(0)
    // Na lista da primeira resposta, eles continuam, no histórico.
    await page.keyboard.press('Escape')
    await page.getByTestId('lembrou').first().click()
    await expect(weighed.getByTestId('fato-2')).toHaveClass(/fora/)
    await page.keyboard.press('Escape')

    // Pela conversa: o que o leme lembra do 215, com os selos.
    await ask(page, 'o que você lembra sobre o 215?', 3)
    await expect(page.locator('.text.md').last()).toContainText('mergeado ✓')
    await page.getByTestId('lembrou').last().click()
    await expect(dialog.getByTestId('fato-4')).toBeVisible()

    // Com um cartão em edição, outro «lembrou N» não troca a lista: o que se escreveu fica, e a tela diz por quê.
    await dialog.locator('summary', { hasText: 'Frentes' }).click()
    const front = dialog.getByTestId('frente-pedidos')
    await front.locator('summary').click()
    await front.getByRole('button', { name: 'Editar o cartão' }).click()
    const text = front.getByRole('textbox', { name: 'Cartão de Pedidos duplicados' })
    await text.fill('A minha versão.')
    await page.getByTestId('lembrou').first().click()
    await expect(dialog.locator('.presa')).toContainText('Salve ou cancele a edição antes de sair')
    await expect(text).toHaveValue('A minha versão.')
  } finally {
    await close()
    await removeDir(demo)
  }
})
