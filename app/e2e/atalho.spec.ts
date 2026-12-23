// O atalho do sistema que traz o leme para a frente. Nenhum teste registra um atalho de verdade na
// área de trabalho: no demo, o pedido se anota em <demo>/atalho.txt (`main.cjs`), e o caminho do
// Wayland roda de verdade, com a segunda instância (`leme-app --mostrar`).
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { again, demoDir, launch, openRow, removeDir, row, say } from './app'

const asked = (demo: string) => {
  const f = path.join(demo, 'atalho.txt')
  return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
}

const win32 = process.platform === 'win32'

/** O botão da lateral, o painel curto, «Todas as configurações» e a seção Atalho. */
async function openShortcut(page: Page) {
  await page.getByRole('button', { name: 'Configurações', exact: true }).click()
  await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  await dialog.getByRole('navigation').getByRole('button', { name: 'Atalho', exact: true }).click()
  return dialog
}

test('no X11 e no Windows, o leme pede Ctrl+Alt+Espaço ao sistema, e as configurações mostram as teclas', async () => {
  const demo = demoDir()
  try {
    const { page, close } = await launch({ demo, env: { XDG_SESSION_TYPE: 'x11' } })
    try {
      expect(asked(demo)).toBe('Control+Alt+Space\n')
      const dialog = await openShortcut(page)
      await expect(dialog.getByTestId('atalho').locator('kbd')).toHaveText(['Ctrl', 'Alt', 'Espaço'])
      await expect(dialog.getByText(/^Traz a janela do leme para a frente, de qualquer programa/)).toBeVisible()
      await expect(dialog.getByTestId('atalho-como')).toHaveCount(0)
    } finally {
      await close()
    }
  } finally {
    await removeDir(demo)
  }
})

test('a segunda instância (--mostrar) acorda o leme aberto com o cursor na caixa, e no Wayland a configuração diz como ligar a tecla', async () => {
  const demo = demoDir()
  const env: Record<string, string> = win32 ? {} : { XDG_SESSION_TYPE: 'wayland' }
  try {
    const { page, close } = await launch({ demo, env })
    try {
      const box = page.getByLabel('mensagem')
      await box.fill('o lote entra')
      const dialog = await openShortcut(page)
      if (win32) {
        expect(asked(demo)).toBe('Control+Alt+Space\n')
        await expect(dialog.getByTestId('atalho').locator('kbd')).toHaveText(['Ctrl', 'Alt', 'Espaço'])
        await expect(dialog.getByTestId('atalho-como')).toHaveCount(0)
      } else {
        expect(asked(demo)).toBe('')
        await expect(dialog.getByTestId('atalho')).toHaveText('pelo sistema')
        await expect(dialog.getByTestId('atalho-como')).toHaveText(
          'No Wayland o sistema não deixa o leme ouvir o teclado: ligue a tecla que quiser a leme-app --mostrar nas configurações do sistema, em Teclado › Atalhos personalizados.',
        )
      }
      await expect(box).not.toBeFocused()

      // A segunda instância acorda esta e sai, sem núcleo nem janela: as configurações fecham, o cursor
      // vai à caixa, e o que se escrevia continua lá.
      const t0 = Date.now()
      expect(await again(demo, env)).toBe(0)
      console.log(`${win32 ? 'leme.exe' : 'leme-app'} --mostrar acordou o leme aberto e saiu em ${Date.now() - t0} ms`)
      await expect(dialog).toBeHidden()
      await expect(box).toBeFocused()
      await expect(box).toHaveValue('o lote entra')
      await box.press('End')
      await page.keyboard.type(' amanhã?')
      await expect(box).toHaveValue('o lote entra amanhã?')
      expect(page.context().pages().filter((p) => !p.url().startsWith('devtools'))).toHaveLength(1)

      // Quem escrevia a uma tarefa quando abriu as configurações também cai na caixa do leme, e não na dela.
      await say(page, '/fundo por que a importação em lote duplica?')
      await openRow(row(page, 'pesquisa'))
      const side = page.getByLabel(/^perguntar sobre /)
      await side.fill('e o prazo')
      await openShortcut(page)
      expect(await again(demo, env)).toBe(0)
      await expect(dialog).toBeHidden()
      await page.keyboard.type('oi')
      await expect(box).toHaveValue('oi')
      await expect(side).toHaveValue('e o prazo')
    } finally {
      await close()
    }
  } finally {
    await removeDir(demo)
  }
})
