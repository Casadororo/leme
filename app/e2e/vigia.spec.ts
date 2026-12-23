// O vigia do GitHub só mostra o que pede ação do operador: a porta «Pull requests» da barra, com a conta, que abre a
// lista. O núcleo do demo (`LEME_DEMO_PRS`) roda o vigia de verdade com um gh de mentira, em duas passadas: a primeira só
// grava o estado, a segunda vê dois CIs vermelhos e um review pedido (ou 30, com `LEME_DEMO_PRS=muitos`). Com
// `LEME_DEMO_PRS=zera`, uma terceira passada, que o teste pede criando `data/vigia-zera`, acha tudo resolvido.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'

test('os PRs parados por causa do operador: a porta com a conta, a lista, e some quando zera', async () => {
  const demo = demoDir()
  const app = await launch({ demo, env: { LEME_DEMO_PRS: 'zera' } })
  try {
    const { page } = app
    const door = page.getByTestId('porta-prs')
    await expect(door).toHaveText('Pull requests3')
    // O que o vigia viu não vira linha na conversa, nem a pilha de avisos de antes.
    await expect(page.locator('.column .event')).toHaveCount(0)
    await expect(page.getByTestId('painel-prs')).toHaveCount(0)
    // A lista abre por cima da conversa, sem tirar nada do lugar.
    const box = await page.getByLabel('mensagem', { exact: true }).boundingBox()
    await door.click()
    const list = page.getByTestId('painel-prs')
    await expect(list.locator('.pr')).toHaveCount(3)
    const stuck = list.getByTestId('prs-travada')
    await expect(stuck.locator('h3')).toHaveText('Travados 2')
    await expect(stuck.locator('.pr > a')).toHaveText(['loja#31', 'loja#33'])
    await expect(stuck.locator('.pr > span')).toHaveText(['Dedup da importação em lote', 'Prazo de entrega por CEP'])
    await expect(stuck.locator('.pr > em')).toHaveText(['CI vermelho', 'CI vermelho'])
    await expect(stuck.locator('.pr > em').first()).toHaveAttribute('title', 'CI vermelho: ver o que quebrou')
    const reviews = list.getByTestId('prs-review')
    await expect(reviews.locator('.pr > a')).toHaveText(['loja#40'])
    await expect(reviews.locator('.pr > span')).toHaveText(['Frete grátis por região'])
    await expect(reviews.locator('.pr > em')).toHaveText(['esperando o seu review'])
    await expect(stuck.locator('a').first()).toHaveAttribute('href', 'https://github.com/acme/loja/pull/31')
    await expect(stuck.locator('a').first()).toHaveAttribute('title', 'acme/loja#31')
    expect(await page.getByLabel('mensagem', { exact: true }).boundingBox()).toEqual(box)
    await list.getByRole('button', { name: 'Fechar' }).click()
    await expect(list).toHaveCount(0)

    // Recarregar a tela não traz pilha nenhuma: continua a porta só.
    await page.reload()
    await expect(door).toHaveText('Pull requests3')
    await expect(page.locator('.column .event')).toHaveCount(0)

    // Resolvidos, a porta some.
    fs.writeFileSync(path.join(demo, 'data', 'vigia-zera'), '')
    await expect(door).toHaveCount(0)
  } finally {
    await app.close()
    await removeDir(demo)
  }
})

test('reabrir o leme não empilha os avisos antigos do vigia', async () => {
  const demo = demoDir()
  let app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
  try {
    await expect(app.page.getByTestId('porta-prs')).toHaveText('Pull requests3')
    await app.close()
    // A conversa gravada tem as linhas do vigia de antes desta versão: nenhuma volta.
    fs.appendFileSync(
      path.join(demo, 'data', 'tela.jsonl'),
      JSON.stringify({ t: 'event', id: 900, at: 1, ws: null, kind: 'github', reference: 'acme/loja#9', line: '10:38 · 1 review pedido', open: null, task: null, detail: [] }) + '\n' +
        JSON.stringify({ t: 'event', id: 901, at: 2, ws: null, kind: 'merge', reference: 'https://github.com/acme/loja/pull/9', line: '11:08 · merge https://github.com/acme/loja/pull/9', open: null, task: null, detail: [] }) + '\n',
    )
    app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
    await expect(app.page.getByTestId('porta-prs')).toHaveText('Pull requests3')
    await expect(app.page.locator('.column .event')).toHaveCount(0)
  } finally {
    await app.close()
    await removeDir(demo)
  }
})

test('2 PRs suas e 30 reviews: a porta conta todos, e a lista separa os dois', async () => {
  const app = await launch({ env: { LEME_DEMO_PRS: 'muitos' } })
  try {
    const { page } = app
    await expect(page.getByTestId('porta-prs')).toHaveText('Pull requests32')
    await page.getByTestId('porta-prs').click()
    // Os PRs dele primeiro, com o motivo, e depois os reviews, o pedido mais novo primeiro.
    const list = page.getByTestId('painel-prs')
    await expect(list.locator('h3')).toHaveText(['Travados 2', 'Reviews pedidos 30'])
    await expect(list.getByTestId('prs-travada').locator('.pr > em')).toHaveText(['CI vermelho', 'CI vermelho'])
    const first = list.getByTestId('prs-review').locator('.pr').first()
    await expect(first).toHaveText('loja#100Ajuste 1 das entregasesperando o seu review')
    // Trinta cabem rolando dentro do painel, sem ele passar da janela.
    const box = (await list.boundingBox())!
    expect(box.y + box.height).toBeLessThanOrEqual(await page.evaluate(() => innerHeight))
    await list.locator('.pr').last().scrollIntoViewIfNeeded()
    await expect(list.locator('.pr').last()).toBeInViewport()
  } finally {
    await app.close()
  }
})
