// `LEME_PICTURES=<pasta> npm --prefix app run pictures`: um PNG por tela do app de verdade, headless, com o núcleo do demo
// e escala 2 (.claude/rules/prints.md). Cada tela sai nos dois temas: `<nome>.png` e `<nome>-escuro.png`. Sem
// LEME_PICTURES, não roda. Um pedaço: `-- -g "a memória"`.
import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { double } from './atualizador'
import { afterStep, asks, BYPASS, closed, demoDir, gateLog, github, holdBypass, holdCommand, is, killCore, launch, openRow, order, picture, reads, removeDir, row, say, stuck, tell } from './app'
import { dictionaries } from './dicionarios'
import { seedLongAsk } from './longo'

const dir = process.env.LEME_PICTURES

test.skip(!dir, 'LEME_PICTURES sem valor')

type Shot = { page: Page; demo: string; /** Grava a tela nos dois temas. `now`: sem esperar a conversa parar de crescer. */ take: (name: string, now?: 'agora') => Promise<void> }
type Opts = Omit<NonNullable<Parameters<typeof launch>[0]>, 'demo' | 'scale'> & { /** Antes de abrir o app, na pasta do demo. */ before?: (demo: string) => void | Promise<void> }

/** Um caso: abre o app, monta a cena e tira os prints. */
function scene(title: string, run: (s: Shot) => Promise<void>, { before, ...opts }: Opts = {}) {
  test(title, async () => {
    test.setTimeout(180_000)
    const demo = demoDir()
    try {
      await before?.(demo)
      const { page, close } = await launch({ ...opts, demo, scale: 2 })
      try {
        await run({ page, demo, take: (name, now) => take(page, name, now) })
      } finally {
        await close()
      }
    } finally {
      await removeDir(demo)
    }
  })
}

async function take(page: Page, name: string, now?: 'agora') {
  // A resposta aparece no ritmo de leitura: o print no meio dela sairia cortado.
  let last = ''
  for (let i = 0; i < 40 && !now; i++) {
    const text = await page.locator('.corpo').innerText()
    if (text === last) break
    last = text
    await page.waitForTimeout(400)
  }
  for (const [colorScheme, tail] of [['light', ''], ['dark', '-escuro']] as const) {
    await page.emulateMedia({ colorScheme })
    await page.screenshot({ path: path.join(dir!, `${name}${tail}.png`) })
  }
  await page.emulateMedia({ colorScheme: null })
}

const box = (page: Page) => page.getByLabel('mensagem', { exact: true })
const answered = (page: Page, n: number) => expect(page.locator('.meio').getByTestId('rodape')).toHaveCount(n, { timeout: 30_000 })
const button = (page: Page, id: number, name: RegExp) => page.getByTestId(`proposta-${id}`).getByRole('button', { name })
/** Abre a tela inteira de configurações, numa seção. */
async function settings(page: Page, section?: string) {
  await page.getByRole('button', { name: 'Configurações' }).click()
  await page.getByRole('button', { name: 'Todas as configurações' }).click()
  const dialog = page.getByRole('dialog', { name: 'Configurações' })
  if (section) await dialog.getByRole('navigation').getByRole('button', { name: section, exact: true }).click()
  return dialog
}

const ASK = 'a tabela_pedidos voltou a duplicar linha?'
const THREAD = 'responde no fio do time que a duplicação voltou por outro motivo'

// A conversa.
scene('a resposta', async ({ page, take }) => {
  await say(page, ASK)
  await answered(page, 1)
  await take('app')
})

// A análise acaba depois de outra pergunta: a resposta dela vai para o fim, com o pedido citado.
scene('a resposta que chega depois', async ({ page, demo, take }) => {
  // A análise do demo leva uns 4 s: sem a segurar, numa máquina lenta ela responde antes da segunda mensagem, sem citação.
  const hold = path.join(demo, 'segura-a-analise')
  fs.writeFileSync(hold, '')
  await say(page, 'investiga na loja por que a importação está lenta')
  await answered(page, 1)
  await say(page, ASK)
  await answered(page, 2)
  fs.rmSync(hold)
  await expect(page.getByTestId('cita')).toBeVisible({ timeout: 40_000 })
  await expect(page.locator('.resposta .text').last()).toContainText('medir com o banco de verdade')
  await answered(page, 3)
  await take('resposta-depois')
})

scene('pensando: o passo e a palavra à toa', async ({ page, take }) => {
  await say(page, ASK)
  await expect(page.getByTestId('live')).toContainText('consultou')
  await take('app-pensando', 'agora')
}, { env: { LEME_DEMO_LENTO_PENSAR: '5' } })

