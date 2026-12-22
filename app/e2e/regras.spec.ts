// Configurações › Regras: as padrão com o texto inteiro, a troca que o núcleo grava e que volta ao
// reabrir, o que ele recusa, e a mesma lista quando a mudança vem da conversa.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

async function rules(page: Page) {
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  if (!(await dialog.isVisible())) await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
  await dialog.getByRole('navigation').getByRole('button', { name: 'Regras' }).click()
  return dialog
}

const saved = (demo: string) => {
  const f = path.join(demo, 'config', 'regras.toml')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
}

test('as regras de trabalho: ver, mudar, desligar, voltar ao padrão, e mudar pela conversa', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const page = first.page
      const view = await rules(page)
      const mine = view.getByText('sua', { exact: true })
      await expect(view.getByText('padrão', { exact: true })).toHaveCount(8)
      await expect(mine).toHaveCount(0)

      // O texto inteiro à vista, sem rolar dentro do campo.
      const copy = view.getByLabel('Texto de Cada trabalho na sua cópia')
      const standard = await copy.inputValue()
      expect(await copy.evaluate((t) => t.scrollHeight <= t.clientHeight)).toBe(true)

      // Mudar o texto: vale quando se sai do campo, diz que é sua e o que o leme deixa de fazer sozinho.
      await copy.fill('Trabalhe direto na pasta, sem cópia.')
      await copy.press('Enter')
      await expect(view.getByTestId('regra-copia').getByText('sua', { exact: true })).toBeVisible()
      await expect(view.getByText('No padrão, o leme cuida disto sozinho. Com a sua mudança, não.')).toBeVisible()
      expect(saved(demo)).toContain('copia = "Trabalhe direto na pasta, sem cópia."')
      await view.getByTestId('regra-copia').getByRole('button', { name: 'Voltar ao padrão' }).click()
      await expect(copy).toHaveValue(standard)
      await expect(mine).toHaveCount(0)
      expect(saved(demo)).not.toContain('copia')

      // Desligar e ligar; a regra só dele, e tirá-la.
      const clean = view.getByRole('switch', { name: 'O leme limpa o que abriu' })
      await clean.click()
      await expect(view.getByText('Desligada.')).toBeVisible()
      await clean.click()
      await expect(view.getByText('Desligada.')).toHaveCount(0)
      await view.getByRole('button', { name: 'Acrescentar uma regra' }).click()
      await view.getByLabel('Regra nova').fill('O PR diz como testar.')
      await view.getByLabel('Regra nova').press('Enter')
      await expect(view.getByLabel('Regra sua')).toHaveValue('O PR diz como testar.')
      await view.getByRole('button', { name: 'Tirar esta regra' }).click()
      await expect(view.getByLabel('Regra sua')).toHaveCount(0)

      // Pela conversa: a tela mostra a mesma mudança.
      await page.keyboard.press('Escape')
      const box = page.getByLabel('mensagem')
      await box.fill('a partir de agora usa opus para isso')
      await box.press('Enter')
      await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
      const again = await rules(page)
      await expect(again.getByLabel('Modelo de Implementar')).toHaveValue('opus')
      await expect(again.getByTestId('regra-implementar').getByText('sua', { exact: true })).toBeVisible()
      await again.getByLabel('Esforço de Implementar').selectOption('xhigh')
      await expect.poll(() => saved(demo)).toContain('esforco = "xhigh"')
    } finally {
      await first.close()
    }
    // Reaberto, continua como ficou.
    const second = await launch({ demo })
    try {
      const view = await rules(second.page)
      await expect(view.getByLabel('Modelo de Implementar')).toHaveValue('opus')
      await expect(view.getByLabel('Esforço de Implementar')).toHaveValue('xhigh')
    } finally {
      await second.close()
    }
  } finally {
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})
