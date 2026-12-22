// `LEME_PICTURES=<pasta> npm --prefix app run pictures`: um PNG por tela do app de verdade, headless,
// com o núcleo do demo e escala 2 (.claude/rules/prints.md). Sem LEME_PICTURES, não roda. Com
// `LEME_SCHEME=dark`, as mesmas telas no tema escuro (o nome do arquivo é o mesmo: gere noutra pasta).
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { closed, demoDir, killCore, launch, order, picture, reads, removeDir, stuck } from './app'
import { dictionaries } from './dicionarios'
import { seedLongAsk } from './longo'

const dir = process.env.LEME_PICTURES

test.skip(!dir, 'LEME_PICTURES sem valor')

/** O print depois que a conversa parou de crescer: a resposta aparece no ritmo de leitura, e o print
 * no meio dela sairia cortado. */
async function shot(page: Page, name: string) {
  let last = ''
  for (let i = 0; i < 40; i++) {
    const now = await page.locator('.app').innerText()
    if (now === last) break
    last = now
    await page.waitForTimeout(400)
  }
  await page.screenshot({ path: path.join(dir!, name) })
}

// A resposta em markdown no tema de leitura: a pergunta, a rota, a resposta, o pensamento aberto e o
// merge.
test('a resposta em markdown', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    // Pelo ícone: o «lembrou 5» do começo da linha abre a memória, não os passos.
    await page.locator('.done summary .ic').click()
    await expect(page.locator('.event')).toBeVisible()
    await box.fill('e o lote, entra quando?')
    await shot(page, 'app.png')
  } finally {
    await close()
  }
})

test('o cartão esperando, depois da resposta', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.event')).toBeVisible()
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await box.fill('e manda também no canal geral?')
    await shot(page, 'app-cartao.png')
  } finally {
    await close()
  }
})

// O turno difícil: a consulta que o leme escreveu pensando a fundo, com o pensamento aberto.
test('o turno difícil, com «pensou a fundo» no pensamento aberto', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('me dá a consulta genérica dos pedidos repetidos por chave')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    await page.locator('.done summary').click()
    await shot(page, 'pensar-fundo.png')
  } finally {
    await close()
  }
})

test('a resposta sendo escrita, palavra por palavra, antes do fim do turno', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    // No ritmo de leitura, o texto aparece aos poucos: o print sai no começo da resposta.
    await expect(page.getByTestId('partial')).toHaveText(/acme\/loja#12/)
    await page.screenshot({ path: path.join(dir!, 'app-escrevendo.png') })
  } finally {
    await close()
  }
})

test('duas frentes ao mesmo tempo, e uma mensagem na fila da que está rodando', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('@pedidos a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.getByRole('button', { name: /^Parar/ })).toBeVisible()
    await box.fill('@fretes a cotação dos correios já usa a tabela_fretes?')
    await box.press('Enter')
    await box.fill('@pedidos e a importação em lote?')
    await box.press('Enter')
    await expect(page.getByText(/^na fila: /)).toBeVisible()
    await expect(page.getByTestId('partial')).toHaveCount(2)
    await box.fill('e o prazo de entrega?')
    await page.screenshot({ path: path.join(dir!, 'app-duas-frentes.png') })
  } finally {
    await close()
  }
})

// Uma conversa só: nem a tabela de outra frente nem «outro assunto» trocam de frente.
test('a conversa única: o assunto novo continua na mesma conversa', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    const lines = ['a tabela_pedidos voltou a duplicar linha?', 'outro assunto: a cotação da tabela_fretes atrasou']
    for (const [i, line] of lines.entries()) {
      await box.fill(line)
      await box.press('Enter')
      await expect(page.locator('.done')).toHaveCount(i + 1)
    }
    // A segunda mensagem no alto: a linha da rota dela é o que a conversa única muda.
    await page.getByText(lines[1]).evaluate((el) => el.scrollIntoView({ block: 'start' }))
    await shot(page, 'conversa-unica.png')
  } finally {
    await close()
  }
})

/** Um dia cheio: quatro pedidos, um cartão aprovado, a tarefa que precisa de você aberta e uma pesquisa rodando. */
async function busyDay(page: Page) {
  await expect(page.getByTestId('link')).toHaveText('ligado')
  const box = page.getByLabel('mensagem')
  const lines = [
    'começa um trabalho na loja para contar os arquivos da raiz',
    'começa um trabalho na loja para conferir a raiz',
    'começa um trabalho na loja para listar os arquivos da raiz',
    'responde no fio do time que a duplicação voltou por outro motivo',
  ]
  for (const [i, line] of lines.entries()) {
    await box.fill(line)
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(i + 1)
  }
  await page.getByTestId('proposta-4').getByRole('button', { name: /^Enviar/ }).click()
  const asks = page.locator('.task.precisa-de-voce')
  await expect(asks).toHaveCount(1, { timeout: 20_000 })
  await expect(page.locator('.task.pronto')).toHaveCount(2, { timeout: 30_000 })
  // A pesquisa por último, para sair rodando no print.
  await box.fill('/fundo por que a tabela_pedidos duplica no lote?')
  await box.press('Enter')
  await expect(page.locator('[data-testid^="tarefa-pesquisa:"] .progress')).toContainText(/Vou procurar|Agora vou comparar/)
  await asks.locator('.title').click()
  await expect(asks.locator('blockquote')).toBeVisible()
}

test('o painel das tarefas do leme, com a que precisa de você aberta, no claro e no escuro', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await busyDay(page)
    await shot(page, 'painel.png')
  } finally {
    await close()
  }
})

