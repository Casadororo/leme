// O cartão do motor de voz, acima da caixa: sem o motor o microfone nem é aberto; o download mostra o andamento,
// sobrevive a fechar o cartão, falha com o motivo e tenta de novo. O demo simula tudo sem rede
// (`LEME_DEMO_VOZ`), e o estado vem dos arquivos da pasta, conferidos a cada clique.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { demoDir, launch, removeDir } from './app'
import { installVoiceMocks } from './voice-mocks'

const ENGINE = ['runtime/libsherpa-onnx-c-api.so', 'runtime/sherpa-onnx-c-api.dll', 'runtime/libsherpa-onnx-c-api.dylib', 'parakeet/encoder.int8.onnx', 'parakeet/decoder.int8.onnx', 'parakeet/joiner.int8.onnx', 'parakeet/tokens.txt', 'parakeet/bpe.vocab'].concat(
  ['duration_predictor.int8.onnx', 'text_encoder.int8.onnx', 'vector_estimator.int8.onnx', 'vocoder.int8.onnx', 'tts.json', 'unicode_indexer.bin', 'voice.bin'].map((f) => `supertonic/${f}`),
)

/** O motor instalado por fora do app (o `leme voz baixar` do terminal). */
function installOutside(demo: string) {
  for (const f of ENGINE) {
    const to = path.join(demo, 'data', 'modelos', f)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.writeFileSync(to, '')
  }
}

async function open(voz?: 'ausente' | 'falha', inspect = false) {
  const demo = demoDir()
  const app = await launch({ demo, inspect, env: voz ? { LEME_DEMO_VOZ: voz } : {} })
  await app.page.addInitScript(installVoiceMocks)
  await app.page.reload()
  await expect(app.page.getByTestId('link')).toHaveText('ligado')
  return {
    ...app,
    demo,
    async close() {
      await app.close()
      await removeDir(demo)
    },
  }
}

const voice = (page: Page) => page.evaluate(() => (window as unknown as { __voice: { opened: number; spoken: unknown[] } }).__voice)
const modal = (page: Page) => page.getByTestId('modal-voz')
/** Quanto já baixou, em MB, como o leitor de tela o diz. */
const value = async (page: Page) => Number(await modal(page).getByRole('progressbar').getAttribute('aria-valuenow'))
const button = (page: Page, name: string) => modal(page).getByRole('button', { name })

/** O botão da lateral, o painel curto, «Todas as configurações» e a seção Voz. */
async function openVoiceSettings(page: Page) {
  await page.getByRole('button', { name: 'Configurações', exact: true }).click()
  await page.getByTestId('painel-config').getByRole('button', { name: 'Todas as configurações' }).click()
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
  return dialog
}

test('sem o motor, o microfone e o atalho abrem o cartão sem abrir o microfone; «Agora não» fecha', async () => {
  const { page, close } = await open('ausente')
  try {
    await page.getByTestId('mic').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'ausente')
    // O tamanho muda um pouco por sistema (a parte que roda o motor é de cada um).
    await expect(modal(page)).toContainText(/62\d MB/)
    await expect(modal(page)).toContainText('a sua voz não sai do computador.')
    await expect(modal(page)).not.toContainText(/whisper|parakeet|sherpa|supertonic|STT|TTS/i)
    await button(page, 'Agora não').click()
    await expect(modal(page)).toBeHidden()

    await page.keyboard.press('Control+Shift+M')
    await expect(modal(page)).toBeVisible()
    // O Esc do cartão é religado um quadro depois de ele aparecer: espera o quadro, e não um tempo.
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
    await page.keyboard.press('Escape')
    await expect(modal(page)).toBeHidden()
    await expect(page.getByTestId('gravando')).toBeHidden()
    expect((await voice(page)).opened).toBe(0)
  } finally {
    await close()
  }
})

