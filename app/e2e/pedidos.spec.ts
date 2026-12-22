// O pedido que espera uma resposta do operador fica à vista, e o contador do topo leva até ele, também depois
// de fechar e abrir.
import { expect, test, type Page } from '@playwright/test'
import { demoDir, launch, removeDir } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('o pedido que espera uma resposta: a marca, o clique que leva até ela, fechar e reabrir, «já resolvi»', async () => {
  const demo = demoDir()
  try {
    let app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await say(page, 'olha esse print, o total está cortado')
      const mark = page.locator('[data-testid^="pedido-"]')
      // A pergunta está na resposta, logo abaixo: a marca não a repete.
      await expect(mark).toHaveText('precisa de vocêjá resolvi')
      await expect(page.getByTestId('espera')).toHaveText('1 precisa de você')
      // Um cartão também espera: o contador soma os dois, e cada clique leva ao seguinte.
      await say(page, 'responde no fio do time que voltou por outro motivo')
      await expect(page.getByTestId('espera')).toHaveText('2 precisam de você')
      for (let n = 3; n < 6; n++) {
        await say(page, 'a tabela_pedidos voltou a duplicar?')
        await expect(page.locator('.done')).toHaveCount(n)
      }
      await page.locator('.talk').evaluate((el) => (el.scrollTop = el.scrollHeight))
      await expect(mark).not.toBeInViewport()
      await page.getByTestId('espera').click()
      await expect(mark).toBeInViewport()
      await page.getByTestId('espera').click()
      await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeInViewport()
    } finally {
      await app.close()
    }

    app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await expect(page.getByTestId('espera')).toHaveText('2 precisam de você')
      // Limpa a conversa: a mensagem que espera continua à vista, com o que falta.
      await say(page, '/clear')
      const mark = page.locator('[data-testid^="pedido-"]')
      await expect(mark).toHaveCount(1)
      await expect(page.locator('.mine')).toHaveText(['olha esse print, o total está cortado'])
      await expect(mark).toContainText('precisa de você: O total sai cortado porque a coluna da tela de pedidos tem largura fixa. Corrijo na acme/loja?')
      await mark.getByRole('button', { name: 'já resolvi' }).click()
      await expect(mark).toHaveCount(0)
      await expect(page.getByTestId('espera')).toHaveText('1 precisa de você')
    } finally {
      await app.close()
    }
  } finally {
    await removeDir(demo)
  }
})