// Os três temas de cor, no claro e no escuro, no mesmo dia cheio: `cores-<tema>-<claro|escuro>.png`, e a
// tela de Configurações › Aparência com a amostra de cada um.
test('os temas de cor, no claro e no escuro', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await busyDay(page)
    for (const [id, name] of [['papel', 'Papel'], ['grafite', 'Grafite'], ['petroleo', 'Petróleo']]) {
      await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
      const dialog = page.getByRole('dialog', { name: 'Configurações' })
      await dialog.getByRole('radio', { name }).click()
      await expect(page.locator('html')).toHaveAttribute('data-palette', id)
      if (id === 'petroleo') for (const scheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme: scheme })
        await page.screenshot({ path: path.join(dir!, `cores-aparencia-${scheme === 'light' ? 'claro' : 'escuro'}.png`) })
      }
      await page.keyboard.press('Escape')
      for (const scheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme: scheme })
        await shot(page, `cores-${id}-${scheme === 'light' ? 'claro' : 'escuro'}.png`)
      }
    }
  } finally {
    await close()
  }
})

// A Doca (`doca-<tema>-<claro|escuro>.png`): o dia cheio com um cartão esperando, cada tema de cor no
// claro e no escuro, e a gaveta aberta. A disposição se escolhe pelo app.toml do demo.
test('a Doca, nos três temas de cor, no claro e no escuro, e a gaveta', async () => {
  const demo = demoDir()
  fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'config', 'app.toml'), 'layout = "doca"\n')
  const { page, close } = await launch({ demo, scale: 2, env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    await expect(page.locator('[data-testid^="ladrilho-"]')).toHaveCount(4)
    const box = page.getByLabel('mensagem')
    await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
    await box.press('Enter')
    await expect(page.locator('[data-testid^="proposta-"]').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    for (const [id, name] of [['papel', 'Papel'], ['grafite', 'Grafite'], ['petroleo', 'Petróleo']]) {
      await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
      await page.getByRole('dialog', { name: 'Configurações' }).getByRole('radio', { name }).click()
      await expect(page.locator('html')).toHaveAttribute('data-palette', id)
      await page.keyboard.press('Escape')
      for (const scheme of ['light', 'dark'] as const) {
        await page.emulateMedia({ colorScheme: scheme })
        await shot(page, `doca-${id}-${scheme === 'light' ? 'claro' : 'escuro'}.png`)
      }
    }
    await page.getByTestId('doca-tudo').click()
    await expect(page.getByTestId('tarefas')).toBeVisible()
    await shot(page, 'doca-gaveta.png')
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('radio', { name: 'Doca' }).scrollIntoViewIfNeeded()
    await page.screenshot({ path: path.join(dir!, 'doca-aparencia.png') })
  } finally {
    await close()
  }
})

test('o trabalho que o operador pediu, no painel, e o que o leme sugere numa frase', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para listar os arquivos da raiz')
    await box.press('Enter')
    await expect(page.locator('[data-testid^="tarefa-trabalho:"]')).toBeVisible()
    await box.fill('sugira um trabalho para a importação em lote')
    await box.press('Enter')
    await expect(page.locator('.column > .text:not(.partial):not(.note)').last()).toHaveText(/Se for para corrigir já/)
    // O bloco do trabalho com o passo de agora, que chega na primeira leitura do trabalho.
    await expect(page.locator('[data-testid^="bloco-trabalho:"] li.agora')).toBeVisible({ timeout: 15_000 })
    await shot(page, 'trabalho.png')
  } finally {
    await close()
  }
})

test('o trabalho que precisa de você: a pergunta no painel e na conversa, e a conversa da tarefa respondida', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    await expect(page.locator('[data-testid^="pergunta-"] .q')).toBeVisible()
    await shot(page, 'pergunta.png')
    await job.getByRole('button', { name: 'responder' }).click()
    await expect(page.getByTestId('responda')).toBeVisible()
    await shot(page, 'pergunta-aberta.png')
    await box.fill('qual modelo foi usado?')
    await box.press('Enter')
    await expect(page.getByTestId('escrevendo')).toBeVisible()
    await shot(page, 'pergunta-escrevendo.png')
    await expect(page.locator('.column > .text').last()).toContainText('Sonnet', { timeout: 20_000 })
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    await box.fill('Só as visíveis.')
    await box.press('Enter')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await shot(page, 'pergunta-respondida.png')
  } finally {
    await close()
  }
})

test('o cartão de um card novo, com o texto, o quadro que o leme escolheu e o porquê', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Criar/ })).toBeVisible()
    await shot(page, 'card.png')
  } finally {
    await close()
  }
})

test('o envio com o nome de um canal e o id de outro: o cartão mostra o do id e avisa', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('avisa no canal trocado que o lote voltou')
    await box.press('Enter')
    await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    await shot(page, 'envio-destino.png')
  } finally {
    await close()
  }
})

// O cartão de ação em cada pé: recolhido, aberto, criando (o botão girando, os outros desligados) e
// criado, com o link e a conferência que segue atrás.
test('o cartão de ação: recolhido, aberto, criando e criado com o link', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_LENTO_ANTES: '30', LEME_DEMO_LENTO_LEITOR: '30' } })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.getByRole('button', { name: /^Criar/ })).toBeVisible()
    await shot(page, 'cartao-recolhido.png')
    await card.getByTestId('ver-tudo').click()
    await shot(page, 'cartao-aberto.png')
    await card.getByTestId('ver-tudo').click()
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('cancelar')).toBeVisible()
    await shot(page, 'cartao-criando.png')
  } finally {
    await close()
  }
  const done = await launch({ scale: 2, env: { LEME_DEMO_LENTO_LEITOR: '30' } })
  try {
    const { page } = done
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('abre um card no quadro da loja para a dedup em lote')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await card.getByRole('button', { name: /^Criar/ }).click()
    await expect(card.getByTestId('decisao')).toHaveText('Criado')
    await expect(card.getByTestId('conferencia')).toHaveText('conferindo…')
    await shot(page, 'cartao-criado.png')
  } finally {
    await done.close()
  }
})

