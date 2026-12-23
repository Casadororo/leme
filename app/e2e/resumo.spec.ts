// O resumo do dia: na primeira abertura depois de o leme ficar fechado desde ontem, um cartão no topo
// da conversa diz o que espera o operador, o que saiu desde a última sessão e o que vem hoje. O núcleo
// do demo (`LEME_DEMO_RESUMO`) roda o vigia de verdade com um gh de mentira: a passada anterior foi
// ontem às 19:07, e desde então dois PRs ficaram vermelhos, um pediu review e dois entraram.
import { expect, test } from '@playwright/test'
import { layout, type Event, type Item } from '../src/chat'
import { launch, say } from './app'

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

test('na abertura do dia, o cartão diz o que espera você, o que saiu e o que vem hoje', async () => {
  // Ao meio-dia do núcleo, para o lembrete de daqui a uma hora cair hoje a qualquer hora em que o teste rode.
  const { page, close } = await launch({ env: { LEME_DEMO_RESUMO: '1', LEME_DEMO_FUSO: String(12 - new Date().getUTCHours()) } })
  try {
    const day = page.getByTestId('dia')
    await expect(day.getByRole('heading', { level: 2 })).toHaveText('Desde ontem às 19:07')
    const lines = (name: string) => day.locator('div', { has: page.getByRole('heading', { name, exact: true }) }).getByRole('listitem')
    // Os PRs parados por causa do operador, com o que fazer e o link; os que entraram, pelo título.
    await expect(lines('Espera você')).toHaveText([/^acme\/loja#31CI vermelho/, /^acme\/loja#33CI vermelho/, /^acme\/loja#40/])
    await expect(lines('Espera você').getByRole('link').first()).toHaveAttribute('href', 'https://github.com/acme/loja/pull/31')
    await expect(lines('Saiu')).toHaveText([/^Tira a rota antiga de cuponsacme\/loja#28 entrou às \d\d:\d\d$/, /^Log do lote por pedidoacme\/loja#29 entrou às \d\d:\d\d$/])
    await expect(day.getByRole('heading', { name: 'Vem hoje' })).toHaveCount(0)
    // Os avisos que ele cobre (o dos PRs abertos e os dois merges) não aparecem de novo.
    await expect(page.locator('.column .event')).toHaveCount(0)
    // O que a tela fica sabendo depois entra nele: um lembrete para hoje, e o cartão que espera a decisão, que sai decidido.
    await say(page, 'me lembra de conferir a versão no ar daqui a uma hora')
    await expect(lines('Vem hoje')).toHaveText([/^conferir a versão no arhoje às \d\d:\d\d$/])
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    const card = page.locator('[data-testid^="proposta-"]')
    await expect(card).toBeVisible()
    await expect(lines('Espera você').first()).toHaveText('Criar cardacme-loja')
    await day.getByRole('button', { name: 'Criar card' }).click()
    await expect(card).toBeInViewport()
    await card.getByRole('button', { name: 'Recusar' }).click()
    await expect(lines('Espera você')).toHaveCount(3)
    // O /hoje continua.
    await say(page, '/hoje')
    await expect(page.locator('.nota', { hasText: /^\s*eventos: .*resumo 1/ })).toHaveCount(1)
  } finally {
    await close()
  }
})
