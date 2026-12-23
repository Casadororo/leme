// O pedido que espera uma resposta do operador fica à vista, e a linha dele na barra leva até ele, também depois
// de fechar e abrir.
import { expect, test } from '@playwright/test'
import { demoDir, launch, removeDir, say } from './app'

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
      await expect(page.getByTestId('aviso-contador')).toHaveText('1 precisa de você')
      // Um cartão também espera: a conta soma os dois, e cada um tem a linha dele na barra.
      await say(page, 'responde no fio do time que voltou por outro motivo')
      await expect(page.getByTestId('aviso-contador')).toHaveText('2 precisam de você')
      for (let n = 3; n < 6; n++) {
        await say(page, 'a tabela_pedidos voltou a duplicar?')
        await expect(page.getByTestId('rodape')).toHaveCount(n)
      }
      await page.locator('.meio .talk').evaluate((el) => (el.scrollTop = el.scrollHeight))
      await expect(mark).not.toBeInViewport()
      const waits = page.getByTestId('grupo-precisa').locator('.espera')
      await expect(waits.locator('b')).toHaveText(['Enviar no Slack', 'olha esse print, o total está cortado'])
      await waits.last().locator('.cobre').click()
      await expect(mark).toBeInViewport()
      await waits.first().locator('.cobre').click()
      await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeInViewport()
    } finally {
      await app.close()
    }

    app = await launch({ demo })
    try {
      const { page } = app
      await expect(page.getByTestId('link')).toHaveText('ligado')
      await expect(page.getByTestId('aviso-contador')).toHaveText('2 precisam de você')
      // Limpa a conversa: a mensagem que espera continua à vista, com o que falta.
      await say(page, '/clear')
      const mark = page.locator('[data-testid^="pedido-"]')
      await expect(mark).toHaveCount(1)
      await expect(page.locator('.mine')).toHaveText(['olha esse print, o total está cortado'])
      await expect(mark).toContainText('precisa de você: O total sai cortado porque a coluna da tela de pedidos tem largura fixa. Corrijo na acme/loja?')
      await mark.getByRole('button', { name: 'já resolvi' }).click()
      await expect(mark).toHaveCount(0)
      await expect(page.getByTestId('aviso-contador')).toHaveText('1 precisa de você')
    } finally {
      await app.close()
    }
  } finally {
    await removeDir(demo)
  }
})
