import { expect, test, type Page } from '@playwright/test'
import { launch } from './app'

async function say(page: Page, text: string) {
  const box = page.getByLabel('mensagem')
  await box.fill(text)
  await box.press('Enter')
}

test('dizer ao trabalho que roda: pela conversa principal e pela da tarefa, na fila até a pausa, editável, e lida', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, 'começa um trabalho nas settings')
    // O trabalho do demo roda um teste demorado do passo 2 ao 3 (de 1,5 s a 14 s): não há pausa nesse meio.
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.now')).toHaveText('mudando o backend das settings e rodando os testes.', { timeout: 25_000 })

    // Pela conversa principal: o leme deixa as palavras do operador na fila do trabalho.
    await say(page, 'diz ao trabalho das settings: só o backend')
    await expect(page.locator('.text').last()).toHaveText('Deixei para o trabalho das settings: vai na próxima pausa dele.')
    await expect(block.getByTestId('dito')).toHaveText('você disse «só o backend»· vai na próxima pausa')

    // Pelo «abrir» do bloco vivo: a conversa do trabalho, com a caixa «dizer ao trabalho».
    await block.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.locator('.state-pill')).toHaveText('rodando')
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Dizer ao trabalho · vai na próxima pausa')
    await expect(page.getByRole('button', { name: 'A fundo' })).toHaveCount(0)
    const queue = page.getByTestId('dizer-fila')
    await expect(queue.locator('.t-text')).toHaveText(['só o backend'])
    await say(page, 'a tela fica para outro PR')
    await expect(page.locator('.note').last()).toHaveText('vai na próxima pausa de «settings: backend e tela»')
    await say(page, 'e roda o lint também')
    await expect(queue.locator('.t-text')).toHaveText(['só o backend', 'a tela fica para outro PR', 'e roda o lint também'])
    await expect(queue.locator('.t-state').first()).toHaveText('vai na próxima pausa')

    // Na fila, edita-se e tira-se.
    await page.getByTestId('dito-2').getByRole('button', { name: 'editar' }).click()
    const edit = page.getByLabel('editar a mensagem')
    await edit.fill('a tela de configurações fica para outro PR')
    await edit.press('Enter')
    await page.getByTestId('dito-3').getByRole('button', { name: 'tirar' }).click()
    await expect(queue.locator('.t-text')).toHaveText(['só o backend', 'a tela de configurações fica para outro PR'])
    await expect
      .poll(() => page.locator('.note').allInnerTexts())
      .toEqual(expect.arrayContaining(['mensagem trocada: vai na próxima pausa', 'mensagem tirada: ela não vai']))

    // Na pausa (o teste voltou), as duas vão juntas: saem da fila e ficam lidas; o trabalho segue com elas.
    await expect(queue).toHaveCount(0, { timeout: 30_000 })
    await expect(opened.getByTestId('dito')).toHaveText('você disse «a tela de configurações fica para outro PR»· lida· +1')
    await expect(opened.locator('.o-now')).toHaveText(/^(seguindo com a sua mensagem|Anotado: só o backend\. Sigo só com o backend das settings; a tela de configurações fica para outro PR\.)$/)
    await opened.getByRole('button', { name: '← conversa principal' }).click()
    await expect(block.getByTestId('dito')).toHaveText('você disse «a tela de configurações fica para outro PR»· lida· +1')
    await expect(block.locator('.verb')).toHaveText('Pronto', { timeout: 30_000 })

    // Nada na tela fala do programa por baixo nem mostra o id dele.
    const body = await page.locator('body').innerText()
    expect(body).not.toMatch(/d0c0|sessão|Claude Code|claude stop|--resume|background|worktree|agente/i)
  } finally {
    await close()
  }
})

test('dizer à pesquisa que roda: a mensagem entra depois da leitura de agora e fica lida', async () => {
  const { page, close } = await launch()
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await say(page, '/fundo por que a importação em lote duplica?')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    await block.getByRole('button', { name: 'abrir a conversa da pesquisa' }).click()
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Dizer à pesquisa · vai na próxima pausa')
    await say(page, 'olha só o backend')
    const opened = page.getByTestId('tarefa-aberta')
    await expect(opened.getByTestId('dito')).toHaveText('você disse «olha só o backend»· lida', { timeout: 15_000 })
    await expect(opened.locator('.state-pill')).toHaveText('pronto', { timeout: 20_000 })
    // Acabada, a conversa volta a ser a do resultado.
    await expect(page.getByLabel('mensagem')).toHaveAttribute('placeholder', 'Mensagem para o leme')
  } finally {
    await close()
  }
})