scene('pensando ao lado: a conversa com o trabalho que roda', async ({ page, take }) => {
  await say(page, 'começa um trabalho na loja para corrigir a importação')
  const job = row(page, 'trabalho')
  await expect(job.locator('.agora')).toContainText('conferir a chave', { timeout: 30_000 })
  await openRow(job)
  await expect(page.getByTestId('escrevendo')).toContainText('conferir a chave')
  await take('app-pensando-ficha', 'agora')
})

scene('a resposta sendo escrita', async ({ page, take }) => {
  await say(page, ASK)
  await expect(page.getByTestId('partial')).toHaveText(/acme\/loja#12/)
  await take('app-escrevendo', 'agora')
})

// A rede cai no meio da resposta: a que só leu espera a volta, e a que já agiu oferece tentar de novo.
for (const [name, text] of [['rede-no-meio', 'cai no meio: a tabela_pedidos duplicou?'], ['rede-tentar-de-novo', 'cai no meio e guarda o motivo da duplicação']]) {
  scene(name, async ({ page, take }) => {
    await say(page, text)
    await expect(page.getByTestId('sem-rede')).toBeVisible({ timeout: 20_000 })
    await expect(page.locator('.recibo')).toHaveCount(1)
    await take(name)
  })
}

scene('três respostas ao mesmo tempo, e a quarta mensagem na fila', async ({ page, take }) => {
  await say(page, ASK)
  await expect(page.getByRole('button', { name: 'Parar', exact: true })).toBeVisible()
  for (const text of ['e a cotação dos correios, já usa a tabela_fretes?', 'e a importação em lote?', 'qual ficou sendo o prazo de entrega?']) await say(page, text)
  await expect(page.getByTestId('fila')).not.toHaveCount(0)
  await expect(page.getByTestId('partial')).not.toHaveCount(0)
  await page.waitForTimeout(500)
  await take('ao-lado', 'agora')
})

scene('a frente da conversa, e as ligadas a ela', async ({ page, take }) => {
  await say(page, `@pedidos ${ASK}`)
  await answered(page, 1)
  await page.getByTestId('front').click()
  await take('frente')
})

scene('o turno difícil, com os passos abertos', async ({ page, take }) => {
  await say(page, 'me dá a consulta genérica dos pedidos repetidos por chave')
  await answered(page, 1)
  await page.getByTestId('rodape').getByRole('button', { name: /^pensou a fundo/ }).click()
  await take('pensar-fundo')
})

scene('ficar no lugar: a resposta chega fora da vista, e o botão das novas', async ({ page, take }) => {
  await (await settings(page, 'Conversa')).getByLabel('Modo de leitura').selectOption('no-lugar')
  await page.keyboard.press('Escape')
  for (const [i, line] of [ASK, 'e a importação em lote?', 'e o webhook?'].entries()) {
    await say(page, line)
    await answered(page, i + 1)
  }
  await expect(page.getByTestId('novas')).toBeVisible()
  await take('novas')
})

scene('as imagens: na caixa, na conversa e aberta', async ({ page, take }) => {
  await picture(page, 'paste', 'tabela')
  await picture(page, 'drop', 'barras')
  await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(2)
  await box(page).fill('@pedidos as duas linhas repetidas são do mesmo lote?')
  await take('imagens-na-caixa')
  await box(page).press('Enter')
  await answered(page, 1)
  await expect(page.locator('.mine img')).toHaveCount(2)
  await take('imagens-na-conversa')
  await page.locator('.mine .foto').first().click()
  await expect(page.locator('dialog[open]')).toBeVisible()
  await take('imagem-aberta')
})

scene('o que o operador mandou guardar', async ({ page, take }) => {
  await say(page, 'lê as regras da loja e guarda na memória o essencial da consulta de pedidos')
  await expect(page.getByTestId('guardado')).toBeVisible({ timeout: 30_000 })
  await take('memoria-guardada')
})

scene('o pedido que espera uma resposta: a marca na mensagem e a linha na barra', async ({ page, take }) => {
  await say(page, 'olha esse print, o total está cortado')
  await expect(page.locator('[data-testid^="pedido-"]')).toBeVisible({ timeout: 15_000 })
  await take('pedido-espera')
})

scene('o leme abrindo: antes de o núcleo responder, com a mensagem já enviada', async ({ page, take }) => {
  await say(page, ASK)
  await expect(page.locator('.mine.held')).toHaveCount(1)
  await take('app-abrindo', 'agora')
}, { env: { LEME_DEMO_LENTO_ABRIR: '8' }, until: 'abrindo' })

scene('o núcleo religando: a mensagem espera por ele', async ({ page, demo, take }) => {
  killCore(demo)
  await expect(page.getByTestId('link')).toHaveText('religando')
  await say(page, 'e o webhook?')
  await expect(page.locator('.mine.held')).toHaveCount(1)
  await take('app-religando', 'agora')
}, { env: { LEME_DEMO_LENTO_ABRIR: '3' } })

// O app reaberto: a conversa volta com o cartão que espera; e três cartões da véspera, cada um com a idade dele.
scene('o app reaberto, com cartões que esperam', async ({ page, take }) => {
  await expect(page.getByTestId('proposta-3')).toBeVisible()
  await take('app-reaberto')
  await page.clock.setFixedTime(Date.now() + 24 * 3_600_000)
  await page.reload()
  await expect(page.getByTestId('idade')).toHaveText([/^de ontem às /, /^de ontem às /, /^de ontem às /])
  await take('cartoes-esperando')
}, {
  before: async (demo) => {
    const { page, close } = await launch({ demo })
    for (const line of [THREAD, 'mergeia o acme/loja#32', 'cria um card para a dedup da importação']) await say(page, line)
    await expect(page.getByTestId('proposta-3')).toBeVisible()
    await close()
  },
})

// Os cartões.
scene('o cartão de uma mensagem, e a linha em que ele vira', async ({ page, take }) => {
  await say(page, ASK)
  await answered(page, 1)
  await say(page, THREAD)
  await expect(button(page, 1, /^Enviar/)).toBeVisible()
  await take('app-cartao')
  await button(page, 1, /^Enviar/).click()
  await expect(page.getByTestId('proposta-1').getByTestId('conferencia')).toHaveText(/^conferido/)
  await take('cartao-enviado')
})

scene('um cartão corrigido entra no lugar do antigo, e o que perdeu o sentido sai', async ({ page, take }) => {
  await say(page, ASK)
  await answered(page, 1)
  await say(page, THREAD)
  await expect(button(page, 1, /^Enviar/)).toBeVisible()
  await take('troca-antes')
  await say(page, 'na verdade, manda assim: foi a importação, o PR corrige')
  await expect(button(page, 2, /^Enviar/)).toBeVisible()
  await take('troca-depois')
  await say(page, 'já avisei por fora')
  await expect(page.getByTestId('proposta-2').getByRole('button', { name: 'trazer de volta' })).toBeVisible()
  await take('cartao-tirado')
  await page.getByTestId('proposta-2').getByRole('button', { name: 'trazer de volta' }).click()
  await expect(button(page, 2, /^Enviar/)).toBeVisible()
  await reads(page)
  await button(page, 2, /^Enviar/).click()
  await expect(page.getByTestId('proposta-2').getByTestId('decisao')).toContainText('Enviado em')
  await take('cartao-trocado-enviado')
})

scene('o envio com o nome de um canal e o id de outro: o cartão mostra o do id e avisa', async ({ page, take }) => {
  await say(page, 'avisa no canal trocado que o lote voltou')
  await expect(button(page, 1, /^Enviar/)).toBeVisible()
  await take('envio-destino')
})

scene('o cartão de um card: esperando, criando e criado', async ({ page, take }) => {
  await say(page, 'abre um card no quadro da loja para a dedup em lote')
  await expect(button(page, 1, /^Criar/)).toBeVisible()
  await take('card')
  await button(page, 1, /^Trocar quadro/).click()
  await take('card-quadros')
  await button(page, 1, /^acme-loja/).click()
  await button(page, 1, /^Criar/).click()
  await expect(page.getByTestId('cancelar')).toBeVisible()
  await take('cartao-criando')
  await expect(page.getByTestId('decisao')).toContainText('Card criado', { timeout: 30_000 })
  await take('cartao-criado')
}, { env: { LEME_DEMO_LENTO_ANTES: '8', LEME_DEMO_LENTO_LEITOR: '30' } })

scene('o cartão de mexer num card: só mover, com resposta e feito', async ({ page, take }) => {
  await say(page, 'move o card lá')
  await expect(button(page, 1, /^Confirmar/)).toBeVisible()
  await take('mexer-mover')
  await button(page, 1, /^Recusar/).click()
  await say(page, 'dispensa isso e move o card lá')
  await expect(button(page, 2, /^Confirmar/)).toBeVisible()
  await take('mexer')
  await button(page, 2, /^Confirmar/).click()
  await expect(page.getByTestId('proposta-2')).toContainText('Card 12 respondido e foi para Pronto para merge', { timeout: 30_000 })
  await expect(page.locator('.cartao-linha[data-testid="proposta-2"]')).toBeVisible()
  await take('mexer-feito')
})

for (const [what, file, name] of [
  ['falhou antes do portão, com «tentar de novo»', 'recusa', 'cartao-falhou'],
  ['não sei se saiu', 'muda', 'cartao-incerto'],
  ['a ferramenta deu erro depois do portão', 'erro', 'cartao-erro-da-ferramenta'],
] as const)
  scene(`o cartão de ação: ${what}`, async ({ page, take }) => {
    await say(page, 'abre um card no quadro da loja para a dedup em lote')
    await button(page, 1, /^Criar/).click()
    await expect(page.getByTestId('decisao')).toBeVisible({ timeout: 10_000 })
    if (file === 'erro') await page.locator('.tool-text summary').click()
    await take(name)
  }, { before: (demo) => fs.writeFileSync(path.join(demo, file), '') })

scene('melhorar o leme: a reclamação com a foto vira o cartão', async ({ page, take }) => {
  // A foto é a janela do próprio leme, com o que já acabou.
  await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
  await is(row(page, 'trabalho'), 'pronto', 30_000)
  const buffer = await page.screenshot()
  await page.getByTestId('anexar').setInputFiles({ name: 'janela.png', mimeType: 'image/png', buffer })
  await expect(page.getByTestId('na-caixa').locator('img')).toHaveCount(1)
  await say(page, 'isso aqui poderia recolher')
  const card = page.locator('[data-testid^="proposta-"]', { hasText: 'Melhorar o leme' })
  await expect(card.getByTestId('miniatura').locator('img')).toBeVisible()
  await take('melhorar-o-leme')
  await card.getByTestId('ver-tudo').click()
  await card.getByText('o que vai junto').click()
  await take('melhorar-o-leme-tudo')
}, { env: { LEME_DEMO_LEME: '1' } })

scene('o merge: o Enter sozinho avisa, e o nome digitado liga o botão', async ({ page, take }) => {
  await say(page, 'mergeia o acme/loja#32 que o CI ficou verde')
  const go = button(page, 1, /^Fazer merge/)
  await expect(go).toBeDisabled()
  await reads(page)
  await box(page).press('Enter')
  await expect(page.locator('.nota.warn').last()).toBeVisible()
  await page.getByLabel('nome do alvo').fill('acme/loja#32')
  await expect(go).toBeEnabled()
  await take('merge')
})

// Os trabalhos e as pesquisas.
scene('o trabalho: rodando na barra, a pergunta, a resposta e o fim com o PR', async ({ page, take }) => {
  await say(page, 'começa um trabalho na loja para corrigir a importação')
  await expect(row(page, 'trabalho').locator('.agora')).toContainText('conferir a chave', { timeout: 30_000 })
  await expect(page.locator('main')).toContainText('na barra ao lado.')
  await take('trabalho', 'agora')
  const ask = page.locator('[data-testid^="pergunta-"]')
  await expect(ask.getByRole('button', { name: 'Ficar com o primeiro' })).toBeVisible({ timeout: 30_000 })
  await take('pergunta')
  await ask.getByRole('button', { name: 'Abrir' }).click()
  await expect(page.getByTestId('responda')).toBeVisible()
  await take('pergunta-aberta')
  await page.getByRole('button', { name: 'Fechar' }).click()
  await ask.getByRole('button', { name: 'Ficar com o primeiro' }).click()
  await is(row(page, 'trabalho'), 'pronto', 30_000)
  await take('trabalho-pronto')
  await openRow(row(page, 'trabalho'))
  await take('trabalho-aberto')
})

scene('a conversa com o trabalho: as mensagens antes da pausa, e a resposta', async ({ page, take }) => {
  await say(page, 'começa um trabalho nas settings')
  const job = row(page, 'trabalho')
  await expect(job.locator('.agora')).toHaveText('mudando o backend das settings e rodando os testes.', { timeout: 25_000 })
  await openRow(job)
  await tell(page, 'só o backend')
  await tell(page, 'a tela de configurações fica para outro PR')
  await expect(page.getByTestId('ficha').locator('.mine')).toHaveCount(2)
  await take('trabalho-conversa-antes-da-pausa', 'agora')
  await is(job, 'pronto', 40_000)
  await take('trabalho-conversa')
})

scene('o trabalho conferido: o resultado em parte, com o que ficou de fora', async ({ page, take }) => {
  await say(page, 'começa um trabalho para a conferência do fechamento')
  await is(row(page, 'trabalho'), 'pronto em parte', 45_000)
  await take('trabalho-em-parte')
  await page.locator('.meio').getByRole('button', { name: 'Abrir' }).click()
  await take('trabalho-resposta-curta')
})

scene('o trabalho de resposta longa: o resumo e a pergunta dele', async ({ page, take }) => {
  await say(page, 'começa um trabalho para olhar arquivo por arquivo na loja')
  await expect(page.locator('section[data-testid^="bloco-trabalho:"]')).toContainText('Quer que eu olhe também as pastas?', { timeout: 30_000 })
  await take('trabalho-resposta-longa')
})

scene('o trabalho com um passo para depois: a barra diz o que vem, e, parado, o resultado diz que espera', async ({ page, take, demo }) => {
  await say(page, 'começa um trabalho na loja para listar os arquivos da raiz e depois me propõe o resumo')
  await is(row(page, 'trabalho'), 'rodando')
  await afterStep(demo, row(page, 'trabalho'))
  await take('trabalho-passo-depois')
  await openRow(row(page, 'trabalho'))
  await page.getByTestId('ficha').getByRole('button', { name: /^parar/i }).click()
  await page.keyboard.press('Escape')
  await expect(page.locator('[data-testid^="bloco-trabalho:"]')).toContainText('Ficou esperando', { timeout: 20_000 })
  await take('trabalho-passo-esperando')
})

scene('a proposta em três partes: a próxima etapa no botão, que começa só ela', async ({ page, take }) => {
  await say(page, 'começa um trabalho para a proposta do prazo de entrega e leva até o merge')
  const next = page.getByRole('button', { name: 'Começar a próxima: Mostrar o prazo de entrega no resumo do pedido' })
  await expect(next).toBeVisible({ timeout: 45_000 })
  await take('trabalho-proxima-etapa')
  await page.locator('.meio').getByRole('button', { name: 'Abrir' }).click()
  const sheet = page.getByTestId('ficha')
  await expect(sheet.getByRole('button', { name: /^Começar a próxima/ })).toBeVisible()
  await take('ficha-proxima-etapa')
  await sheet.getByRole('button', { name: 'Fechar' }).click()
  await next.click()
  await expect(next).toHaveCount(0, { timeout: 20_000 })
  await expect(page.getByText('começou num trabalho novo')).toBeVisible()
  await take('trabalho-etapa-comecada')
})

scene('a pasta fechada no clique da próxima etapa: o cartão que a libera', async ({ page, demo, take }) => {
  await say(page, 'começa um trabalho para a proposta do prazo de entrega e leva até o merge')
  const next = page.getByRole('button', { name: 'Começar a próxima: Mostrar o prazo de entrega no resumo do pedido' })
  await expect(next).toBeVisible({ timeout: 45_000 })
  closed(demo)
  await next.click()
  await expect(page.locator('[data-testid^="proposta-"]')).toContainText('Liberar deixa o leme trabalhar', { timeout: 20_000 })
  await take('trabalho-etapa-pasta')
})

scene('parar um trabalho: a conversa mostra só o que aconteceu', async ({ page, take }) => {
  await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
  const job = row(page, 'trabalho')
  await is(job, 'rodando')
  await job.hover()
  await job.getByRole('button', { name: /^parar / }).click()
  await expect(page.locator('.nota').filter({ hasText: 'parei «listar a raiz»' })).toBeVisible()
  await is(job, 'parado')
  await take('parar-clique')
})

scene('o trabalho em parte, com o que o leme segurou e um clique libera', async ({ page, demo, take }) => {
  await say(page, 'começa um trabalho para a conferência do fechamento')
  const dir = path.join(demo, 'data/tarefas')
  const log = () => fs.existsSync(dir) && fs.readdirSync(dir).find((f) => f.endsWith('.portao.log'))
  await expect.poll(log, { timeout: 20_000 }).toBeTruthy()
  // A recusa do portão, como ele a grava quando o trabalho tenta.
  const held = { vez: 1, tool: 'Bash', falta: { acao: 'deploy', alvo: 'acme/loja@homologação' }, erro: '' }
  fs.appendFileSync(path.join(dir, log() as string), JSON.stringify(held) + '\n')
  await is(row(page, 'trabalho'), 'pronto em parte', 45_000)
  await expect(page.getByText('Liberar o deploy de acme/loja em homologação')).toBeVisible()
  await take('trabalho-segurado')
  // Na ficha, o aviso vem na resposta dele: a lista não o repete.
  await page.locator('.meio').getByRole('button', { name: 'Abrir' }).click()
  const sheet = page.getByTestId('ficha')
  await expect(sheet.getByText('O leme segurou')).toBeVisible()
  await expect(sheet.getByText('Liberar o deploy de acme/loja em homologação')).toHaveCount(0)
  await take('ficha-segurado')
})

scene('o trabalho que só espera a aprovação: um clique faz o merge com bypass', async ({ page, demo, take }) => {
  await say(page, 'começa um trabalho para a conferência do fechamento')
  holdBypass(demo, await gateLog(demo))
  await is(row(page, 'trabalho'), 'pronto em parte', 45_000)
  await expect(page.getByRole('button', { name: BYPASS })).toBeVisible()
  await take('trabalho-bypass')
})

scene('o trabalho que o leme não sabe conferir: o botão mostra o comando inteiro', async ({ page, demo, take }) => {
  await say(page, 'começa um trabalho para a conferência do fechamento')
  holdCommand(demo, await gateLog(demo))
  await is(row(page, 'trabalho'), 'pronto em parte', 45_000)
  await expect(page.getByRole('button', { name: /gh variable set AMBIENTE/ })).toBeVisible()
  await take('trabalho-comando')
})

scene('a pergunta no fim de uma mensagem longa', async ({ page, demo, take }) => {
  seedLongAsk(demo)
  await expect(asks(page)).toHaveCount(1, { timeout: 20_000 })
  await expect(page.locator('[data-testid^="pergunta-"] .q')).toBeVisible()
  await take('trabalho-pergunta-longa')
})

for (const [what, before, name] of [
  ['a pasta fechada', closed, 'cartao-liberar'],
  ['parado antes de começar', stuck, 'trabalho-nao-comecou'],
] as const)
  scene(`o trabalho que não começou: ${what}`, async ({ page, take }) => {
    await say(page, 'começa um trabalho na loja para contar os arquivos da raiz')
    await expect(page.locator('.column').locator('[data-testid^="proposta-"], [data-testid^="pergunta-"]')).toBeVisible({ timeout: 20_000 })
    await answered(page, 1)
    await take(name)
  }, { before })

scene('a resposta que não chegou ao trabalho: a pergunta reaberta, com o motivo', async ({ page, demo, take }) => {
  await say(page, 'começa um trabalho na loja para conferir a raiz')
  const ask = page.locator('[data-testid^="pergunta-"]')
  await expect(ask.getByRole('button', { name: 'Só as visíveis' })).toBeVisible({ timeout: 20_000 })
  // Sem a pasta do repositório, ele não acorda.
  fs.renameSync(path.join(demo, 'loja'), path.join(demo, 'loja-fora'))
  await ask.getByRole('button', { name: 'Só as visíveis' }).click()
  await expect(ask.locator('.perdida')).toBeVisible({ timeout: 20_000 })
  await take('pergunta-nao-chegou')
})

scene('a pesquisa: rodando na barra, pronta, e a conversa dela', async ({ page, take }) => {
  await say(page, '/fundo por que a tabela_pedidos duplica no lote?')
  const task = row(page, 'pesquisa')
  await expect(task.locator('.agora')).toContainText(/Vou procurar|Agora vou comparar/, { timeout: 20_000 })
  await expect(task.getByTestId('fontes')).toBeVisible({ timeout: 20_000 })
  await take('pesquisa-rodando', 'agora')
  await is(task, 'pronto', 30_000)
  await take('pesquisa-pronta')
  await openRow(task)
  await tell(page, 'e o webhook, precisa mudar também?')
  await expect(page.getByTestId('ficha').getByTestId('rodape')).toHaveCount(1, { timeout: 30_000 })
  await take('conversa-da-tarefa')
})

scene('a pesquisa sem conclusão: onde parou', async ({ page, take }) => {
  await say(page, '/fundo a remoção de 09/12 está na release?')
  await is(row(page, 'pesquisa'), 'sem conclusão', 30_000)
  await take('pesquisa-sem-conclusao')
})

scene('a análise na pasta: rodando, e as duas na barra', async ({ page, take }) => {
  await say(page, 'investiga na loja por que o webhook repete')
  await expect(page.getByTestId('grupo-rodando').locator('[data-testid^="analise-"]').first()).toBeVisible({ timeout: 20_000 })
  await take('analise-rodando', 'agora')
  await answered(page, 2)
  await say(page, 'investiga na loja por que a importação em lote está lenta')
  await answered(page, 4)
  await page.getByTestId('lateral').locator('article', { hasText: 'webhook repetido' }).locator('.cobre').click()
  await take('analise')
}, {
  before: (demo) => {
    fs.mkdirSync(path.join(demo, 'config'), { recursive: true })
    fs.writeFileSync(path.join(demo, 'config', 'app.toml'), '[sessions]\nmax_alive = 1\n')
  },
})

// O dia: cheio, os PRs, o resumo e a agenda.
scene('o dia cheio: a barra, larga e na janela estreita', async ({ page, take }) => {
  await expect(page.getByText(/Atualizo a fixture do teste/).first()).toBeVisible({ timeout: 20_000 })
  await expect(page.getByTestId('porta-prs')).toHaveText('Pull requests32')
  await take('dia-cheio')
  await page.keyboard.press('Control+b')
  await take('barra-larga')
  await page.keyboard.press('Control+b')
  // O `setViewportSize` voltaria à escala 1.
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('Emulation.setDeviceMetricsOverride', { width: 900, height: 800, deviceScaleFactor: 2, mobile: false })
  await take('barra-estreita')
}, { env: { LEME_DEMO_DIA: 'cheio' } })

for (const [prs, name] of [['entrou', 'prs'], ['muitos', 'prs-muitos']] as const)
  scene(`os PRs que esperam você (${prs})`, async ({ page, take }) => {
    await page.getByTestId('porta-prs').click()
    await expect(page.getByTestId('painel-prs')).toBeVisible()
    await take(name)
  }, { env: { LEME_DEMO_PRS: prs } })

scene('o cartão do dia, ao abrir', async ({ page, take }) => {
  await expect(page.getByTestId('dia')).toBeVisible({ timeout: 20_000 })
  await take('resumo')
}, { env: { LEME_DEMO_RESUMO: '1', LEME_DEMO_DIA: 'cheio' } })

scene('o primeiro uso: as pastas, e a conversa depois delas', async ({ page, take }) => {
  await expect(page.getByTestId('primeiro-uso')).toBeVisible()
  await take('primeiro-uso')
  await page.getByRole('button', { name: /^Começar com/ }).click()
  await expect(page.getByTestId('comecou')).toBeVisible({ timeout: 20_000 })
  await take('primeiro-uso-comecou')
}, { env: { LEME_DEMO_PRIMEIRO: '1' } })

scene('a agenda: as ordens na barra e a novidade que virou resultado', async ({ page, take }) => {
  for (const [i, line] of [
    'me lembra de conferir a versão no ar daqui a uma hora',
    'de 15 em 15 minutos, confere a versão no ar e me chama quando subir',
    'toda segunda às 9h, os meus PRs abertos há mais de 3 dias',
    'a cada 30 min, confere se o acme/loja#91 foi mergeado e me chama',
  ].entries()) {
    await say(page, line)
    await answered(page, i + 1)
  }
  await expect(page.getByTestId('grupo-terminado').locator('.item', { hasText: 'merge do #91' })).toBeVisible({ timeout: 20_000 })
  await take('agenda')
})

scene('a agenda na conversa: o que passou com o leme fechado, e o lembrete na hora', async ({ page, demo, take }) => {
  await say(page, 'toda segunda às 9h, os meus PRs abertos há mais de 3 dias')
  await answered(page, 1)
  await say(page, 'o que está agendado?')
  await answered(page, 2)
  order(demo, { id: 'agenda:agora', kind: 'lembrete', title: 'conferir a versão no ar', next: Date.now() + 1000 })
  await expect(page.locator('.event.lembrete')).toBeVisible({ timeout: 10_000 })
  await take('agenda-conversa')
  order(demo, { id: 'agenda:espera', kind: 'espera', title: 'protótipo do card 12', target: 'card 12', next: Date.now() + 1000 })
  await expect(page.locator('.event.espera')).toBeVisible({ timeout: 15_000 })
  await take('agenda-espera')
}, { before: (demo) => order(demo, { id: 'agenda:passou', kind: 'lembrete', title: 'revisar o PR do frete', next: Date.now() - 10 * 60_000 }) })

// A memória, aberta pelo «lembrou 5» da resposta.
scene('a memória: o que pesou, o que mais se sabe, o cartão de uma frente e a busca', async ({ page, take }) => {
  await say(page, ASK)
  await answered(page, 1)
  await page.getByTestId('lembrou').click()
  const panel = page.getByTestId('memoria')
  await panel.getByTestId('fato-2').getByRole('button', { name: 'Não vale mais' }).click()
  await expect(panel.getByTestId('fato-2')).toHaveClass(/fora/)
  await take('memoria')
  await panel.locator('summary', { hasText: 'Frentes' }).click()
  await panel.getByTestId('frente-pedidos').locator('summary').click()
  await panel.getByTestId('frente-pedidos').getByRole('button', { name: 'Editar o cartão' }).click()
  await panel.getByTestId('frente-pedidos').scrollIntoViewIfNeeded()
  await take('memoria-cartao')
  await panel.getByTestId('frente-pedidos').getByRole('button', { name: 'Cancelar' }).click()
  await panel.getByLabel('Buscar na memória').fill('pr:215')
  await expect(panel.getByTestId('trecho-demo-4')).toBeVisible()
  await take('memoria-busca')
})

scene('a janelinha de atualização: em dia, com versão nova, baixando e pronta', async ({ page, demo, take }) => {
  const { emit, calls } = double(demo)
  await expect.poll(calls).toContain('procurar true true')
  emit('update-not-available')
  await settings(page, 'Sobre')
  await page.getByTestId('abrir-atualizacao').click()
  const dialog = page.getByTestId('janela-atualizacao')
  await expect(dialog).toHaveAttribute('data-step', 'em-dia')
  await take('atualizacao-em-dia')
  await dialog.getByRole('switch', { name: 'Atualizar sozinho' }).uncheck()
  await expect.poll(calls).toContain('chaves false false')
  const releaseNotes = '<h2>O que mudou para quem usa</h2>\n<ul>\n<li><strong>Uma janelinha de atualização</strong> dentro do leme.</li>\n<li>A chave «Atualizar sozinho».</li>\n</ul>'
  emit('update-available', { version: '0.9.0', releaseNotes })
  await expect(dialog).toHaveAttribute('data-step', 'disponivel')
  await take('atualizacao-disponivel')
  await dialog.locator('button.primary').click()
  emit('download-progress', { percent: 62 })
  await expect(dialog.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '62')
  await take('atualizacao-baixando')
  emit('update-downloaded', { version: '0.9.0', releaseNotes })
  await dialog.getByRole('button', { name: 'Fechar' }).click()
  await page.keyboard.press('Escape')
  await say(page, 'começa um trabalho na loja para listar os arquivos da raiz')
  await expect(row(page, 'trabalho')).toHaveCount(1)
  await take('atualizacao-barra')
  await page.getByTestId('versao-nova').click()
  await expect(dialog.getByTestId('em-andamento')).toBeVisible()
  await take('atualizacao-pronta')
}, { before: (demo) => void double(demo) })

// As configurações: o painel, e a tela inteira, uma seção por print.
test('as configurações', async () => {
  test.setTimeout(180_000)
  const local = await dictionaries()
  const { page, close } = await launch({ scale: 2, env: { XDG_SESSION_TYPE: 'x11', ...local.env } })
  try {
    await say(page, ASK)
    await answered(page, 1)
    await page.getByRole('button', { name: 'Configurações' }).click()
    await take(page, 'configuracoes')
    await page.keyboard.press('Escape')
    const dialog = await settings(page)
    for (const [name, file] of [['Aparência', 'aparencia'], ['Conversa', 'conversa'], ['Leitura', 'leitura'], ['Editor', 'editor'], ['Sons', 'sons'], ['Voz', 'voz'], ['Notificações', 'notificacoes'], ['Agenda', 'agenda'], ['Regras', 'regras'], ['Atalho', 'atalho'], ['Sobre', 'sobre']]) {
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
      await take(page, `configuracoes-${file}`)
    }
  } finally {
    await close()
    local.close()
  }
})

// No Wayland, o leme não ouve o teclado: a configuração diz como ligar a tecla pelo sistema.
if (process.platform !== 'win32')
  scene('o atalho no Wayland', async ({ page, take }) => {
    const dialog = await settings(page, 'Atalho')
    await expect(dialog.getByTestId('atalho-como')).toBeVisible()
    await take('configuracoes-atalho-wayland')
  }, { env: { XDG_SESSION_TYPE: 'wayland' } })

// A voz: o cartão do motor em cada estado (o demo começa sem ele, e a primeira tentativa de baixar falha no meio).
scene('voz: o cartão do motor, em cada estado', async ({ page, take }) => {
  const card = page.getByTestId('modal-voz')
  const state = (s: string) => expect(card).toHaveAttribute('data-state', s, { timeout: 30_000 })
  await page.getByTestId('mic').click()
  await state('ausente')
  await take('voz-motor')
  await card.getByRole('button', { name: 'Baixar e instalar' }).click()
  await expect.poll(async () => Number(await card.getByRole('progressbar').getAttribute('aria-valuenow'))).toBeGreaterThan(60)
  await take('voz-motor-baixando', 'agora')
  await state('falhou')
  await take('voz-motor-falhou')
  await card.getByRole('button', { name: 'Tentar de novo' }).click()
  await state('pronto')
  await take('voz-motor-pronto')
}, { env: { LEME_DEMO_VOZ: 'falha' } })

scene('voz: gravando', async ({ page, take }) => {
  await page.addInitScript(() => {
    const getUserMedia = async () => {
      const ctx = new AudioContext()
      const tone = ctx.createOscillator()
      const out = ctx.createMediaStreamDestination()
      tone.connect(out)
      tone.start()
      return out.stream
    }
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } })
  })
  await page.reload()
  await expect(page.getByTestId('link')).toHaveText('ligado')
  await page.getByTestId('mic').click()
  await expect(page.getByTestId('gravando')).toBeVisible()
  await page.waitForTimeout(1150)
  await take('voz-gravando', 'agora')
  // Um tom contínuo não é fala: o aviso sai em cima da caixa.
  await page.getByTestId('transcrever').click()
  await expect(page.getByTestId('erro-voz')).toBeVisible()
  await take('voz-sem-fala')
})

scene('publicar a versão: o cartão, a linha que anda e a falha', async ({ page, demo, take }) => {
  await say(page, 'publica a versão nova')
  const card = page.getByTestId('proposta-1')
  await expect(card.locator('header')).toContainText('Publicar a versão', { timeout: 15_000 })
  await take('publicar-cartao')
  await card.getByRole('button', { name: /^Publicar/ }).click()
  await expect(row(page, 'versao')).toContainText('gerando os pacotes')
  await take('publicar-andando', 'agora')
  github(demo, 'actions/workflows/release.yml/runs?branch=v0.8.0&event=push&per_page=1', { workflow_runs: [{ id: 7, status: 'completed', conclusion: 'failure', run_attempt: 2, html_url: 'https://github.com/acme/leme/actions/runs/7' }] })
  github(demo, 'actions/runs/7/jobs', { jobs: [{ name: 'package-linux', conclusion: 'failure' }] })
  await expect(page.locator('main')).toContainText('não saiu', { timeout: 15_000 })
  await take('publicar-falha')
}, { env: { LEME_DEMO_LEME: '1' } })
