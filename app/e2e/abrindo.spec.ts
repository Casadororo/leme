// O leme abrindo: o núcleo pode levar para responder (disco lento, banco grande). Até lá a tela diz «abrindo», e o
// que o operador envia aparece na conversa e é atendido; «ligado» só com a resposta do núcleo.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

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
