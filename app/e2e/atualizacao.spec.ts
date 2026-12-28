// A janelinha de atualização contra o dublê do demo (`update.cjs`): cada passo dela, a chave «Atualizar sozinho» e o que
// o atualizador foi pedido a fazer. Nada vai à rede.
import { expect, test, type Page } from '@playwright/test'
import { EventEmitter } from 'node:events'
import fs from 'node:fs'
import { createRequire } from 'node:module'
import path from 'node:path'
import { demoDir, launch, removeDir, row, say } from './app'
import { double } from './atualizador'

const NOTES =
  '<h2>O que mudou para quem usa</h2>\n<ul>\n<li><strong>Uma janelinha</strong> de atualização</li>\n</ul>\n' +
  '<img src="http://exemplo.invalid/x.png" onerror="window.__ativo=1"><script>window.__ativo=1</script>'

const dialog = (page: Page) => page.getByTestId('janela-atualizacao')
const badge = (page: Page) => page.getByTestId('versao-nova')
const primary = (page: Page) => dialog(page).locator('button.primary')
const auto = (page: Page) => dialog(page).getByRole('switch', { name: 'Atualizar sozinho' })

/** Configurações › Sobre. */
async function about(page: Page) {
  await page.getByRole('button', { name: 'Configurações' }).click()
  await page.getByRole('button', { name: 'Todas as configurações' }).click()
  const all = page.getByRole('dialog', { name: 'Configurações' })
  await all.getByRole('button', { name: 'Sobre' }).click()
  return all
}