test('baixar: andamento, fechar no meio, reabrir no mesmo download, instalar e «Gravar agora»', async () => {
  const { page, close } = await open('ausente')
  try {
    await page.getByTestId('mic').click()
    await button(page, 'Baixar e instalar').click()
    await expect.poll(() => value(page)).toBeGreaterThan(30)
    await expect(modal(page)).toContainText(/\d+ de 62\d MB/)
    const before = await value(page)
    await button(page, 'Fechar').click()
    await expect(modal(page)).toBeHidden()

    // O chat segue com o download rodando.
    await page.getByLabel('mensagem').fill('a tabela_pedidos voltou a duplicar linha?')
    await page.getByLabel('mensagem').press('Enter')

    await page.getByTestId('mic').click()
    await expect(modal(page)).toHaveAttribute('data-state', /baixando|instalando/)
    expect(await value(page)).toBeGreaterThanOrEqual(before)
    await expect(modal(page)).toHaveAttribute('data-state', 'instalando')
    await expect(modal(page)).toHaveAttribute('data-state', 'pronto', { timeout: 30_000 })
    // Pronto não grava sozinho.
    expect((await voice(page)).opened).toBe(0)
    await expect(page.getByTestId('gravando')).toBeHidden()
    await button(page, 'Gravar agora').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await expect(modal(page)).toBeHidden()
    expect((await voice(page)).opened).toBe(1)
  } finally {
    await close()
  }
})

test('falha: diz o motivo em português e «Tentar de novo» termina', async () => {
  const { page, close } = await open('falha')
  try {
    await page.getByTestId('mic').click()
    await button(page, 'Baixar e instalar').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'falhou', { timeout: 30_000 })
    await expect(modal(page).locator('p.mal')).toHaveText('A conexão caiu no meio do download; confira a internet.')
    // Fechado e reaberto, o motivo continua lá.
    await button(page, 'Agora não').click()
    await page.getByTestId('mic').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'falhou')
    await button(page, 'Tentar de novo').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'pronto', { timeout: 30_000 })
    expect((await voice(page)).opened).toBe(0)
  } finally {
    await close()
  }
})

test('com o cartão fechado, a falha e o fim o trazem de volta, sem tirar o foco da caixa', async () => {
  const { page, close } = await open('falha')
  try {
    const box = page.getByLabel('mensagem')
    await page.getByTestId('mic').click()
    await button(page, 'Baixar e instalar').click()
    await button(page, 'Fechar').click()
    await expect(modal(page)).toBeHidden()
    await box.fill('rascunho')
    await expect(modal(page)).toHaveAttribute('data-state', 'falhou', { timeout: 30_000 })
    await expect(box).toBeFocused()

    await button(page, 'Tentar de novo').click()
    await button(page, 'Fechar').click()
    await expect(modal(page)).toBeHidden()
    await box.fill('rascunho')
    await expect(modal(page)).toHaveAttribute('data-state', 'pronto', { timeout: 30_000 })
    await expect(modal(page)).toContainText('O motor está instalado.')
    await expect(box).toBeFocused()
    await expect(box).toHaveValue('rascunho')
    expect((await voice(page)).opened).toBe(0)
    await button(page, 'Gravar agora').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
  } finally {
    await close()
  }
})

test('o estado é o da hora do clique: instalado por fora grava direto, pasta apagada mostra o cartão', async () => {
  const { page, demo, close } = await open('ausente')
  try {
    installOutside(demo)
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await expect(modal(page)).toBeHidden()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('gravando')).toBeHidden()

    fs.rmSync(path.join(demo, 'data', 'modelos'), { recursive: true, force: true })
    await page.getByTestId('mic').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'ausente')
    expect((await voice(page)).opened).toBe(1)
  } finally {
    await close()
  }
})

