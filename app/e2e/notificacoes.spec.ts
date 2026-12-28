// A notificação do sistema: com a janela fora de foco, a pergunta de um trabalho, o cartão que espera o
// Enter e a tarefa que terminou pedem uma notificação; seguidas, elas se juntam, e o clique leva ao que
// aconteceu. Em foco nada sai (fica o som), e nunca pela conversa que volta. Nenhuma sai de verdade: no
// demo, o processo principal anota cada pedido em notificacoes.txt, e o teste espia ali.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, is, killCore, launch, removeDir, row } from './app'

type Notice = { group: string; title: string; body: string; to: { k: string; id: string } }

/** O que a tela pediu ao processo principal, na ordem. */
function notices(demo: string): Notice[] {
  const f = path.join(demo, 'notificacoes.txt')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []
}

/** As que o processo principal recolheu, pelo título. */
function gone(demo: string): string[] {
  const f = path.join(demo, 'notificacoes-recolhidas.txt')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8').trim().split('\n') : []
}

/** A janela sai de foco (true) ou volta a ele (false). Sem tela, ela nasce em foco e só o processo
 * principal a tira dele: a página finge o que o sistema faria. */
async function away(page: Page, on: boolean) {
  await page.evaluate((on) => {
    document.hasFocus = () => !on
    window.dispatchEvent(new Event(on ? 'blur' : 'focus'))
  }, on)
}

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

const QUESTION = 'Confiro também as pastas ocultas (.git e .claude) ou só as visíveis?'
const COUNTED = 'Contou 3 itens na raiz da loja (README.md, src/ e docs/), sem mudar nada.'