test('a atualização: cada passo na janelinha, e com a chave desligada nada baixa nem instala sem o clique', async () => {
  test.setTimeout(120_000)
  const demo = demoDir()
  const { emit, calls, count } = double(demo)
  try {
    const first = await launch({ demo })
    const { page } = first
    try {
      // Abre e procura sozinho, com a chave ligada. Nenhuma versão nova: nada na barra, e a janelinha não se abre.
      await expect.poll(calls).toContain('procurar true true')
      await expect(badge(page)).toHaveCount(0)
      await expect(dialog(page)).toHaveCount(0)
      const settings = await about(page)
      await expect(settings.getByTestId('atualizacao')).toHaveText('procurando…')
      emit('update-not-available')
      await expect(settings.getByTestId('atualizacao')).toHaveText(/^em dia · procurou às \d\d:\d\d$/)
      await settings.getByTestId('abrir-atualizacao').click()
      await expect(dialog(page).getByTestId('passo')).toHaveText('O leme está em dia.')
      await expect(dialog(page).getByTestId('versoes')).toHaveText(/^Instalada: leme \d+\.\d+\.\d+ · última procura às \d\d:\d\d$/)
      await expect(auto(page)).toBeChecked()

      // O erro é uma frase em português, sem nada do que o atualizador escreveu.
      await primary(page).filter({ hasText: 'Procurar agora' }).click()
      await expect.poll(() => count('procurar')).toBe(2)
      emit('error', { message: 'net::ERR_INTERNET_DISCONNECTED token ghp_segredo' })
      await expect(dialog(page).getByTestId('passo')).toHaveText('Sem conexão com o GitHub. Confira a internet.')
      await expect(page.locator('body')).not.toContainText('ghp_segredo')
      await primary(page).filter({ hasText: 'Tentar de novo' }).click()
      await expect.poll(() => count('procurar')).toBe(3)

      // A versão que ainda não tem o arquivo deste sistema (o Windows entra depois do Linux) não é erro.
      emit('error', { code: 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND', message: 'Cannot find latest.yml: HttpError 404' })
      await expect(dialog(page).getByTestId('passo')).toHaveText('O leme está em dia.')
      await primary(page).filter({ hasText: 'Procurar agora' }).click()
      await expect.poll(() => count('procurar')).toBe(4)

      // Desligada, a versão achada só se avisa: as duas chaves do atualizador ficam desligadas.
      await auto(page).uncheck()
      await expect.poll(calls).toContain('chaves false false')
      emit('update-available', { version: '9.9.9', releaseNotes: NOTES })
      await expect(primary(page)).toHaveText('Baixar a 9.9.9')
      await expect(badge(page)).toHaveText('Versão 9.9.9 disponível')
      // As notas são texto: o título e a lista aparecem, e nenhuma tag de fora chega à página.
      const notes = dialog(page).getByTestId('notas')
      await expect(notes.locator('h2')).toHaveText('O que mudou para quem usa')
      await expect(notes.locator('li')).toHaveText('Uma janelinha de atualização')
      await expect(notes.locator('img, script')).toHaveCount(0)
      expect(await page.evaluate(() => (window as { __ativo?: number }).__ativo)).toBeUndefined()
      expect(count('baixar')).toBe(0)

      // Dois cliques baixam uma vez, e o andamento não volta atrás.
      await primary(page).dblclick()
      await expect.poll(() => count('baixar')).toBe(1)
      const bar = dialog(page).getByRole('progressbar')
      emit('download-progress', { percent: 40.6 })
      await expect(bar).toHaveAttribute('aria-valuenow', '40')
      emit('download-progress', { percent: 12 })
      emit('update-available', { version: '9.9.9' }) // a procura de fundo no meio do download
      emit('update-not-available')
      await expect(dialog(page)).toHaveAttribute('data-step', 'baixando')
      await expect(bar).toHaveAttribute('aria-valuenow', '40')
      await expect(primary(page)).toHaveCount(0)

      // Baixada com a chave desligada: só o clique instala. A procura de fundo não a tira da tela.
      emit('update-downloaded', { version: '9.9.9', releaseNotes: NOTES })
      await expect(primary(page)).toHaveText('Reiniciar e atualizar')
      await expect(dialog(page).getByTestId('passo')).toHaveText(/só entra quando você clicar/)
      await expect(badge(page)).toHaveText('Versão 9.9.9 pronta')
      emit('update-available', { version: '9.9.9' })
      emit('error', { message: 'ETIMEDOUT' })
      await expect(dialog(page)).toHaveAttribute('data-step', 'pronta')
      expect(count('instalar')).toBe(0)
      // Ligar vale na hora: o pedido de novo arma a instalação ao fechar; desligar a desarma.
      await auto(page).check()
      await expect.poll(calls).toContain('baixar true true')
      // O dublê olha as chaves a cada 50 ms: desligar antes de ele anotar as ligadas não deixa registro nenhum.
      await expect.poll(() => calls().at(-1)).toBe('chaves true true')
      await expect(dialog(page).getByTestId('passo')).toHaveText(/entra quando você fechar o leme/)
      await auto(page).uncheck()
      await expect.poll(() => calls().at(-1)).toBe('chaves false false')

      // Pelo teclado: Esc fecha só a janelinha, e o Enter no botão da barra a reabre.
      await page.keyboard.press('Escape')
      await expect(dialog(page)).toHaveCount(0)
      await expect(settings).toBeVisible()
      await page.keyboard.press('Escape')
      await expect(settings).toHaveCount(0)
      // Com um trabalho no ar, ela diz o que acontece com ele antes do clique.
      await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
      await expect(row(page, 'trabalho')).toHaveCount(1)
      await badge(page).focus()
      await page.keyboard.press('Enter')
      await expect(dialog(page).getByTestId('em-andamento')).toContainText('Os trabalhos nos repositórios continuam rodando.')

      // Reiniciar pede uma vez; o que falha aparece, com como tentar de novo.
      await primary(page).dblclick()
      await expect.poll(() => count('instalar')).toBe(1)
      await expect(primary(page)).toBeDisabled()
      emit('error', { message: 'Command pkexec exited with code 126' })
      await expect(dialog(page).getByTestId('passo')).toHaveText('Não deu para instalar a versão nova.')
      await primary(page).filter({ hasText: 'Tentar de novo' }).click()
      emit('update-downloaded', { version: '9.9.9' })
      await expect(primary(page)).toHaveText('Reiniciar e atualizar')
      expect(count('instalar')).toBe(1)
    } finally {
      await first.close()
    }

    // Reaberto, a primeira procura já vai com a chave como ficou.
    emit()
    fs.rmSync(path.join(demo, 'atualizador.txt'))
    const again = await launch({ demo })
    try {
      await expect.poll(calls).toContain('procurar false false')
      // Ligada de novo com a versão só achada, baixa na hora.
      emit('update-available', { version: '9.9.9' })
      await badge(again.page).click()
      await expect(primary(again.page)).toHaveText('Baixar a 9.9.9')
      await auto(again.page).check()
      await expect.poll(() => count('baixar')).toBe(1)
      await expect(dialog(again.page)).toHaveAttribute('data-step', 'baixando')
    } finally {
      await again.close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('o clique no meio de uma procura de fundo que falha não vira erro do download', async () => {
  const updates = createRequire(import.meta.url)('../update.cjs')
  const engine = Object.assign(new EventEmitter(), { checkForUpdates: async (): Promise<unknown> => undefined, downloadUpdate: async () => {} })
  let state: { step?: string } = {}
  const nothing = () => {}
  const app = updates({ engine, auto: false, tell: (s: typeof state) => (state = s), prepare: async () => {}, ready: nothing, beforeInstall: nothing, installFailed: nothing })
  engine.emit('update-available', { version: '0.9.0' })
  let fail = nothing
  engine.checkForUpdates = () =>
    new Promise((_, reject) => {
      fail = () => {
        engine.emit('error', new Error('net::ERR_FAILED'))
        reject(new Error('net::ERR_FAILED'))
      }
    })
  const checking = app.check()
  await expect.poll(() => fail !== nothing).toBe(true)
  const clicked = app.download()
  fail()
  await Promise.all([checking, clicked])
  expect(state.step).toBe('baixando')
})
