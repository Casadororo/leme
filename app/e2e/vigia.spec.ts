// O vigia do GitHub só mostra o que pede ação do operador: na conversa, uma linha que muda no lugar
// («3 PRs esperam você · ver»), e no painel a seção «Esperam você». O núcleo do demo (`LEME_DEMO_PRS`)
// roda o vigia de verdade com um gh de mentira, em duas passadas: a primeira só grava o estado, a
// segunda vê dois CIs vermelhos e um review pedido. Com `LEME_DEMO_PRS=zera`, uma terceira passada,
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
    await expect(linha.locator('.ev-line')).toHaveText('3 PRs esperam você')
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
    await expect(painel.locator('li')).toHaveCount(3)

    // Recarregar a tela não traz pilha nenhuma: continua a linha só.
    await page.reload()
    await expect(page.getByTestId('esperam').locator('.ev-line')).toHaveText('3 PRs esperam você')
    await expect(page.locator('.column .event')).toHaveCount(0)

    // Resolvidos, a linha e a seção somem.
    fs.writeFileSync(path.join(demo, 'data', 'vigia-zera'), '')
    await expect(page.getByTestId('esperam')).toHaveCount(0)
    await expect(page.getByTestId('grupo-esperam')).toHaveCount(0)
  } finally {
    await app.close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})

test('reabrir o leme não empilha os avisos antigos do vigia', async () => {
  const demo = demoDir()
  let app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
  try {
    await expect(app.page.getByTestId('esperam').locator('.ev-line')).toHaveText('3 PRs esperam você')
    await app.close()
    // A conversa gravada tem as linhas do vigia de antes desta versão: nenhuma volta.
    fs.appendFileSync(
      path.join(demo, 'data', 'tela.jsonl'),
      JSON.stringify({ t: 'event', id: 900, at: 1, ws: null, kind: 'github', reference: 'acme/loja#9', line: '10:38 · 1 review pedido', open: null, task: null, detail: [] }) + '\n' +
        JSON.stringify({ t: 'event', id: 901, at: 2, ws: null, kind: 'merge', reference: 'https://github.com/acme/loja/pull/9', line: '11:08 · merge https://github.com/acme/loja/pull/9', open: null, task: null, detail: [] }) + '\n',
    )
    app = await launch({ demo, env: { LEME_DEMO_PRS: '1' } })
    await expect(app.page.getByTestId('esperam').locator('.ev-line')).toHaveText('3 PRs esperam você')
    await expect(app.page.locator('.column .event')).toHaveCount(0)
  } finally {
    await app.close()
    fs.rmSync(demo, { recursive: true, force: true })
  }
})