// O cartão que não deu certo (com «tentar de novo») e o que parou depois do portão (manda conferir, e
// nada oferece refazer).
for (const [name, file, text] of [
  ['falhou antes do portão, com «tentar de novo»', 'recusa', 'cartao-falhou.png'],
  ['não sei se saiu', 'muda', 'cartao-incerto.png'],
  ['a ferramenta deu erro depois do portão', 'erro', 'cartao-erro-da-ferramenta.png'],
] as const) {
  test(`o cartão de ação: ${name}`, async () => {
    const demo = demoDir()
    fs.writeFileSync(path.join(demo, file), '')
    const { page, close } = await launch({ scale: 2, demo })
    try {
      await expect(page.getByTestId('link')).toHaveText('ligado')
      const box = page.getByLabel('mensagem')
      await box.fill('abre um card no quadro da loja para a dedup em lote')
      await box.press('Enter')
      const card = page.getByTestId('proposta-1')
      await card.getByRole('button', { name: /^Criar/ }).click()
      await expect(card.getByTestId('decisao')).toBeVisible({ timeout: 10_000 })
      if (file === 'erro') await card.locator('.tool-text summary').click()
      await shot(page, text)
    } finally {
      await close()
      await removeDir(demo)
    }
  })
}

test('o cartão T3 do merge: o Enter sozinho avisa, e o nome digitado liga o botão', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('mergeia o acme/loja#32 que o CI ficou verde')
    await box.press('Enter')
    const card = page.getByTestId('proposta-1')
    await expect(card.getByRole('button', { name: /^Mergear/ })).toBeDisabled()
    await reads(page)
    await box.press('Enter')
    await expect(page.locator('.note.warn').last()).toBeVisible()
    await card.getByLabel('nome do alvo').fill('acme/loja#32')
    await expect(card.getByRole('button', { name: /^Mergear/ })).toBeEnabled()
    await shot(page, 'merge.png')
  } finally {
    await close()
  }
})

test('os chips de ligação no topo: a frente pedidos e a fretes, ligada a ela', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('@pedidos a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.event')).toBeVisible()
    await page.getByTestId('chip-fretes').hover()
    await page.screenshot({ path: path.join(dir!, 'chips.png'), clip: { x: 0, y: 0, width: 1280, height: 260 } })
  } finally {
    await close()
  }
})

test('o trabalho que terminou: pronto no painel com o resumo, aberto com a última mensagem', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para contar os arquivos da raiz')
    await box.press('Enter')
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('pronto', { timeout: 30_000 })
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .verb')).toHaveText('Pronto')
    await job.locator('.title').click()
    await expect(job.locator('blockquote')).toBeVisible()
    await shot(page, 'trabalho-pronto.png')
  } finally {
    await close()
  }
})

test('o trabalho conferido: o resultado em parte, com os itens, e a conversa com o que o leme devolveu', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho para a conferência do fechamento')
    await box.press('Enter')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.verb')).toHaveText('Pronto em parte', { timeout: 45_000 })
    await shot(page, 'trabalho-em-parte.png')
    await block.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    await expect(page.locator('.text').last()).toContainText('O que ficou de fora:')
    await shot(page, 'trabalho-em-parte-conversa.png')
  } finally {
    await close()
  }
})

test('a pesquisa: rodando no painel enquanto a conversa segue, e pronta com o resumo', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('/fundo por que a tabela_pedidos duplica no lote?')
    await box.press('Enter')
    const task = page.locator('[data-testid^="tarefa-pesquisa:"]')
    await expect(task.locator('.progress')).toContainText(/Vou procurar|Agora vou comparar/)
    await box.fill('@fretes e a cotação dos correios?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2)
    await expect(task.locator('.state')).toHaveText('rodando')
    const block = page.locator('[data-testid^="bloco-pesquisa:"]')
    await expect(block.locator('.src').first()).toBeVisible()
    await block.evaluate((el) => el.scrollIntoView({ block: 'center' }))
    // Na hora: esperar o texto parar deixaria a pesquisa terminar antes do print.
    await page.screenshot({ path: path.join(dir!, 'pesquisa-rodando.png') })
    await expect(block.locator('.rc-kind')).toHaveText('Pesquisa pronta', { timeout: 30_000 })
    await block.evaluate((el) => el.scrollIntoView({ block: 'center' }))
    await shot(page, 'pesquisa-pronta.png')
  } finally {
    await close()
  }
})

// A conversa da tarefa, com o pedido do leme fechado, o plano, as fontes e o resultado no tema de
// leitura das respostas.
test('a conversa da tarefa: o resultado inteiro no topo da coluna, e uma pergunta sobre ele', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('/fundo por que a tabela_pedidos duplica no lote?')
    await box.press('Enter')
    // Pronta: rodando, a conversa dela leva a mensagem à pesquisa, e não uma pergunta sobre o resultado.
    await expect(page.locator('[data-testid^="bloco-pesquisa:"] .rc-kind')).toHaveText('Pesquisa pronta', { timeout: 30_000 })
    await page.getByRole('button', { name: 'abrir a conversa da pesquisa' }).click()
    await box.fill('e o webhook, precisa mudar também?')
    await box.press('Enter')
    // A resposta inteira, e a coluna de volta ao topo: o resultado e a pergunta.
    await expect(page.locator('.column > .md')).toHaveCount(1)
    await expect(page.getByRole('button', { name: /^Parar/ })).toHaveCount(0)
    await page.locator('.talk').evaluate((el) => (el.scrollTop = 0))
    await shot(page, 'conversa-da-tarefa.png')
  } finally {
    await close()
  }
})

