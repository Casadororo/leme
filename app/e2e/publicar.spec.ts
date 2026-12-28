// «Publicar a versão» (`release.rs`): o cartão com as notas, o Enter que cria a tag no GitHub de mentira e a linha que
// anda até a versão estar pronta ou dizer por que não saiu.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, github, launch, removeDir, row, say } from './app'

test('o cartão troca o número, o Enter cria a versão e a linha anda até ficar pronta', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LEME: '1' } })
  try {
    await say(page, 'publica a versão nova')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header')).toContainText('Publicar a versão', { timeout: 15_000 })
    await expect(card.locator('header')).toContainText('0.8.0')
    await expect(card.getByTestId('texto-do-cartao')).toContainText('O que já acabou passa a recolher.')
    await card.getByRole('button', { name: /^Trocar o número/ }).click()
    await card.getByRole('group', { name: 'versão' }).getByRole('button', { name: '0.7.1' }).click()
    await expect(card.locator('header')).toContainText('0.7.1')
    await card.getByRole('button', { name: /^Publicar/ }).click()
    const going = row(page, 'versao')
    await expect(going.locator('b')).toHaveText('Versão 0.7.1')
    await expect(going).toContainText('gerando os pacotes')
    const sent = fs.readFileSync(path.join(demo, 'data', 'run', 'github', 'pedidos.txt'), 'utf8')
    expect(sent).toContain('tag=v0.7.1')
    github(demo, 'releases/tags/v0.7.1', { assets: [{ name: 'leme-0.7.1.AppImage' }, { name: 'latest-linux.yml' }, { name: 'latest.yml' }] })
    await expect(page.getByTestId('lateral')).toContainText('Versão 0.7.1', { timeout: 15_000 })
    await expect(page.locator('main')).toContainText('A versão 0.7.1 está pronta', { timeout: 15_000 })
  } finally {
    await close()
    removeDir(demo)
  }
})