test('configurações e «Ouvir» offline passam pelo cartão; a leitura automática sem o motor não o abre', async () => {
  const { page, demo, close } = await open()
  try {
    const toml = () => {
      const f = path.join(demo, 'config', 'app.toml')
      return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
    }
    // Com o motor: liga a leitura offline e automática. Depois a pasta some.
    const dialog = await openVoiceSettings(page)
    await dialog.getByLabel('Motor de voz').selectOption('local')
    await dialog.getByRole('switch', { name: 'Ler respostas automaticamente' }).click()
    await expect.poll(toml).toContain('tts_auto = true')
    await page.keyboard.press('Escape')
    fs.rmSync(path.join(demo, 'data', 'modelos'), { recursive: true, force: true })

    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.column').getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.getByTestId('erro-voz')).toContainText('clique em «Ouvir»')
    await expect(modal(page)).toBeHidden()

    await page.getByTestId('ouvir').last().click()
    await expect(modal(page)).toHaveAttribute('data-state', 'ausente')
    await button(page, 'Agora não').click()
    await expect(page.getByTestId('ouvir').last()).toHaveAccessibleName('Ouvir resposta')

    // Ligar uma opção que depende do motor abre o cartão; só liga com ele pronto.
    await openVoiceSettings(page)
    await expect(dialog.getByTestId('voz-estado')).toContainText('não instalado')
    await expect(dialog).not.toContainText(/whisper|parakeet|sherpa|supertonic|STT|TTS|modelos\//i)
    const auto = dialog.getByRole('switch', { name: 'Enviar automaticamente após falar' })
    await auto.click()
    await expect(modal(page)).toHaveAttribute('data-state', 'ausente')
    await expect(auto).not.toBeChecked()
    await button(page, 'Baixar e instalar').click()
    // Fechado no meio, o cartão volta no fim, sem tomar o foco, e a opção ainda liga por ele.
    await button(page, 'Fechar').click()
    await expect(modal(page)).toBeHidden()
    await expect(modal(page)).toHaveAttribute('data-state', 'pronto', { timeout: 30_000 })
    await expect(button(page, 'Fechar')).not.toBeFocused()
    await button(page, 'Ligar agora').click()
    await expect(auto).toBeChecked()
    await expect.poll(toml).toContain('stt_auto_send = true')
    // A outra opção não se perdeu no caminho.
    expect(toml()).toContain('tts_auto = true')

    // O botão das configurações usa o mesmo cartão.
    fs.rmSync(path.join(demo, 'data', 'modelos'), { recursive: true, force: true })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Sons' }).click()
    await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
    await dialog.getByTestId('baixar-voz').click()
    await expect(modal(page)).toHaveAttribute('data-state', 'ausente')
  } finally {
    await close()
  }
})

test('comando próprio em [voz]: nunca vê o cartão', async () => {
  const { page, demo, close } = await open('ausente')
  try {
    fs.appendFileSync(path.join(demo, 'config', 'config.toml'), '\n[voz]\ncomando_stt = ["true"]\ncomando_tts = ["true"]\n')
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await expect(modal(page)).toBeHidden()
    await page.keyboard.press('Escape')
    // Só quem tem o próprio comando escolhe a língua: o motor do leme a reconhece sozinho.
    const dialog = await openVoiceSettings(page)
    await dialog.getByLabel('Idioma da transcrição').selectOption('en')
    // O arquivo só existe depois que o núcleo o grava.
    await expect(() => expect(fs.readFileSync(path.join(demo, 'config', 'app.toml'), 'utf8')).toContain('stt_lang = "en"')).toPass()
  } finally {
    await close()
  }
})

test('o núcleo sabe quando a gravação começa, é cancelada ou some com a janela', async () => {
  const { page, main, close } = await open(undefined, true)
  try {
    await main(`globalThis.ouvindo = []; require('electron').ipcMain.on('leme:in', (_, i) => i.t === 'listen' && ouvindo.push(i.on))`)
    const heard = () => main('ouvindo.join()')
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await expect.poll(heard).toBe('true')
    await page.keyboard.press('Escape')
    await expect.poll(heard).toBe('true,false')
    await page.getByTestId('mic').click()
    await expect.poll(heard).toBe('true,false,true')
    await page.reload()
    await expect.poll(heard).toBe('true,false,true,false')
  } finally {
    await close()
  }
})