// Um trabalho que só leu e pergunta no fim de uma mensagem longa: a pergunta inteira na conversa
// principal e no painel, e a conversa dele.
test('a pergunta no fim de uma mensagem longa', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, scale: 2 })
  try {
    seedLongAsk(demo)
    const job = page.locator('[data-testid^="tarefa-trabalho:"]')
    await expect(job.locator('.state')).toHaveText('precisa de você', { timeout: 20_000 })
    await expect(page.locator('[data-testid^="pergunta-"] .q')).toBeVisible()
    await page.waitForTimeout(3_000)
    await shot(page, 'trabalho-pergunta-longa.png')
    await job.getByRole('button', { name: 'responder' }).click()
    await expect(page.getByTestId('tarefa-aberta')).toBeVisible()
    await shot(page, 'trabalho-pergunta-longa-fim.png')
    await page.locator('.talk').evaluate((el) => (el.scrollTop = 0))
    await shot(page, 'trabalho-pergunta-longa-aberta.png')
  } finally {
    await close()
    await removeDir(demo)
  }
})

// A conversa com o trabalho que roda: as mensagens que ele ainda não recebeu, com «editar» e «tirar», e
// depois a resposta dele e o resultado, com os arquivos e o plano recolhidos.
test('a conversa com o trabalho: as mensagens antes da pausa, e a resposta', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho nas settings')
    await box.press('Enter')
    const block = page.locator('[data-testid^="bloco-trabalho:"]')
    await expect(block.locator('.now')).toHaveText('mudando o backend das settings e rodando os testes.', { timeout: 25_000 })
    await block.getByRole('button', { name: 'abrir a conversa do trabalho' }).click()
    for (const line of ['só o backend', 'a tela de configurações fica para outro PR']) {
      await box.fill(line)
      await box.press('Enter')
    }
    await expect(page.locator('.column > .mine')).toHaveCount(2)
    await shot(page, 'trabalho-conversa-antes-da-pausa.png')
    await expect(page.locator('.column > .text').last()).toContainText('Pronto: abri', { timeout: 40_000 })
    await expect(page.getByTestId('tarefa-aberta').locator('.state-pill')).toHaveText('pronto')
    await shot(page, 'trabalho-conversa.png')
  } finally {
    await close()
  }
})

test('a pesquisa sem conclusão: o cartão diz onde parou', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('/fundo a remoção de 09/12 está na rcb?')
    await box.press('Enter')
    await expect(page.locator('[data-testid^="bloco-pesquisa:"] .rc-kind')).toHaveText('Pesquisa sem conclusão', { timeout: 30_000 })
    await shot(page, 'pesquisa-sem-conclusao.png')
  } finally {
    await close()
  }
})

// O trabalho que não começou: a pasta fechada, no cartão que a libera, e o aviso de abertura do CLI, só
// com as duas saídas.
for (const [what, before, name] of [
  ['a pasta fechada', closed, 'cartao-liberar.png'],
  ['parado antes de começar', stuck, 'linha-da-pergunta.png'],
] as const) {
  test(`o trabalho que não começou: ${what}`, async () => {
    const demo = demoDir()
    before(demo)
    const { page, close } = await launch({ demo, scale: 2 })
    try {
      const box = page.getByLabel('mensagem')
      await box.fill('começa um trabalho na loja para contar os arquivos da raiz')
      await box.press('Enter')
      await expect(page.locator('[data-testid^="proposta-"], [data-testid^="pergunta-"]')).toBeVisible({ timeout: 20_000 })
      await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
      await shot(page, name)
    } finally {
      await close()
      await removeDir(demo)
    }
  })
}

test('a resposta que não chegou ao trabalho: a pergunta reaberta, com o motivo', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ demo, scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.getByRole('button', { name: 'Só as visíveis' })).toBeVisible({ timeout: 20_000 })
    // Sem a pasta do repositório, ele não acorda.
    fs.renameSync(path.join(demo, 'loja'), path.join(demo, 'loja-fora'))
    await ask.getByRole('button', { name: 'Só as visíveis' }).click()
    await expect(ask.locator('.lost')).toBeVisible({ timeout: 20_000 })
    await shot(page, 'pergunta-nao-chegou.png')
  } finally {
    await close()
    await removeDir(demo)
  }
})

test('o trabalho que precisa de você, respondido na conversa: a pergunta com as opções, e o fim com o PR', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await expect(page.getByTestId('link')).toHaveText('ligado')
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para corrigir a importação')
    await box.press('Enter')
    const ask = page.locator('[data-testid^="pergunta-"]')
    await expect(ask.getByRole('button', { name: 'Ficar com o primeiro' })).toBeVisible({ timeout: 30_000 })
    await shot(page, 'pergunta-na-conversa.png')
    await ask.getByRole('button', { name: 'Ficar com o primeiro' }).click()
    await expect(page.locator('[data-testid^="bloco-trabalho:"] .verb')).toHaveText('Pronto', { timeout: 30_000 })
    await shot(page, 'pergunta-respondida-na-conversa.png')
  } finally {
    await close()
  }
})

test('o app reaberto: a conversa anterior volta, com o cartão que ainda espera no fim', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const box = first.page.getByLabel('mensagem')
      await box.fill('a tabela_pedidos voltou a duplicar linha?')
      await box.press('Enter')
      await expect(first.page.locator('.event')).toBeVisible()
      await box.fill('responde no fio do time que a duplicação voltou por outro motivo')
      await box.press('Enter')
      await expect(first.page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeVisible()
    } finally {
      await first.close()
    }
    const { page, close } = await launch({ demo, scale: 2 })
    try {
      await expect(page.getByTestId('proposta-1').getByRole('button', { name: /^Enviar/ })).toBeInViewport()
      await expect(page.locator('.event')).toHaveCount(1)
      await shot(page, 'app-reaberto.png')
    } finally {
      await close()
    }
  } finally {
    await removeDir(demo)
  }
})

