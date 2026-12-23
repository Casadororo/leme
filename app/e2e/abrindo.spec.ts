// O leme abrindo: o núcleo pode levar para responder (disco lento, banco grande). Até lá a tela diz «abrindo», e o
// que o operador envia aparece na conversa e é atendido; «ligado» só com a resposta do núcleo.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, killCore, launch, reads, removeDir } from './app'

/** O rodapé de cada resposta que terminou, na conversa. */
const answers = (page: Page) => page.locator('.column').getByTestId('rodape')

test('abrindo: a mensagem enviada antes de o núcleo responder aparece e é atendida, o «ligado» já vem com as configurações, e o `layout` gravado não dá aviso', async () => {
  const demo = demoDir()
  fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
  // `layout` é de uma versão antiga: o leme sobe normal com ele, sem aviso.
  fs.writeFileSync(path.join(demo, 'config', 'app.toml'), 'layout = "doca"\ntheme = "escuro"\n')
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ABRIR: '8' }, until: 'abrindo' })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar?')
    // Do envio à resposta, nenhum quadro sem a mensagem.
    await page.evaluate(() => {
      const w = window as unknown as { gap: boolean }
      let seen = false
      w.gap = false
      new MutationObserver(() => {
        const here = Array.from(document.querySelectorAll('.mine')).some((e) => e.textContent?.includes('voltou a duplicar'))
        if (seen && !here) w.gap = true
        seen ||= here
      }).observe(document.body, { childList: true, subtree: true })
    })
    await box.press('Enter')
    const mine = page.locator('.mine')
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'], { timeout: 2000 })
    // Apareceu com o núcleo ainda sem responder.
    await expect(page.getByTestId('link')).toHaveText('abrindo')
    await expect(page.getByTestId('link')).toHaveText('ligado', { timeout: 30_000 })
    // O «ligado» já traz as configurações: 1 s é o efeito da tela, e não o que o núcleo levou.
    await expect.poll(() => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches), { timeout: 1000 }).toBe(true)
    await expect(answers(page)).toHaveCount(1, { timeout: 30_000 })
    await expect(page.locator('.column')).not.toContainText(/layout|app\.toml/)
    // Uma vez só: a que o núcleo devolveu tomou o lugar da que esperava.
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'])
    await expect(page.locator('.mine.held')).toHaveCount(0)
    expect(await page.evaluate(() => (window as unknown as { gap: boolean }).gap)).toBe(false)
  } finally {
    await close()
  }
})

test('abrindo: o comando com imagem que o núcleo recusa sai da espera com o aviso dele', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_LENTO_ABRIR: '5' }, until: 'abrindo' })
  try {
    const box = page.getByLabel('mensagem')
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')
    await page.locator('input[type=file]').setInputFiles({ name: 'a.png', mimeType: 'image/png', buffer: png })
    await expect(page.locator('.composer img')).toHaveCount(1)
    await box.fill('/agenda')
    await box.press('Enter')
    await expect(page.locator('.mine.held')).toHaveCount(1)
    await expect(page.getByText('só uma mensagem ou o /fundo levam imagem')).toBeVisible({ timeout: 30_000 })
    await expect(page.locator('.mine.held')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('abrindo: a mensagem que esperava um núcleo que morreu antes de a atender vai ao seguinte, uma vez só', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ABRIR: '4' }, until: 'abrindo' })
  try {
    const mine = page.locator('.mine')
    await page.getByLabel('mensagem').fill('a tabela_pedidos voltou a duplicar?')
    await page.getByLabel('mensagem').press('Enter')
    await expect(page.locator('.mine.held')).toHaveCount(1)
    killCore(demo)
    await expect(page.getByTestId('link')).toHaveText('religando')
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'])
    await expect(answers(page)).toHaveCount(1, { timeout: 30_000 })
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'])
    await expect(page.locator('.mine.held')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o núcleo caiu: a mensagem espera por ele e vai uma vez só; a tecla de um cartão não decide', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ABRIR: '3' } })
  try {
    const link = page.getByTestId('link')
    const box = page.getByLabel('mensagem')
    const mine = page.locator('.mine')
    await box.fill('responde no fio do time que voltou por outro motivo')
    await box.press('Enter')
    await expect(answers(page)).toHaveCount(1, { timeout: 30_000 })
    await reads(page)
    killCore(demo)
    await expect(link).toHaveText('religando')
    await box.press('x')
    await box.press('Enter')
    await expect(box).toHaveValue('x')
    const strip = page.getByText('Religando. O que você escrever fica guardado.')
    await expect(strip).toBeVisible()
    await box.fill('e o webhook?')
    await box.press('Enter')
    await expect(box).toHaveValue('')
    await expect(page.locator('.mine.held')).toHaveText(['e o webhook?'])
    await expect(link).toHaveText('ligado', { timeout: 30_000 })
    await expect(strip).toBeHidden()
    await expect(answers(page)).toHaveCount(2, { timeout: 30_000 })
    await expect(mine).toHaveText(['responde no fio do time que voltou por outro motivo', 'e o webhook?'])
    await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    // Cai de novo com ela já respondida: nada volta à fila.
    killCore(demo)
    await expect(link).toHaveText('religando')
    await expect(link).toHaveText('ligado', { timeout: 30_000 })
    await page.waitForTimeout(1500)
    await expect(answers(page)).toHaveCount(2)
    await expect(mine).toHaveCount(2)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o núcleo caiu com a ficha de um trabalho aberta: ela reabre, e o texto da caixa dela vai a ele', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo })
  try {
    const link = page.getByTestId('link')
    const main = page.getByLabel('mensagem', { exact: true })
    await main.fill('começa um trabalho na loja para conferir a raiz')
    await main.press('Enter')
    const ask = page.locator('.column [data-testid^="pergunta-"]')
    await expect(ask).toHaveCount(1, { timeout: 20_000 })
    await ask.getByRole('button', { name: 'Abrir' }).click()
    const sheet = page.getByTestId('ficha')
    await expect(sheet).toBeVisible()
    const box = sheet.getByLabel(/^perguntar sobre /)
    await expect(box).toBeEnabled()
    killCore(demo)
    await expect(link).toHaveText('religando')
    await box.fill('Só as visíveis.')
    await box.press('Enter')
    await expect(box).toHaveValue('Só as visíveis.')
    await expect(link).toHaveText('ligado', { timeout: 30_000 })
    // A ficha continua aberta, com o que se escrevia.
    await expect(sheet.locator('header h2')).toHaveText('conferir a raiz')
    await expect(box).toHaveValue('Só as visíveis.')
    // Assim que a caixa volta a enviar, a mensagem já é do trabalho.
    await box.press('Enter')
    await expect(sheet.locator('.mine').last()).toHaveText('Só as visíveis.')
    await expect(sheet.locator('header p')).toHaveText(/, pronto$/, { timeout: 30_000 })
    // E não da conversa: nela, só o pedido que o começou.
    await expect(page.locator('main .column > .minha:not(.respondida) .balao')).toHaveText(['começa um trabalho na loja para conferir a raiz'])
  } finally {
    await close()
    await removeDir(demo)
  }
})