test('fora de foco, a pergunta, o cartão e a tarefa que terminou notificam; seguidas se juntam; o clique leva ao que aconteceu', async () => {
  test.setTimeout(120_000)
  const demo = demoDir()
  const { page, click, close } = await launch({ demo })
  try {
    await away(page, true)
    // Um trabalho perguntou algo.
    await say(page, 'começa um trabalho na loja para conferir a raiz')
    await expect.poll(() => notices(demo).length, { timeout: 20_000 }).toBe(1)
    const [ask] = notices(demo)
    expect(ask).toMatchObject({ group: 'precisa', title: 'Precisa de você · conferir a raiz', body: QUESTION, to: { k: 'question' } })
    expect(ask.to.id).toMatch(/^trabalho:/)

    // Um cartão espera o Enter: junta-se à pergunta numa só, e o clique continua levando à primeira.
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    await expect.poll(() => notices(demo).length, { timeout: 20_000 }).toBe(2)
    const card = (await page.locator('[data-testid^="proposta-"]').getByTestId('texto-do-cartao').locator('p').first().innerText()).trim()
    expect(notices(demo)[1]).toEqual({ group: 'precisa', title: '2 precisam de você', body: `conferir a raiz · ${card}`, to: ask.to })

    // O clique, com a ficha da tarefa aberta: leva à pergunta na principal, que segue ao lado dela.
    await page.locator('[data-testid^="pergunta-"]').getByRole('button', { name: 'Abrir' }).click()
    await expect(page.getByTestId('ficha')).toBeVisible()
    await page.locator('main .talk').evaluate((el) => el.scrollTo(0, 0))
    click()
    const question = page.locator('[data-testid^="pergunta-"]')
    await expect(question).toBeInViewport()
    // A conversa principal voltou sem a lista das frentes: o `/frente` foi uma vez só.
    await page.waitForTimeout(500)
    await expect(page.locator('.nota.text')).toHaveCount(0)

    // De volta à janela: a que estava à vista some do sistema (a primeira saiu quando a segunda a
    // substituiu), e em foco nada sai, nem a tarefa que termina.
    expect(gone(demo)).toEqual([ask.title])
    await away(page, false)
    await expect.poll(() => gone(demo)).toEqual([ask.title, '2 precisam de você'])
    await question.getByRole('button', { name: 'Só as visíveis' }).click()
    await is(row(page, 'trabalho'), 'pronto', 30_000)
    await page.waitForTimeout(500)
    expect(notices(demo)).toHaveLength(2)

    // Fora de novo, a próxima começa do zero: uma tarefa (a pesquisa) terminou.
    await away(page, true)
    await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
    await expect.poll(() => notices(demo).length, { timeout: 30_000 }).toBe(3)
    const done = notices(demo)[2]
    expect(done).toMatchObject({ group: 'terminou', title: 'Pronto · Por que a importação em lote duplica pedido e o webhook não?', to: { k: 'task' } })
    expect(done.to.id).toMatch(/^pesquisa:/)
    // As respostas do leme não notificam: só os três casos.
    expect(notices(demo).map((n) => n.group)).toEqual(['precisa', 'precisa', 'terminou'])
    // O clique leva ao bloco da pesquisa.
    await page.locator('main .talk').evaluate((el) => el.scrollTo(0, 0))
    click()
    await expect(page.locator(`[data-testid="bloco-${done.to.id}"]`)).toBeInViewport()
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('nunca pela conversa que volta ao recarregar ou quando o núcleo sobe de novo; as configurações ligam cada caso', async () => {
  test.setTimeout(120_000)
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    // Em foco (o padrão), nada sai: fica o som.
    await say(page, 'começa um trabalho na loja para conferir a raiz')
    await expect(page.locator('[data-testid^="pergunta-"]')).toBeVisible({ timeout: 20_000 })
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    await expect(page.locator('[data-testid^="proposta-"]')).toBeVisible()
    await page.waitForTimeout(500)
    expect(notices(demo)).toHaveLength(0)

    // Fora de foco desde o carregamento, recarregar traz a pergunta e o cartão de volta: nenhuma.
    await page.addInitScript(() => {
      document.hasFocus = () => false
    })
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('[data-testid^="pergunta-"]')).toBeVisible()
    await expect(page.locator('[data-testid^="proposta-"]')).toBeVisible()
    // O núcleo cai e sobe de novo: a conversa inteira volta, nenhuma.
    killCore(demo)
    await expect(page.getByTestId('link')).toHaveText('religando')
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('[data-testid^="proposta-"]')).toBeVisible()
    await page.waitForTimeout(800)
    expect(notices(demo)).toHaveLength(0)

    // As configurações: os quatro casos e «só com a janela fora de foco» ligados de começo.
    await page.getByRole('button', { name: 'Configurações', exact: true }).click()
    await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Notificações', exact: true }).click()
    for (const name of ['Um trabalho pergunta algo', 'Um cartão espera o seu Enter', 'Uma tarefa terminou', 'A agenda chama você', 'Só com a janela fora de foco']) {
      await expect(dialog.getByRole('switch', { name })).toBeChecked()
    }
    await dialog.getByRole('switch', { name: 'Um cartão espera o seu Enter' }).uncheck()
    await dialog.getByRole('switch', { name: 'Só com a janela fora de foco' }).uncheck()
    await page.keyboard.press('Escape')
    const toml = path.join(demo, 'config', 'app.toml')
    await expect.poll(() => (fs.existsSync(toml) ? fs.readFileSync(toml, 'utf8') : '')).toMatch(/\[notifications\]\nquestion = true\ncard = false\ntask = true\nagenda = true\nunfocused_only = false/)

    // Em foco, com «só fora de foco» desligada: a tarefa que terminou notifica; o cartão, desligado, não.
    await page.evaluate(() => {
      document.hasFocus = () => true
    })
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    await expect(page.locator('[data-testid^="proposta-"]')).toHaveCount(2)
    // O trabalho de antes terminou nesta conversa, e o resultado dele é texto de fora: este vira cartão.
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    const card = page.locator('[data-testid^="proposta-"]').nth(2)
    await card.getByRole('button', { name: /^Subir/ }).click()
    await expect.poll(() => notices(demo).length, { timeout: 20_000 }).toBe(1)
    expect(notices(demo)[0]).toMatchObject({ group: 'terminou', title: 'Pronto · contar os arquivos', body: COUNTED })
  } finally {
    await close()
    await removeDir(demo)
  }
})