// Três cartões esperando desde a véspera: cada um diz de quando é, e só o das teclas as mostra.
test('vários cartões esperando', async () => {
  const demo = demoDir()
  try {
    const first = await launch({ demo })
    try {
      const box = first.page.getByLabel('mensagem')
      for (const text of ['responde no fio do time que a duplicação voltou por outro motivo', 'mergeia o acme/loja#32', 'cria um card para a dedup da importação']) {
        await box.fill(text)
        await box.press('Enter')
      }
      await expect(first.page.getByTestId('proposta-3')).toBeVisible()
    } finally {
      await first.close()
    }
    const { page, close } = await launch({ demo, scale: 2 })
    try {
      await expect(page.getByTestId('proposta-3')).toBeVisible()
      await page.clock.setFixedTime(Date.now() + 24 * 3_600_000)
      await page.reload()
      await expect(page.getByTestId('idade')).toHaveText([/^de ontem às /, /^de ontem às /, /^de ontem às /])
      await shot(page, 'cartoes-esperando.png')
    } finally {
      await close()
    }
  } finally {
    await removeDir(demo)
  }
})

// O dia cheio: 12 trabalhos, 2 pesquisas, 12 prontas, 30 PRs e a conversa de antes. Espera só textos
// que a tela de antes e a nova mostram, para o mesmo caso dar o antes e o depois.
test('o dia cheio', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_DIA: 'cheio' } })
  try {
    await expect(page.getByText(/^Subi 4 trabalhos/)).toBeVisible()
    await expect(page.getByText(/Atualizo a fixture do teste/).first()).toBeVisible({ timeout: 20_000 })
    // O vigia chega logo depois de abrir: a linha dos PRs que esperam o operador entra na tela.
    await expect(page.getByTestId('esperam').locator('.ev-line')).toHaveText('2 PRs suas travadas · 30 reviews pedidos')
    await page.getByLabel('mensagem').fill('o frete grátis acima de R$ 300 já vale no app?')
    await shot(page, 'dia-cheio.png')
    // O painel rolado até a seção «Esperam você», no fim das tarefas.
    await page.getByTestId('grupo-esperam').scrollIntoViewIfNeeded()
    await shot(page, 'dia-cheio-painel.png')
  } finally {
    await close()
  }
})

test('as configurações, uma seção por print', async () => {
  const local = await dictionaries()
  const { page, close } = await launch({ scale: 2, env: { XDG_SESSION_TYPE: 'x11', ...local.env } })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1)
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    for (const [name, file] of [
      ['Aparência', 'configuracoes-aparencia.png'],
      ['Conversa', 'configuracoes-conversa.png'],
      ['Leitura', 'configuracoes-leitura.png'],
      ['Editor', 'configuracoes-editor.png'],
      ['Sons', 'configuracoes-sons.png'],
      ['Voz', 'configuracoes-voz.png'],
      ['Notificações', 'configuracoes-notificacoes.png'],
      ['Agenda', 'configuracoes-agenda.png'],
      ['Análises', 'configuracoes-analises.png'],
      ['Regras', 'configuracoes-regras.png'],
      ['Atalho', 'configuracoes-atalho.png'],
      ['Sobre', 'configuracoes-sobre.png'],
    ]) {
      await dialog.getByRole('navigation').getByRole('button', { name, exact: true }).click()
      // Duas pastas que o leme lê além dos repositórios.
      if (name === 'Leitura')
        for (const f of ['~/notas', '~/base-de-conhecimento']) {
          await dialog.getByLabel('Acrescentar pasta').fill(f)
          await dialog.getByLabel('Acrescentar pasta').press('Enter')
          await expect(dialog.getByTestId('pastas').getByText(f, { exact: true })).toBeVisible()
        }
      // O dicionário baixado: a linha do idioma sem aviso.
      if (name === 'Editor') await expect(dialog.locator('.langs li.warn')).toHaveCount(0, { timeout: 30_000 })
      await shot(page, file)
    }
  } finally {
    await close()
    local.close()
  }
})

test('as configurações com o dicionário que não baixou', async () => {
  const local = await dictionaries()
  local.up = false
  const { page, close } = await launch({ scale: 2, env: local.env })
  try {
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Editor', exact: true }).click()
    await expect(dialog.locator('.langs li.warn small')).toHaveText([/^sem dicionário/, /^sem dicionário/])
    await shot(page, 'configuracoes-editor-sem-dicionario.png')
  } finally {
    await close()
    local.close()
  }
})

// As regras inteiras (a lista passa da altura da janela): a cópia mudada, a limpeza desligada, o modelo
// trocado e uma regra do operador.
test('as regras de trabalho, com as do operador', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    // A janela mais alta, para a seção inteira caber; o `setViewportSize` voltaria à escala 1.
    const cdp = await page.context().newCDPSession(page)
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1340, deviceScaleFactor: 2, mobile: false })
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.evaluate((d) => (d.style.height = '1280px'))
    await dialog.getByRole('navigation').getByRole('button', { name: 'Regras' }).click()
    const copy = dialog.getByLabel('Texto de Cada trabalho na sua cópia')
    await copy.fill('Trabalhe direto na pasta do repositório, numa branch nova, sem cópia.')
    await copy.press('Enter')
    await dialog.getByRole('switch', { name: 'O leme limpa o que abriu' }).click()
    await dialog.getByLabel('Modelo de Implementar').selectOption('opus')
    await dialog.getByRole('button', { name: 'Acrescentar uma regra' }).click()
    await dialog.getByLabel('Regra nova').fill('O PR sempre traz como testar, em até três passos.')
    await dialog.getByLabel('Regra nova').press('Enter')
    await expect(dialog.getByText('sua', { exact: true })).toHaveCount(3)
    await expect(dialog.getByLabel('Regra sua')).toBeVisible()
    await shot(page, 'configuracoes-regras-suas.png')
  } finally {
    await close()
  }
})

