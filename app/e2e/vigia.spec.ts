// O vigia do GitHub: o que mudou nos PRs abertos chega numa linha agrupada da conversa, que abre o
// detalhe com um clique. O núcleo do demo (`LEME_DEMO_PRS`) roda o vigia de verdade com um gh de
// mentira, em duas passadas: a primeira só grava o estado, a segunda vê o que mudou.
import { expect, test } from '@playwright/test'
import { launch } from './app'

test('o que mudou nos PRs vira uma linha só, que abre o detalhe', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_PRS: '1' } })
  try {
    const aviso = page.getByTestId('aviso-github')
    await expect(aviso.locator('.ev-line')).toHaveText(/^\d\d:\d\d · 2 PRs com CI vermelho · 1 review pedido$/)
    await expect(page.getByTestId('aviso-github')).toHaveCount(1)
    await expect(aviso.locator('.evlist')).toHaveCount(0)
    await aviso.getByRole('button', { name: 'ver' }).click()
    await expect(aviso.locator('.evlist li')).toHaveText([
      'acme/loja#31 «Dedup da importação em lote» · CI vermelho',
      'acme/loja#33 «Prazo de entrega por CEP» · CI vermelho',
      'acme/loja#40 «Frete grátis por região» · review pedido',
    ])
    await aviso.getByRole('button', { name: 'fechar' }).click()
    await expect(aviso.locator('.evlist')).toHaveCount(0)
  } finally {
    await close()
  }
})
