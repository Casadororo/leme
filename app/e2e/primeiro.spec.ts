// O primeiro uso: as pastas de trabalho que o núcleo achou, «Escolher outra», que abre a escolha de pasta do sistema (no
// demo, uma pronta), e «Começar», que grava as marcadas e sobe o núcleo de novo, já com elas.
import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import type { In } from '../src/protocol/In'
import { corePid, demoDir, killCore, launch, removeDir, say } from './app'

test('escolher as pastas e começar: o núcleo volta com as marcadas, e a conversa segue', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_PRIMEIRO: '1' } })
  try {
    const first = page.getByTestId('primeiro-uso')
    const start = first.getByRole('button', { name: /^Começar/ })
    const folder = (name: string) => first.getByRole('checkbox', { name })
    await expect(first.getByRole('listitem')).toHaveText([/fretesmexida hoje$/, /lojamexida hoje$/, /etiquetasparada há 8 meses$/])
    await expect(first).toContainText('sem abrir nenhum arquivo')
    await expect(page.locator('.divisa')).toBeHidden()
    // O caminho que a página manda não vale: quem escolhe é a janela do sistema.
    await page.evaluate((i) => (window as unknown as { leme: { send(i: In): void } }).leme.send(i), { t: 'pick', folder: '/' } as In)
    await expect(first.getByRole('listitem').first()).toHaveText('~/acme/atendimentoescolhida por você')
    await expect(first.getByRole('listitem')).toHaveCount(4)
    // A que a pessoa desmarcou continua assim quando chega outra.
    for (const name of ['loja', 'fretes', 'etiquetas']) await folder(name).uncheck()
    await expect(start).toHaveText('Começar com 1 pasta')
    await folder('atendimento').uncheck()
    await expect(start).toBeDisabled()
    await first.getByRole('button', { name: 'Escolher outra' }).click()
    await folder('atendimento').check()
    await folder('loja').check()
    await expect(start).toHaveText('Começar com 2 pastas')
    await start.click()
    await expect(page.getByTestId('comecou')).toContainText('já posso ler as 2 pastas que você escolheu', { timeout: 20_000 })
    await expect(first).toHaveCount(0)
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const repos = fs.readFileSync(path.join(demo, 'config/repos.toml'), 'utf8')
    expect(repos.match(/^"[^"]+"/gm)?.sort()).toEqual(['"acme/atendimento"', '"acme/loja"'])
    await say(page, 'a tabela_pedidos voltou a duplicar linha?')
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('quando o núcleo morre antes de atender o «Começar», a tela também não diz que já pode ler as pastas', async () => {
  test.skip(process.platform === 'win32', 'não há como congelar o núcleo')
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_PRIMEIRO: '1' } })
  try {
    const first = page.getByTestId('primeiro-uso')
    await expect(first).toBeVisible()
    const pid = corePid(demo)!
    process.kill(pid, 'SIGSTOP')
    await first.getByRole('button', { name: /^Começar/ }).click()
    process.kill(pid, 'SIGKILL')
    await expect(page.getByTestId('link')).toHaveText('religando')
    await expect(page.getByTestId('link')).toHaveText('ligado', { timeout: 30_000 })
    await expect(first).toBeVisible()
    await say(page, 'a tabela_pedidos voltou a duplicar linha?')
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.getByTestId('comecou')).toHaveCount(0)
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('quem escreve antes de escolher segue sem pastas, e a oferta some', async () => {
  const { page, close } = await launch({ env: { LEME_DEMO_PRIMEIRO: '1' } })
  try {
    await expect(page.getByTestId('primeiro-uso')).toBeVisible()
    await say(page, 'a tabela_pedidos voltou a duplicar linha?')
    await expect(page.getByTestId('primeiro-uso')).toHaveCount(0)
    await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.getByTestId('comecou')).toHaveCount(0)
  } finally {
    await close()
  }
})

for (const back of ['antes', 'depois']) {
  test(`quando «Começar» falha, a tela não diz que já pode ler as pastas, com o núcleo voltando ${back} da primeira mensagem`, async () => {
    const demo = demoDir()
    const { page, close } = await launch({ demo, env: { LEME_DEMO_PRIMEIRO: '1' } })
    const restart = async () => {
      killCore(demo)
      await expect(page.getByTestId('link')).toHaveText('religando')
      await expect(page.getByTestId('link')).toHaveText('ligado', { timeout: 30_000 })
    }
    try {
      const first = page.getByTestId('primeiro-uso')
      await expect(first).toBeVisible()
      fs.rmSync(path.join(demo, 'casa/Documents/GitHub/loja'), { recursive: true })
      await first.getByRole('button', { name: /^Começar/ }).click()
      await expect(page.locator('.nota', { hasText: 'não achei' })).toBeVisible()
      if (back === 'antes') {
        await restart()
        await expect(first).toBeVisible()
      }
      await say(page, 'a tabela_pedidos voltou a duplicar linha?')
      await expect(page.getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
      if (back === 'depois') await restart()
      await expect(page.getByTestId('comecou')).toHaveCount(0)
    } finally {
      await close()
      await removeDir(demo)
    }
  })
}