test('o que o operador mandou guardar: a linha «guardei na memória» depois da resposta', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('lê as regras da loja e guarda na memória o essencial da consulta de pedidos')
    await box.press('Enter')
    await expect(page.getByTestId('guardado')).toBeVisible({ timeout: 30_000 })
    await shot(page, 'memoria-guardada.png')
  } finally {
    await close()
  }
})

// No Wayland, o leme não ouve o teclado: a configuração diz como ligar a tecla pelo sistema.
test('o atalho no Wayland', async () => {
  test.skip(process.platform === 'win32', 'Wayland só existe no Linux')
  const { page, close } = await launch({ scale: 2, env: { XDG_SESSION_TYPE: 'wayland' } })
  try {
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Atalho', exact: true }).click()
    await expect(dialog.getByTestId('atalho-como')).toBeVisible()
    await shot(page, 'configuracoes-atalho-wayland.png')
  } finally {
    await close()
  }
})

// A tela de memória: aberta pelo «lembrou 5» da resposta (com um fato que acabou de deixar de valer),
// depois as frentes com o cartão aberto, os fatos com o selo e o histórico, as entidades e a busca; e
// a pergunta «o que você lembra sobre…» na conversa.
test('a memória: o que pesou numa resposta, as frentes, os fatos, as entidades e a busca', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1)
    await page.getByTestId('lembrou').click()
    const dialog = page.getByRole('dialog', { name: 'Memória' })
    await expect(dialog.getByTestId('fato-1').locator('.seal.ok')).toBeVisible({ timeout: 20_000 })
    await dialog.getByTestId('fato-2').getByRole('button', { name: 'Não vale mais' }).click()
    await expect(dialog.getByTestId('fato-2')).toHaveClass(/gone/)
    await shot(page, 'memoria-resposta.png')
    const nav = dialog.getByRole('navigation')
    await nav.getByRole('button', { name: 'Frentes', exact: true }).click()
    await dialog.getByTestId('frente-pedidos').locator('summary').click()
    await expect(dialog.getByTestId('frente-pedidos').locator('.m-card')).toBeVisible()
    await shot(page, 'memoria-frentes.png')
    await dialog.getByTestId('frente-pedidos').getByRole('button', { name: 'Editar o cartão' }).click()
    await shot(page, 'memoria-cartao.png')
    await nav.getByRole('button', { name: 'Fatos', exact: true }).click()
    await expect(dialog.getByTestId('fato-4').locator('.seal.ok')).toBeVisible({ timeout: 20_000 })
    await shot(page, 'memoria-fatos.png')
    await nav.getByRole('button', { name: 'Entidades', exact: true }).click()
    await expect(dialog.getByRole('button', { name: /^pr:acme\/fretes#215/ })).toBeVisible()
    await shot(page, 'memoria-entidades.png')
    await dialog.getByLabel('Buscar na memória').fill('pr:215')
    await expect(dialog.getByTestId('trecho-demo-4')).toBeVisible()
    await shot(page, 'memoria-busca.png')
    // Com texto na busca, o Esc limpa a caixa primeiro: fecha pelo botão.
    await dialog.getByRole('button', { name: 'Fechar' }).click()
    await box.fill('o que você lembra sobre o 215?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2)
    await shot(page, 'memoria-conversa.png')
  } finally {
    await close()
  }
})

test('o painel recolhido, contando o que precisa de você', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('começa um trabalho na loja para conferir a raiz')
    await box.press('Enter')
    await expect(page.locator('.task.precisa-de-voce')).toHaveCount(1, { timeout: 20_000 })
    await page.getByRole('button', { name: 'Recolher as tarefas (Ctrl+B)' }).click()
    await expect(page.getByTestId('recolhidas-precisa')).toHaveText('1')
    await shot(page, 'painel-recolhido.png')
  } finally {
    await close()
  }
})

test('ficar no lugar: a resposta chega fora da vista, e o botão das novas', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Conversa', exact: true }).click()
    await dialog.getByLabel('Modo de leitura').selectOption('no-lugar')
    await page.keyboard.press('Escape')
    const box = page.getByLabel('mensagem')
    for (const [i, line] of ['a tabela_pedidos voltou a duplicar linha?', 'e a importação em lote?', 'e o webhook?'].entries()) {
      await box.fill(line)
      await box.press('Enter')
      await expect(page.locator('.done')).toHaveCount(i + 1, { timeout: 30_000 })
    }
    await expect(page.getByTestId('novas')).toBeVisible()
    await shot(page, 'novas.png')
  } finally {
    await close()
  }
})

test('as imagens: na caixa, na conversa e aberta', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await picture(page, 'paste', 'tabela')
    await picture(page, 'drop', 'barras')
    await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(2)
    await box.fill('@pedidos as duas linhas repetidas são do mesmo lote?')
    await shot(page, 'imagens-na-caixa.png')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    await expect(page.locator('.mine img')).toHaveCount(2)
    await shot(page, 'imagens-na-conversa.png')
    await page.locator('.mine').getByTestId('miniatura').first().click()
    await expect(page.getByTestId('imagem-aberta')).toBeVisible()
    await shot(page, 'imagem-aberta.png')
  } finally {
    await close()
  }
})

