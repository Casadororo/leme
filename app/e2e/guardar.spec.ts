// Guardar na memória: o operador manda guardar o que o leme leu, o cérebro do demo chama a ferramenta
// de verdade (`leme mcp`), e a conversa mostra a linha «guardei na memória» depois da resposta, com o
// passo contado no pensamento. Na conversa reaberta, a linha continua lá.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { demoDir, launch } from './app'

test('o que o operador manda guardar vira a linha «guardei na memória», depois da resposta', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const page = first.page
      const box = page.getByLabel('mensagem')
      await box.fill('lê as regras da loja e guarda na memória o essencial da consulta de pedidos')
      await box.press('Enter')
      const kept = page.getByTestId('guardado')
      await expect(kept).toHaveText(
        'guardei na memória: A consulta de pedidos da loja lê a tabela_pedidos sem UNION e sem HAVING, com um nome de aba por consulta.',
        { timeout: 30_000 },
      )
      await expect(page.locator('.done .think-head, .done summary')).toHaveText(/guardou 1 fato/)
      // A linha vem depois da resposta e do pensamento.
      const order = await page.locator('.column .text, .column .done, .column [data-testid="guardado"]').evaluateAll((els) => els.map((e) => e.className || 'guardado'))
      expect(order.at(-1)).toBe('note kept')
    } finally {
      await first.close()
    }
    const again = await launch({ demo })
    try {
      await expect(again.page.getByTestId('guardado')).toHaveCount(1)
    } finally {
      await again.close()
    }
  } finally {
    fs.rmSync(demo, { recursive: true, force: true })
  }
})
