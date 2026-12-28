// «Melhorar o leme» (`improve.rs`): a reclamação sobre o próprio leme vira um cartão com a frase do que muda e a foto
// que o operador mandou, e só o Enter dele começa.
import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, picture, reads, removeDir, row, say } from './app'

test('a reclamação vira o cartão com a foto e o que vai junto; só o Enter começa, e ele aparece na barra', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_LEME: '1' } })
  try {
    await picture(page, 'paste')
    await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(1)
    await say(page, 'isso aqui poderia recolher')
    const card = page.getByTestId('proposta-1')
    await expect(card.locator('header')).toContainText('Melhorar o leme')
    await expect(card.getByTestId('texto-do-cartao')).toHaveText('A lista do que já acabou passa a recolher com um clique.')
    await expect(card.getByTestId('miniatura').locator('img')).toHaveAttribute('src', /^data:image\/png;base64,/)
    // Nada começou, nem com outra mensagem dele.
    await expect(row(page, 'trabalho')).toHaveCount(0)
    // O que vai junto fica à mão de quem quer conferir.
    await card.getByTestId('ver-tudo').click()
    await card.getByText('o que vai junto').click()
    await expect(card.locator('.ids')).toContainText('Operador: isso aqui poderia recolher [1 foto]')
    await card.getByTestId('ver-tudo').click()
    await reads(page)
    await page.getByLabel('mensagem').press('Enter')
    const job = row(page, 'trabalho')
    await expect(job.locator('b')).toHaveText('recolher o que já acabou')
    await expect(card).toContainText('Começou')
    await expect(card).toContainText('recolher o que já acabou')
    await expect(card.getByRole('button', { name: /Enter/ })).toHaveCount(0)
    // O briefing leva até o merge, a cena e a foto por caminho; a trava está armada.
    const dir = path.join(demo, 'data')
    const names = fs.readdirSync(path.join(dir, 'agentes'))
    const brief = fs.readFileSync(path.join(dir, 'agentes', names.find((n) => n.endsWith('.md') && !n.endsWith('.cena.md'))!), 'utf8')
    for (const part of ['faça o merge', '.cena.md', path.join(dir, 'imagens')]) expect(brief).toContain(part)
    expect(brief).not.toContain('poderia recolher')
    expect(fs.readdirSync(path.join(dir, 'tarefas')).some((n) => n.endsWith('.sigilo.json'))).toBe(true)
  } finally {
    await close()
    await removeDir(demo)
  }
})