test('os PRs que esperam você: a linha da conversa, a lista aberta e o painel', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_PRS: '1' } })
  try {
    const box = page.getByLabel('mensagem')
    const linha = page.getByTestId('esperam')
    await expect(linha).toBeVisible()
    await expect(page.getByTestId('grupo-esperam')).toBeVisible()
    await box.fill('corrige o CI do acme/loja#31')
    await shot(page, 'esperam.png')
    await linha.getByRole('button', { name: 'ver' }).click()
    await expect(page.getByTestId('esperam-lista').locator('li')).toHaveCount(3)
    await shot(page, 'esperam-aberto.png')
  } finally {
    await close()
  }
})

test('os PRs que esperam você, 2 deles seus e 30 reviews pedidos', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_PRS: 'muitos' } })
  try {
    const linha = page.getByTestId('esperam')
    await expect(linha).toBeVisible()
    await expect(page.getByTestId('grupo-esperam')).toBeVisible()
    await linha.getByRole('button', { name: 'ver' }).click()
    await expect(page.getByTestId('esperam-lista').locator('li')).toHaveCount(32)
    await shot(page, 'esperam-muitos.png')
  } finally {
    await close()
  }
})

test('o resumo do dia: a linha no topo, e o detalhe aberto', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_RESUMO: '1' } })
  try {
    const box = page.getByLabel('mensagem')
    const resumo = page.getByTestId('aviso-resumo')
    await expect(resumo).toBeVisible()
    await box.fill('o que quebrou no acme/loja#33?')
    await shot(page, 'resumo.png')
    await resumo.getByRole('button', { name: 'ver' }).click()
    await expect(resumo.locator('.evlist li')).toHaveCount(5)
    await shot(page, 'resumo-aberto.png')
  } finally {
    await close()
  }
})

// A agenda: o lembrete, a ordem que se repete (quieta sem novidade), a de toda segunda e a que achou
// novidade, que vira tarefa pronta, no painel e na conversa.
test('a agenda: as ordens no painel e a novidade que virou tarefa', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    let done = 0
    for (const text of [
      'me lembra de conferir a versão no ar daqui a uma hora',
      'de 15 em 15 minutos, confere a versão no ar e me chama quando subir',
      'toda segunda às 9h, os meus PRs abertos há mais de 3 dias',
      'a cada 30 min, confere se o acme/loja#91 foi mergeado e me chama',
    ]) {
      await box.fill(text)
      await box.press('Enter')
      await expect(page.locator('.done')).toHaveCount(++done, { timeout: 30_000 })
    }
    await expect(page.locator('.task', { hasText: 'merge do #91' })).toContainText('pronto', { timeout: 20_000 })
    await expect(page.getByTestId('agendado').locator('.sched', { hasText: 'deploy de hoje' })).toContainText('sem novidade', { timeout: 20_000 })
    await shot(page, 'agenda.png')
  } finally {
    await close()
  }
})

// O que passou com o leme fechado, ao abrir; o «o que está agendado?»; e o lembrete que chega na hora.
test('a agenda na conversa: o que passou fechado, a pergunta e o lembrete na hora', async () => {
  const demo = demoDir()
  order(demo, { id: 'agenda:passou', kind: 'lembrete', title: 'revisar o PR do frete', next: Date.now() - 10 * 60_000 })
  const { page, close } = await launch({ scale: 2, demo })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('toda segunda às 9h, os meus PRs abertos há mais de 3 dias')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    await box.fill('o que está agendado?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 30_000 })
    order(demo, { id: 'agenda:agora', kind: 'lembrete', title: 'conferir a versão no ar', next: Date.now() + 1000 })
    await expect(page.locator('.event.lembrete')).toBeVisible({ timeout: 10_000 })
    await shot(page, 'agenda-conversa.png')
  } finally {
    await close()
    await removeDir(demo)
  }
})

// O pedido que espera uma resposta do operador: a marca embaixo da mensagem e o contador do topo.
test('o pedido que espera: a marca na mensagem e o contador', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('olha esse print, o total está cortado')
    await box.press('Enter')
    await expect(page.locator('[data-testid^="pedido-"]')).toBeVisible({ timeout: 15_000 })
    await box.fill('responde no fio do time que voltou por outro motivo')
    await box.press('Enter')
    await expect(page.getByTestId('espera')).toHaveText('2 precisam de você', { timeout: 15_000 })
    await shot(page, 'pedido-espera.png')
  } finally {
    await close()
  }
})

// A análise na pasta: o passo na linha do pensamento aberto, a resposta do leme e as análises no
// painel, uma parada para retomar e uma ativa.
test('a análise na pasta: o passo, a resposta e o painel', async () => {
  const demo = demoDir()
  fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
  fs.writeFileSync(path.join(demo, 'config', 'app.toml'), '[sessions]\nmax_alive = 1\n')
  const { page, close } = await launch({ scale: 2, demo })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que o webhook repete')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 30_000 })
    await box.fill('investiga na loja por que a importação em lote está lenta')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(4, { timeout: 30_000 })
    const panel = page.getByTestId('analises')
    await expect(panel.locator('.sched', { hasText: 'webhook repetido' })).toContainText('parada', { timeout: 15_000 })
    await page.locator('.done summary').last().click()
    await shot(page, 'analise.png')
  } finally {
    await close()
    await removeDir(demo)
  }
})

// A análise na pasta de um repositório: a caixa viva enquanto roda (uma linha com o passo e a
// contagem, o tempo e o «parar») e recolhida no fim, com a resposta do leme embaixo.
test('a análise na pasta: rodando na caixa viva, e recolhida no fim', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('investiga na loja por que a importação em lote está lenta')
    await box.press('Enter')
    const live = page.locator('.block.analysis.is-live')
    await expect(live.getByTestId('passo')).toContainText(/leu \d+ arquivo/, { timeout: 20_000 })
    await page.screenshot({ path: path.join(dir!, 'analise-rodando.png') })
    await expect(page.locator('.done')).toHaveCount(2, { timeout: 30_000 })
    await shot(page, 'analise-recolhida.png')
  } finally {
    await close()
  }
})

