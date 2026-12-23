// O primeiro uso pela ponte do app: «Escolher outra» abre a escolha de pasta do sistema (no demo, uma pronta), e
// «Começar» grava as pastas e sobe o núcleo de novo, já com elas. A tela ainda não mostra nada disto.
import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import type { In } from '../src/protocol/In'
import type { Out } from '../src/protocol/Out'
import { demoDir, launch, removeDir } from './app'

type Bridge = { leme: { send(i: In): void; listen(fn: (o: Out) => void): () => void }; got: Out[] }

test('escolher outra pasta e começar: o núcleo volta com as pastas escolhidas', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, env: { LEME_DEMO_PRIMEIRO: '1' } })
  try {
    await page.evaluate(() => {
      const w = window as unknown as Bridge
      w.got = []
      w.leme.listen((o) => w.got.push(o))
    })
    const send = (i: In) => page.evaluate((i) => (window as unknown as Bridge).leme.send(i), i)
    const folders = () =>
      page.evaluate(() => (window as unknown as Bridge).got.flatMap((o) => (o.t === 'welcome' ? [o.first?.folders.map((f) => f.path) ?? []] : [])).at(-1))
    await expect.poll(folders).toHaveLength(3)
    // O caminho que a página manda não vale: quem escolhe é a janela do sistema.
    await send({ t: 'pick', folder: '/' })
    await expect.poll(async () => (await folders())?.[0]).toBe('~/acme/atendimento')
    await page.evaluate(() => void ((window as unknown as Bridge).got = []))
    await send({ t: 'start', folders: ['~/acme/atendimento'] })
    await expect.poll(() => page.evaluate(() => (window as unknown as Bridge).got.some((o) => o.t === 'settings')), { timeout: 20_000 }).toBe(true)
    await expect(page.getByTestId('link')).toHaveText('ligado')
    expect(await folders()).toBeUndefined()
    expect(fs.readFileSync(path.join(demo, 'config/repos.toml'), 'utf8')).toMatch(/^"acme\/atendimento" = /)
  } finally {
    await close()
    await removeDir(demo)
  }
})
