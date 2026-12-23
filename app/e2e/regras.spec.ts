// Configurações › Regras: as padrão com o texto inteiro, a troca que o núcleo grava e que volta ao
// reabrir, o que ele recusa, e a mesma lista quando a mudança vem da conversa.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

async function rules(page: Page) {
  const dialog = page.getByTestId('configuracoes')
  if (!(await dialog.isVisible())) {
    await page.getByRole('button', { name: 'Configurações', exact: true }).click()
    await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
  }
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
      await expect(view.getByText('padrão', { exact: true })).toHaveCount(7)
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

      // Desligar e ligar não apaga o texto dele; apagar o texto todo também só desliga.
      const clean = view.getByRole('switch', { name: 'O leme limpa o que abriu' })
      const text = view.getByLabel('Texto de O leme limpa o que abriu')
      await text.fill('Deixe a cópia até eu pedir.')
      await text.press('Enter')
      await expect(view.getByTestId('regra-limpeza').getByText('sua', { exact: true })).toBeVisible()
      await clean.click()
      await expect(view.getByTestId('regra-limpeza')).toContainText('Desligada. Deixe a cópia até eu pedir.')
      await clean.click()
      await expect(text).toHaveValue('Deixe a cópia até eu pedir.')
      await text.fill('')
      await text.press('Enter')
      await expect(view.getByTestId('regra-limpeza')).toContainText('Desligada. Deixe a cópia até eu pedir.')
      await view.getByTestId('regra-limpeza').getByRole('button', { name: 'Voltar ao padrão' }).click()
      await expect(mine).toHaveCount(0)
      expect(saved(demo)).not.toContain('limpeza')

      // O que o núcleo recusa (um caractere que não aparece) não fica no campo como se valesse.
      const pr = view.getByLabel('Texto de Um trabalho por PR')
      const whole = await pr.inputValue()
      await pr.fill('Dois\u200b por PR.')
      await pr.press('Enter')
      await expect(pr).toHaveValue(whole)
      expect(saved(demo)).not.toContain('por PR')

      // A regra só dele, e tirá-la. Recusada, ela continua escrita no campo.
      await view.getByRole('button', { name: 'Acrescentar uma regra' }).click()
      await view.getByLabel('Regra nova').fill('O PR\u200b diz como testar.')
      await view.getByLabel('Regra nova').press('Enter')
      await expect(page.getByText('caractere que não aparece na tela')).toHaveCount(2)
      await expect(view.getByLabel('Regra nova')).toHaveValue('O PR\u200b diz como testar.')
      await view.getByLabel('Regra nova').fill('O PR diz como testar.')
      await view.getByLabel('Regra nova').press('Enter')
      await expect(view.getByLabel('Regra sua')).toHaveValue('O PR diz como testar.')
      await expect(view.getByLabel('Regra nova')).toHaveCount(0)
      await view.getByRole('button', { name: 'Tirar esta regra' }).click()
      await expect(view.getByLabel('Regra sua')).toHaveCount(0)

      // Pela conversa: só muda com o Enter no cartão, e a tela mostra a mesma mudança.
      await page.keyboard.press('Escape')
      const box = page.getByLabel('mensagem')
      await box.fill('a partir de agora usa opus para isso')
      await box.press('Enter')
      await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
      const card = page.getByTestId('proposta-1')
      await expect(card).toContainText('Implementar: Opus, esforço alto')
      expect(saved(demo)).not.toContain('opus')
      await expect(card.getByRole('button', { name: 'Editar' })).toHaveCount(0)
      await card.getByRole('button', { name: 'Mudar' }).click()
      await expect.poll(() => saved(demo)).toContain('modelo = "opus"')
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
