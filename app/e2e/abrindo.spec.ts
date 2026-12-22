// O leme abrindo: o núcleo pode levar para responder (disco lento, banco grande). Até lá a tela diz «abrindo», e o
// que o operador envia aparece na conversa e é atendido; «ligado» só com a resposta do núcleo.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, killCore, launch } from './app'

test('abrindo: a mensagem enviada antes de o núcleo responder aparece e é atendida, e o «ligado» já vem com as configurações', async () => {
  const demo = demoDir()
  fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'config', 'app.toml'), 'layout = "doca"\n')
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ABRIR: '8' }, until: 'abrindo' })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar?')
    await box.press('Enter')
    const mine = page.locator('.mine')
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'], { timeout: 2000 })
    // Apareceu com o núcleo ainda sem responder.
    await expect(page.getByTestId('link')).toHaveText('abrindo')
    await expect(page.getByTestId('link')).toHaveText('ligado', { timeout: 30_000 })
    // O «ligado» já traz as configurações: 1 s é o efeito da tela, e não o que o núcleo levou.
    await expect(page.locator('html')).toHaveAttribute('data-layout', 'doca', { timeout: 1000 })
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    // Uma vez só: a que o núcleo devolveu tomou o lugar da que esperava.
    await expect(mine).toHaveText(['a tabela_pedidos voltou a duplicar?'])
    await expect(page.locator('.mine.held')).toHaveCount(0)
  } finally {
    await close()
  }
})

test('o núcleo caiu: o Enter não envia, o texto fica na caixa e vai quando ele volta', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LENTO_ABRIR: '3' } })
  try {
    const link = page.getByTestId('link')
    const box = page.getByLabel('mensagem')
    killCore(demo)
    await expect(link).toHaveText('religando')
    await box.fill('e o webhook?')
    await box.press('Enter')
    await expect(box).toHaveValue('e o webhook?')
    await expect(page.locator('.keys')).toHaveText('reabrindo, envie em instantes')
    await expect(page.locator('.mine')).toHaveCount(0)
    await expect(link).toHaveText('ligado', { timeout: 30_000 })
    await expect(page.locator('.keys')).toContainText('Enter envia')
    await box.press('Enter')
    await expect(box).toHaveValue('')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.locator('.mine')).toHaveCount(1)
  } finally {
    await close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})