// Voz: Configurações › Voz e a barra de composição com microfone/gravando + botão «Ouvir» na
// resposta, nos temas claro e escuro.
test('voz: configurações e microfone gravando, no claro e no escuro', async () => {
  const { page, close } = await launch({ scale: 2 })
  try {
    await page.addInitScript(() => {
      const fakeGetUserMedia = async () => {
        const ctx = new AudioContext()
        const osc = ctx.createOscillator()
        osc.frequency.value = 280
        const gain = ctx.createGain()
        gain.gain.value = 0.2
        const dst = ctx.createMediaStreamDestination()
        osc.connect(gain).connect(dst)
        osc.start()
        return dst.stream
      }
      Object.defineProperty(navigator, 'mediaDevices', {
        configurable: true,
        value: { getUserMedia: fakeGetUserMedia },
      })
    })
    await page.reload()
    await expect(page.getByTestId('link')).toHaveText('ligado')

    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.done')).toHaveCount(1, { timeout: 30_000 })
    // Espera o texto da resposta terminar de se revelar no ritmo de leitura.
    await expect(page.locator('.text.md a').last()).toBeVisible({ timeout: 15_000 })

    // Configurações › Voz no claro e no escuro.
    await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
    const dialog = page.getByRole('dialog', { name: 'Configurações' })
    await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
    await expect(dialog.getByRole('heading', { name: 'Voz' })).toBeVisible()
    for (const [scheme, label] of [
      ['light', 'claro'],
      ['dark', 'escuro'],
    ] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: path.join(dir!, `configuracoes-voz-${label}.png`) })
    }
    await page.keyboard.press('Escape')

    // Barra de composição com microfone ativo (gravando) + resposta com «Ouvir», claro e escuro.
    await page.getByTestId('mic').click()
    await expect(page.getByTestId('gravando')).toBeVisible()
    await page.waitForTimeout(1150)
    for (const [scheme, label] of [
      ['light', 'claro'],
      ['dark', 'escuro'],
    ] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: path.join(dir!, `voz-gravando-${label}.png`) })
    }
    await page.keyboard.press('Escape')
  } finally {
    await close()
  }
})

// O modal do motor de voz em cada estado, `voz-modal-<estado>-<claro|escuro>.png`: o demo começa sem o
// motor e a primeira tentativa de baixar falha no meio.
test('voz: o modal do motor em cada estado, no claro e no escuro', async () => {
  test.setTimeout(150_000)
  for (const [scheme, tom] of [
    ['light', 'claro'],
    ['dark', 'escuro'],
  ] as const) {
    const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_VOZ: 'falha' } })
    try {
      await page.emulateMedia({ colorScheme: scheme })
      const modal = page.getByTestId('modal-voz')
      const snap = (name: string) => page.screenshot({ path: path.join(dir!, `${name}-${tom}.png`) })
      const state = async (s: string) => {
        await expect(modal).toHaveAttribute('data-state', s, { timeout: 30_000 })
        await snap(`voz-modal-${s}`)
      }

      await page.getByRole('button', { name: 'Configurações (Ctrl+,)' }).click()
      const dialog = page.getByRole('dialog', { name: 'Configurações' })
      await dialog.getByRole('navigation').getByRole('button', { name: 'Voz', exact: true }).click()
      await expect(dialog.getByTestId('voz-estado')).toContainText('não instalado')
      await snap('configuracoes-voz-sem-motor')
      await page.keyboard.press('Escape')

      await page.getByTestId('mic').click()
      await state('ausente')
      await modal.getByRole('button', { name: 'Baixar e instalar' }).click()
      await expect.poll(() => modal.locator('progress').evaluate((p: HTMLProgressElement) => p.value)).toBeGreaterThan(60_000_000)
      await snap('voz-modal-baixando')
      await state('falhou')
      await modal.getByRole('button', { name: 'Tentar de novo' }).click()
      await state('instalando')
      // Fechado, com a pessoa escrevendo: o fim chega numa linha, sem tirar o foco da caixa.
      await modal.getByRole('button', { name: 'Fechar' }).click()
      await page.getByLabel('mensagem').fill('a tabela_pedidos voltou a duplicar linha?')
      await expect(page.getByTestId('voz-acabou')).toBeVisible({ timeout: 30_000 })
      await snap('voz-linha-pronto')
      await page.getByTestId('voz-acabou').getByRole('button', { name: 'Abrir' }).click()
      await state('pronto')
    } finally {
      await close()
    }
  }
})

test('o leme abrindo: antes de o núcleo responder, com a mensagem já enviada', async () => {
  const { page, close } = await launch({ scale: 2, env: { LEME_DEMO_LENTO_ABRIR: '8' }, until: 'abrindo' })
  try {
    const box = page.getByLabel('mensagem')
    await box.fill('a tabela_pedidos voltou a duplicar linha?')
    await box.press('Enter')
    await expect(page.locator('.mine.held')).toHaveCount(1)
    await page.screenshot({ path: path.join(dir!, 'app-abrindo.png') })
  } finally {
    await close()
  }
})

test('o núcleo religando: a mensagem espera por ele, e a linha abaixo da caixa diz', async () => {
  const demo = demoDir()
  const { page, close } = await launch({ scale: 2, demo, env: { LEME_DEMO_LENTO_ABRIR: '3' } })
  try {
    const box = page.getByLabel('mensagem')
    killCore(demo)
    await expect(page.getByTestId('link')).toHaveText('religando')
    await box.fill('e o webhook?')
    await box.press('Enter')
    await expect(page.locator('.mine.held')).toHaveCount(1)
    await page.screenshot({ path: path.join(dir!, 'app-religando.png') })
  } finally {
    await close()
    await removeDir(demo)
  }
})
