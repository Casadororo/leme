// O vigia do GitHub só mostra o que pede ação do operador: na conversa, uma linha que muda no lugar
// («2 PRs suas travadas · 1 review pedido · ver»), e no painel a seção «Esperam você». O núcleo do demo
// (`LEME_DEMO_PRS`) roda o vigia de verdade com um gh de mentira, em duas passadas: a primeira só grava
// o estado, a segunda vê dois CIs vermelhos e um review pedido (ou 30, com `LEME_DEMO_PRS=muitos`). Com `LEME_DEMO_PRS=zera`, uma terceira passada,
// que o teste pede criando `data/vigia-zera`, acha tudo resolvido.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch } from './app'

test('os PRs parados por causa do operador: uma linha que abre a lista, o painel, e some quando zera', async () => {
  const demo = demoDir()
  const app = await launch({ demo, env: { LEME_DEMO_PRS: 'zera' } })
  try {
    const { page } = app
    const linha = page.getByTestId('esperam')
    await expect(linha.locator('.ev-line')).toHaveText('2 PRs suas travadas · 1 review pedido')
    // O que o vigia viu não vira linha na conversa, nem a pilha de avisos de antes.
    await expect(page.getByTestId('aviso-github')).toHaveCount(0)
    await expect(page.locator('.column .event')).toHaveCount(0)
    // A linha não é uma mensagem: fica fora da conversa que rola, e a lista abre por cima dela.
    await expect(page.locator('.column').getByTestId('esperam')).toHaveCount(0)
    await expect(page.getByTestId('esperam-lista')).toHaveCount(0)
    const caixa = await page.getByLabel('mensagem').boundingBox()
    await linha.getByRole('button', { name: 'ver' }).click()
    const lista = page.getByTestId('esperam-lista')
    await expect(lista.locator('li')).toHaveCount(3)
    await expect(lista.locator('li .w-title')).toHaveText(['Dedup da importação em lote', 'Prazo de entrega por CEP', 'Frete grátis por região'])
    await expect(lista.locator('li .w-what')).toHaveText([
      'CI vermelho: ver o que quebrou · acme/loja#31',
      'CI vermelho: ver o que quebrou · acme/loja#33',
      'esperando o seu review · acme/loja#40',
    ])
    await expect(lista.locator('li a').first()).toHaveAttribute('href', 'https://github.com/acme/loja/pull/31')
    expect(await page.getByLabel('mensagem').boundingBox()).toEqual(caixa)
    await linha.getByRole('button', { name: 'fechar' }).click()
    await expect(lista).toHaveCount(0)

    // O painel: os mesmos, e só eles.
    const painel = page.getByTestId('grupo-esperam')
    await expect(painel.locator('h4')).toHaveText(/^Esperam você\s*3$/)
    await expect(painel.locator('li:not(.w-asked)')).toHaveCount(2)
    await expect(painel.getByTestId('esperam-reviews')).toHaveText('1 review pedido' + 'ver')

    // Recarregar a tela não traz pilha nenhuma: continua a linha só.
    await page.reload()
    await expect(page.getByTestId('esperam').locator('.ev-line')).toHaveText('2 PRs suas travadas · 1 review pedido')
    await expect(page.locator('.column .event')).toHaveCount(0)

    // Resolvidos, a linha e a seção somem.
    fs.writeFileSync(path.join(demo, 'data', 'vigia-zera'), '')
    await expect(page.getByTestId('esperam')).toHaveCount(0)
    await expect(page.getByTestId('grupo-esperam')).toHaveCount(0)
  } finally {
    await app.close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('reabrir o leme não empilha os avisos antigos do vigia', async () => {
  const demo = demoDir()
  let app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
  try {
    await expect(app.page.getByTestId('esperam').locator('.ev-line')).toHaveText('2 PRs suas travadas · 1 review pedido')
    await app.close()
    // A conversa gravada tem as linhas do vigia de antes desta versão: nenhuma volta.
    fs.appendFileSync(
      path.join(demo, 'data', 'tela.jsonl'),
      JSON.stringify({ t: 'event', id: 900, at: 1, ws: null, kind: 'github', reference: 'acme/loja#9', line: '10:38 · 1 review pedido', open: null, task: null, detail: [] }) + '\n' +
        JSON.stringify({ t: 'event', id: 901, at: 2, ws: null, kind: 'merge', reference: 'https://github.com/acme/loja/pull/9', line: '11:08 · merge https://github.com/acme/loja/pull/9', open: null, task: null, detail: [] }) + '\n',
    )
    app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
    await expect(app.page.getByTestId('esperam').locator('.ev-line')).toHaveText('2 PRs suas travadas · 1 review pedido')
    await expect(app.page.locator('.column .event')).toHaveCount(0)
  } finally {
    await app.close()
    fs.rmSync(demo, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 })
  }
})

test('2 PRs suas e 30 reviews: a linha separa os dois, e o painel guarda os reviews numa linha só', async () => {
  const app = await launch({ env: { LEME_DEMO_PRS: 'muitos' } })
  try {
    const { page } = app
    const linha = page.getByTestId('esperam')
    await expect(linha.locator('.ev-line')).toHaveText('2 PRs suas travadas · 30 reviews pedidos')
    // A lista: os PRs dela primeiro, com o motivo, e depois os reviews, o pedido mais novo primeiro.
    await linha.getByRole('button', { name: 'ver' }).click()
    const lista = page.getByTestId('esperam-lista')
    await expect(lista.locator('li')).toHaveCount(32)
    await expect(lista.locator('li .w-what').nth(0)).toHaveText('CI vermelho: ver o que quebrou · acme/loja#31')
    await expect(lista.locator('li .w-what').nth(1)).toHaveText('CI vermelho: ver o que quebrou · acme/loja#33')
    await expect(lista.locator('li .w-what').nth(2)).toHaveText('esperando o seu review · acme/loja#100')
    await expect(lista.locator('li .w-title').nth(2)).toHaveText('Ajuste 1 das entregas')

    // O painel: os 2 PRs dela e uma linha com os 30 reviews, que abre ao clicar.
    const painel = page.getByTestId('grupo-esperam')
    await expect(painel.locator('li:not(.w-asked)')).toHaveCount(2)
    await expect(painel.getByTestId('esperam-reviews')).toHaveText('30 reviews pedidos' + 'ver')
    await painel.getByTestId('esperam-reviews').getByRole('button', { name: 'ver' }).click()
    await expect(painel.locator('li')).toHaveCount(2 + 1 + 30)
  } finally {
    await app.close()
  }
})
