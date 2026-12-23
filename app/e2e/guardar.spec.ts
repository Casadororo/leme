// Guardar na memória: o operador manda guardar o que o leme leu, o cérebro do demo chama a ferramenta
// de verdade (`leme mcp`), e a conversa mostra a linha «guardei na memória» depois da resposta, com o
// passo contado no pensamento. Na conversa reaberta, a linha continua lá. O «desfazer» marca o fato
// como «não vale mais», como a tela de memória, e risca a linha.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'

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
      const said = 'A consulta de pedidos da loja lê a tabela_pedidos sem UNION e sem HAVING, com um nome de aba por consulta.'
      await expect(kept.locator('span')).toHaveText(`Guardei na memória: ${said}`, { timeout: 30_000 })
      await expect(kept.getByRole('button', { name: 'Desfazer' })).toBeVisible()
      await expect(page.getByTestId('rodape')).toContainText('guardou 1 fato')
      // A linha vem depois da resposta e do pensamento.
      const order = await page.locator('.column .text, .column [data-testid="rodape"], .column [data-testid="guardado"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-testid') ?? 'texto'))
      expect(order).toContain('rodape')
      expect(order.at(-1)).toBe('guardado')
      // Desfazer: o núcleo grava a marca do fato no log, e a linha fica riscada, sem o botão.
      await kept.getByRole('button', { name: 'Desfazer' }).click()
      await expect(kept.locator('s')).toHaveText(said)
      await expect(kept).toHaveText(`Desfeito: ${said}`)
      await expect(kept.getByRole('button')).toHaveCount(0)
      const log = path.join(demo, 'data', 'log')
      await expect
        .poll(() =>
          fs
            .readdirSync(log)
            .flatMap((f) => fs.readFileSync(path.join(log, f), 'utf8').trim().split('\n'))
            .map((l) => JSON.parse(l))
            .filter((v) => v.t === 'invalid'),
        )
        .toEqual([expect.objectContaining({ kind: 'fato', back: false })])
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
    await removeDir(demo)
  }
})
