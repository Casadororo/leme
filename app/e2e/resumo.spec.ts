// O resumo do dia: na primeira abertura depois de o leme ficar fechado desde ontem, uma linha no topo
// da conversa diz o que mudou nos PRs desde a última sessão e abre o detalhe com um clique. O núcleo
// do demo (`LEME_DEMO_RESUMO`) roda o vigia de verdade com um gh de mentira: a passada anterior foi
// ontem às 19:07, e desde então dois PRs ficaram vermelhos, um pediu review e dois entraram.
import { expect, test } from '@playwright/test'
import { layout, type Event, type Item } from '../src/chat'
import { launch } from './app'

test('o resumo fica sozinho na linha dele, sem se juntar aos avisos seguintes', () => {
  const ev = (id: number, kind: string): Item => ({ k: 'event', e: { t: 'event', id, at: 0, ws: null, kind, reference: '', line: '', open: null, link: null, task: null, detail: [], items: [], since: null } as Event })
  const rows = layout([ev(1, 'resumo'), ev(2, 'merge'), ev(3, 'github')])
  expect(rows.map((r) => (r.k === 'events' ? r.es.map((e) => e.kind) : r.k))).toEqual([['resumo'], ['merge', 'github']])
})

test('a aprovação e o merge do PR de um trabalho ficam na conversa, cada um na linha dele', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_PRS: 'entrou' } })
  try {
    const line = (text: string) => page.locator('.column .event', { hasText: text })
    await expect(line('ana aprovou acme/loja#61')).toBeVisible({ timeout: 20_000 })
    await expect(line('ana aprovou, e acme/loja#62 entrou')).toBeVisible()
  } finally {
    await close()
  }
})

test('na abertura do dia, uma linha diz o que mudou desde ontem e abre o detalhe', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_RESUMO: '1' } })
  try {
    const resumo = page.getByTestId('aviso-resumo')
    const line = resumo.locator('.ev-line')
    await expect(line).toHaveText('Desde ontem às 19:07: 2 PRs com CI vermelho · 1 review pedido · 2 PRs mergeados')
    // A linha inteira do núcleo, com a hora, fica no `title`.
    await expect(line).toHaveAttribute('title', /^\d\d:\d\d · desde ontem às 19:07: 2 PRs com CI vermelho · 1 review pedido · 2 PRs mergeados$/)
    // Os avisos que ele cobre (o dos PRs abertos e os dois merges) não aparecem de novo.
    await expect(page.locator('.column .event')).toHaveCount(1)
    await resumo.getByRole('button', { name: 'ver' }).click()
    await expect(resumo.locator('.evlist li')).toHaveText([
      'acme/loja#31 «Dedup da importação em lote» · CI vermelho',
      'acme/loja#33 «Prazo de entrega por CEP» · CI vermelho',
      'acme/loja#40 «Frete grátis por região» · review pedido',
      'acme/loja#28 «Tira a rota antiga de cupons» · mergeado',
      'acme/loja#29 «Log do lote por pedido» · mergeado',
    ])
    // O /hoje continua.
    const box = page.getByLabel('mensagem')
    await box.fill('/hoje')
    await box.press('Enter')
    await expect(page.locator('.nota', { hasText: /^\s*eventos: .*resumo 1/ })).toHaveCount(1)
  } finally {
    await close()
  }
})
