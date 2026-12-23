// Os cenários que faltavam no protótipo de 16/12. Mesmo motor, mesmos dados inventados.
import { find, passo, plan, prop, Script, type Dest, type Fact, type Scene, type World } from './engine'

const antes = (w: World, frente: string, pergunta: string, resposta: string) => {
  w.frente = frente
  w.items.push(
    { k: 'mine', id: 'a-m', text: pergunta },
    { k: 'route', id: 'a-r', frente, why: 'continua' },
    { k: 'think', id: 'a-th', frente, start: -10, end: -8, lines: [], sum: 'lembrou 1', cost: 'US$ 0,018' },
    { k: 'text', id: 'a-t', frente, text: resposta, start: -8, dur: 1 },
  )
}
const dest = (w: World, id: string, d: Partial<Dest>) => {
  const m = find<'mine'>(w, id)
  if (m) m.dest = { say: '', ...m.dest, ...d }
}

// ---- várias mensagens seguidas ---------------------------------------------------------------

function varias(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'muda o frete grátis pra acima de 200')
    .task(1.4, { id: 'w1', kind: 'trabalho', title: 'Frete grátis acima de R$ 200', short: 'Frete grátis a partir de 200', words: 'muda o frete grátis pra acima de 200', frente: 'fretes', place: 'acme/loja', steps: plan('Achar a regra', 'Trocar o valor', 'Testar', 'Abrir o PR'), progress: 0.05, now: 'Procuro a regra do frete grátis.' })
    .at(1.4, (w) => dest(w, 'm1', { say: 'virou trabalho', task: 'w1' }))
    .say(2.8, 'm2', 'e exporta os pedidos em csv com data e total', { typing: 0.7 })
    .task(3.2, { id: 'w2', kind: 'trabalho', title: 'Exportar pedidos em CSV: data e total', short: 'Export: data e total', words: 'exporta os pedidos em csv com data e total', frente: 'pedidos', place: 'acme/admin', steps: plan('Ler a lista de pedidos', 'Escrever o export', 'Testar', 'Abrir o PR'), progress: 0.05, now: 'Leio a lista de pedidos do admin.' })
    .at(3.2, (w) => dest(w, 'm2', { say: 'virou trabalho', task: 'w2' }))
    .stepTo(3.6, 'w1', 1, 'Troco o valor em src/frete/gratis.rb.', 0.3)
    .say(4.6, 'm3', 'na verdade é 150', { typing: 0.5 })
    .upd(5, 'w1', (t, w) => {
      Object.assign(t, { title: 'Frete grátis acima de R$ 150', short: 'Frete grátis a partir de 150', words: 'muda o frete grátis pra acima de 150', now: 'Troquei 200 por 150.', progress: 0.42 })
      dest(w, 'm3', { say: 'corrigiu o frete grátis: 200 → 150', task: 'w1' })
    })
    .at(5.6, (w) => void (w.attached = ['carrinho']))
    .say(6.6, 'm4', 'o total tá cortado no celular', { typing: 0.6, images: ['carrinho'] })
    .task(7, { id: 'w3', kind: 'trabalho', title: 'Total cortado no celular', short: 'Total cortado no celular', words: 'o total tá cortado no celular', frente: 'geral', place: 'acme/loja', steps: plan('Reproduzir no celular', 'Corrigir a largura', 'Testar', 'Abrir o PR'), progress: 0.05, now: 'Reproduzo o carrinho em 360 px.' })
    .at(7, (w) => dest(w, 'm4', { say: 'virou trabalho', task: 'w3' }))
    .stepTo(7.4, 'w2', 1, 'Escrevo o export com data e total.', 0.35)
    .at(7.8, (w) => void (w.attached = ['resumo']))
    .say(8.4, 'm5', 'aqui tb', { typing: 0.3, images: ['resumo'] })
    .upd(8.8, 'w3', (t, w) => {
      Object.assign(t, { title: 'Total cortado no celular, em 2 telas', short: 'Total cortado em 2 telas', now: 'Acrescentei o resumo do pedido.', progress: 0.22 })
      dest(w, 'm5', { say: 'juntou no total cortado', task: 'w3' })
    })
    .stepTo(9.2, 'w1', 2, 'Rodo os testes do frete.', 0.7)
    .say(10.2, 'm6', 'o export tem que ter o nome do cliente tb', { typing: 0.7 })
    .upd(10.6, 'w2', (t, w) => {
      Object.assign(t, { title: 'Exportar pedidos em CSV: data, total e cliente', short: 'Export: data, total e cliente', now: 'Acrescento a coluna do cliente.', progress: 0.5 })
      dest(w, 'm6', { say: 'juntou no export', task: 'w2' })
    })
    .say(12, 'm7', 'quanto vendemos ontem?', { typing: 0.6 })
    .think(12.2, 'th7', 'pedidos', [[0.2, 'somando a tabela_pedidos de ontem']], 13, 'consultou 1 tabela', 'US$ 0,012')
    .stream(13.1, 't7', 'pedidos', '**R$ 48.210**, em 312 pedidos.', 0.8)
    .at(13.9, (w) => dest(w, 'm7', { say: 'respondida', done: true }))
    .stepTo(13.4, 'w3', 1, 'Corrijo a largura da coluna do total.', 0.5)
    .say(15, 'm8', 'me lembra de olhar o estoque às 17h', { typing: 0.6 })
    .at(15.4, (w) => dest(w, 'm8', { say: 'lembrete hoje às 17:00', done: true }))
    .upd(16, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', progress: 1, end: 16, now: undefined, summary: 'O frete é grátis a partir de R$ 150. Os 21 testes passam e o acme/loja#94 está aberto.', cost: 'US$ 0,31' })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
    .say(17.4, 'm9', 'avisa no #loja que o frete mudou', { typing: 0.6 })
    .propose(18, { id: 'c1', tier: 'T2', kind: 'envio', title: 'Enviar no Slack', to: '#loja', text: 'O frete grátis agora vale a partir de R$ 150.', gate: 'envio', verb: ['Enviar', 'Enviando', 'Enviado'] })
    .at(18, (w) => dest(w, 'm9', { say: 'espera você', card: 'c1' }))
    .upd(19, 'w2', (t, w) => {
      Object.assign(t, { state: 'atenção', now: 'esperando você', progress: 0.62, question: { text: 'A data do export é a do pedido ou a do pagamento?', options: ['Do pedido', 'Do pagamento'] } })
      w.items.push({ k: 'ask', id: 'q2', task: 'w2' })
    })
    .gate(20.4, 'pergunta', { answer: 'Do pedido' }, 'responda ao export')
    .gate(20.6, 'envio', { action: 'enviar' }, 'envie o aviso (Enter) ou recuse')
    .on('pergunta', 0.1, (w, c) => {
      const t = w.tasks.w2
      t.question!.answer = c.choice('pergunta').answer
      Object.assign(t, { state: 'rodando', now: `Uso a data ${t.question!.answer.toLowerCase()}.`, progress: 0.7 })
    })
    .on('pergunta', 1.8, (w) => (passo(w.tasks.w2, 2), void Object.assign(w.tasks.w2, { now: 'Rodo os testes do export.', progress: 0.84 })))
    .on('envio', 1, (w, c) => {
      const p = prop(w, 'c1')!
      if (c.choice('envio').text) p.text = c.choice('envio').text
      if (c.choice('envio').action === 'recusar') {
        Object.assign(p, { status: 'recusado', result: 'recusado · nada foi enviado' })
        return dest(w, 'm9', { say: 'recusado por você', done: true, card: undefined })
      }
      Object.assign(p, { status: 'rodando', result: 'enviando…' })
    })
    .on('envio', 2.2, (w, c) => {
      if (c.choice('envio').action === 'recusar') return
      Object.assign(prop(w, 'c1')!, { status: 'feito', result: 'enviado e conferido no canal ✓' })
      dest(w, 'm9', { say: 'enviado no #loja', done: true })
    })
    .stepTo(22, 'w3', 2, 'Testo as duas telas em 360 px.', 0.8)
    .upd(23.8, 'w3', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', progress: 1, end: 23.8, now: undefined, summary: 'O total cabe nas duas telas a partir de 320 px. O acme/loja#95 está aberto.', cost: 'US$ 0,27' })
      w.items.push({ k: 'event', id: 'e3', task: 'w3', line: 'trabalho terminou' })
    })
    .upd(25.4, 'w2', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', progress: 1, end: 25.4, now: undefined, summary: 'O export sai com data, total e cliente. O acme/admin#36 está aberto.', cost: 'US$ 0,35' })
      w.items.push({ k: 'event', id: 'e2', task: 'w2', line: 'trabalho terminou' })
    })
  return {
    key: 'varias',
    name: 'Várias mensagens seguidas',
    what: 'Nove mensagens sem esperar resposta. Uma corrige a outra, duas se juntam num trabalho, e cada uma mostra onde foi parar.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 27.5,
    shots: [[5.4, 'corrige'], [11, 'juntou'], [20, 'espera'], [27.5, 'tudo-pronto']],
  }
}

// ---- ditar e baixar o motor de voz ------------------------------------------------------------

const FALA = 'confere se o frete grátis já vale no aplicativo e me avisa se não valer'

function ditar(): Scene {
  const s = new Script()
  s.gate(1.2, 'mic', {}, 'clique no microfone')
    .at(1.3, (w) => void (w.voice = { state: 'precisa', start: 1.3, p: 0 }))
    .gate(3.2, 'baixar', {}, 'clique em «Baixar e instalar»')
  const T = 3.3
  for (let i = 0; i <= 44; i++) s.at(T + i * 0.11, (w) => void (w.voice = { state: 'baixando', start: T, p: i / 44 }))
  s.at(8.3, (w) => void (w.voice = { state: 'instalando', start: 8.3, p: 1 }))
    .at(9.8, (w) => void (w.voice = { state: 'pronto', start: 9.8, p: 1 }))
    .gate(11, 'gravar', {}, 'clique em «Gravar agora»')
    .at(11.1, (w) => void (w.voice = { state: 'gravando', start: 11.1, p: 0 }))
    .gate(15, 'transcrever', {}, 'clique em «Transcrever»')
    .at(15.1, (w) => void (w.voice = { state: 'transcrevendo', start: 15.1, p: 0 }))
  const palavras = FALA.split(' ')
  palavras.forEach((_, i) =>
    s.at(16 + i * 0.13, (w) => {
      w.voice = null
      w.composer = palavras.slice(0, i + 1).join(' ')
    }),
  )
  s.gate(18.6, 'mandar', {}, 'envie a mensagem (Enter)')
    .at(18.7, (w) => {
      w.composer = ''
      w.items.push({ k: 'mine', id: 'm1', text: FALA, spoken: true })
    })
    .think(18.9, 'th1', 'fretes', [[0.3, 'conferindo o deploy da tarde']], 20, 'conferiu 1 PR', 'US$ 0,014')
    .stream(20.1, 't1', 'fretes', 'Já vale, desde as 14:10. No aplicativo e no site.', 1.2)
  return {
    key: 'ditar',
    name: 'Ditar uma mensagem',
    what: 'O microfone pela primeira vez: baixa o motor de voz, grava com a onda, e a transcrição chega na caixa para conferir antes de enviar.',
    init: (w) => antes(w, 'fretes', 'a regra nova do frete entrou?', 'Entrou no deploy da tarde.'),
    events: s.build(),
    end: 22,
    shots: [[2.4, 'modal'], [6, 'baixando'], [13.6, 'gravando'], [18, 'transcrito']],
  }
}

// ---- pronto em parte --------------------------------------------------------------------------

function parte(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'atualiza o texto do rodapé nas 4 lojas')
    .route(1.3, 'r1', 'geral', 'pelas lojas')
    .think(1.4, 'th1', 'geral', [[0.3, 'as 4 lojas ficam em 4 pastas do acme/lojas']], 2.2, 'subiu 1 trabalho', 'US$ 0,017')
    .stream(2.3, 't1', 'geral', 'Vou trocar nas quatro e abrir um PR.', 0.8)
    .task(2.5, { id: 'w1', kind: 'trabalho', title: 'Texto do rodapé nas 4 lojas', short: 'Rodapé nas 4 lojas', words: 'atualiza o texto do rodapé nas 4 lojas', frente: 'geral', place: 'acme/lojas', steps: plan('Loja Centro', 'Loja Norte', 'Loja Sul', 'Loja Online', 'Abrir o PR'), progress: 0.05, now: 'Abro a pasta da loja Centro.', diff: [] })
    .stepTo(3, 'w1', 0, 'Troco o texto na loja Centro.', 0.1)
    .stepTo(4.4, 'w1', 1, 'Centro pronta. Agora a Norte.', 0.3)
    .upd(4.5, 'w1', (t) => void t.diff!.push({ file: 'centro/rodape.html', add: 2, del: 2 }))
    .stepTo(5.8, 'w1', 2, 'Norte pronta. Agora a Sul.', 0.5)
    .upd(5.9, 'w1', (t) => void t.diff!.push({ file: 'norte/rodape.html', add: 2, del: 2 }))
    .upd(7.2, 'w1', (t) => {
      t.steps[2] = { ...t.steps[2], state: 'falhou', note: 'o rodapé é uma imagem' }
      t.steps[3].state = 'agora'
      Object.assign(t, { now: 'A Sul fica para depois. Sigo com a Online.', progress: 0.68 })
    })
    .upd(8.8, 'w1', (t) => {
      t.steps[3].state = 'feito'
      t.steps[4].state = 'agora'
      t.diff!.push({ file: 'online/rodape.html', add: 2, del: 2 })
      Object.assign(t, { now: 'Abro o PR com as três.', progress: 0.88 })
    })
    .upd(10.2, 'w1', (t, w) => {
      t.steps[4].state = 'feito'
      Object.assign(t, {
        state: 'parte', end: 10.2, now: undefined, progress: 0.75, cost: 'US$ 0,44',
        summary: 'Três das quatro lojas estão no acme/lojas#12. Falta a Sul: o rodapé dela é uma imagem.',
        parts: [
          { label: 'Loja Centro', ok: true },
          { label: 'Loja Norte', ok: true },
          { label: 'Loja Online', ok: true },
          { label: 'Loja Sul', ok: false, note: 'o rodapé é uma imagem' },
        ],
      })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou em parte' })
    })
    .gate(12, 'falta', { action: 'texto' }, 'diga o que fazer com a loja Sul')
    .on('falta', 0.1, (w, c) => {
      const t = w.tasks.w1
      if (c.choice('falta').action === 'deixar') {
        t.parts![3].note = 'fica como está'
        t.steps[2].note = 'fica como está'
        return void Object.assign(t, { state: 'feito', summary: 'Três lojas no acme/lojas#12. A Sul fica como está.' })
      }
      t.steps[2] = { label: 'Loja Sul', state: 'agora' }
      Object.assign(t, { state: 'rodando', end: undefined, start: w.at - 10, now: 'Troco a imagem da Sul por texto.', progress: 0.8 })
      w.items = w.items.filter((x) => x.id !== 'e1')
    })
    .on('falta', 2, (w, c) => void (c.choice('falta').action !== 'deixar' && Object.assign(w.tasks.w1, { now: 'Confiro a Sul no celular.', progress: 0.92 })))
    .on('falta', 3.8, (w, c) => {
      if (c.choice('falta').action === 'deixar') return
      const t = w.tasks.w1
      t.steps.forEach((x) => (x.state = 'feito'))
      t.parts![3] = { label: 'Loja Sul', ok: true }
      t.diff!.push({ file: 'sul/rodape.html', add: 9, del: 3 })
      Object.assign(t, { state: 'pronto', end: w.at, progress: 1, now: undefined, summary: 'As quatro lojas estão no acme/lojas#12.' })
      w.items.push({ k: 'event', id: 'e2', task: 'w1', line: 'trabalho terminou' })
    })
  return {
    key: 'parte',
    name: 'Pronto em parte',
    what: 'Três das quatro lojas saíram. O cartão diz o que falta, por quê, e o que se pode fazer com isso.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 17.5,
    shots: [[6.4, 'rodando'], [11.4, 'em-parte'], [17.5, 'completo']],
  }
}

// ---- liberar uma pasta ------------------------------------------------------------------------

function pasta(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'o estoque do site bate com o da planilha?')
    .route(1.3, 'r1', 'geral', 'pelo estoque')
    .think(1.4, 'th1', 'geral', [[0.3, 'achei a planilha em ~/planilhas/estoque, fora das pastas que eu leio']], 2.6, 'procurou 1 planilha', 'US$ 0,011')
    .stream(2.7, 't1', 'geral', 'A planilha está numa pasta que ainda não posso ler.', 0.8)
    .propose(3.6, {
      id: 'c1', tier: 'T2', kind: 'pasta', title: 'Liberar uma pasta', to: '~/planilhas/estoque', gate: 'pasta',
      text: '3 arquivos, o último de hoje. Só leitura: nada é mudado ali.',
      options: ['Liberar', 'Só desta vez', 'Não'],
    })
    .gate(6, 'pasta', { answer: 'Liberar' }, 'libere a pasta ou não')
    .at(6.1, (w, c) => {
      const p = prop(w, 'c1')!
      const a = c.choice('pasta').answer
      p.chosen = a
      Object.assign(p, a === 'Não' ? { status: 'recusado', result: 'a pasta continua fechada' } : { status: 'feito', result: a === 'Só desta vez' ? 'liberada só desta vez' : 'liberada para leitura' })
    })
    .think(6.8, 'th2', 'geral', [[0.4, 'lendo a planilha de hoje'], [1.2, 'comparando 214 produtos com o site']], 9, 'leu 1 planilha · comparou 214 produtos', 'US$ 0,028')
    .at(9.1, (w, c) => {
      const no = c.choice('pasta').answer === 'Não'
      w.items.push({ k: 'text', id: 't2', frente: 'geral', start: 9.1, dur: 2, text: no ? 'Sem a planilha, só vejo o lado do site: 214 produtos com estoque. Se quiser comparar, cole aqui as linhas que importam.' : 'Bate em 211 de 214. Os três que diferem:\n\n| produto | site | planilha |\n|:-|-:|-:|\n| Caneca azul | 12 | 9 |\n| Bolsa de lona | 0 | 4 |\n| Garrafa 500 ml | 31 | 30 |' })
      w.busy = []
    })
  return {
    key: 'pasta',
    name: 'Liberar uma pasta',
    what: 'O leme esbarra numa pasta que não pode ler e pede, uma vez, com o caminho e o que há nela.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 12,
    shots: [[5, 'pede'], [12, 'leu']],
  }
}

// ---- imagem na mensagem -----------------------------------------------------------------------

function imagem(): Scene {
  const s = new Script()
  s.at(0.9, (w) => void (w.attached = ['carrinho']))
    .say(2.6, 'm1', 'por que o total aparece cortado aqui?', { images: ['carrinho'], typing: 1 })
    .route(2.9, 'r1', 'geral', 'pela imagem')
    .think(3, 'th1', 'geral', [[0.3, 'olhando a imagem: carrinho no celular, 360 px'], [1.1, 'lendo src/carrinho/total.css']], 5, 'viu 1 imagem · leu 1 arquivo', 'US$ 0,022')
    .stream(5.1, 't1', 'geral', 'A coluna do total tem largura fixa de 80 px, e «R$ 1.299,90» precisa de 96. Em telas de 360 px ela corta.\n\nA correção é uma linha em `src/carrinho/total.css`.', 2.4)
    .say(9, 'm2', 'corrige', { typing: 0.4 })
    .task(9.4, { id: 'w1', kind: 'trabalho', title: 'Total cortado no celular', words: 'corrige o total cortado', frente: 'geral', place: 'acme/loja', steps: plan('Corrigir a largura', 'Conferir em 360 px', 'Abrir o PR'), progress: 0.06, now: 'Troco a largura fixa por mínima.' })
    .stepTo(10, 'w1', 0, 'Troco a largura fixa por mínima.', 0.25)
    .stepTo(11.4, 'w1', 1, 'Confiro o carrinho em 360 px.', 0.6)
    .stepTo(12.8, 'w1', 2, 'Abro o PR com o antes e o depois.', 0.85)
    .upd(14.2, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', end: 14.2, progress: 1, now: undefined, summary: 'O total cabe inteiro a partir de 320 px. O acme/loja#95 está aberto.', cost: 'US$ 0,19' })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
  return {
    key: 'imagem',
    name: 'Imagem na mensagem',
    what: 'O print entra na caixa, vai com a mensagem, abre num clique, e a resposta fala do que está nele.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 16,
    shots: [[2, 'na-caixa'], [8, 'resposta'], [16, 'corrigido']],
  }
}

// ---- memória ----------------------------------------------------------------------------------

export const FATOS: Fact[] = [
  { id: 'f1', text: 'O frete grátis vale acima de R$ 300', from: 'você, na conversa', when: '02/12', used: true },
  { id: 'f2', text: 'O deploy da loja sai às sextas, de manhã', from: 'você, na conversa', when: '18/11', used: true },
  { id: 'f3', text: 'O acme/fretes#209 levou o reajuste de dezembro', from: 'GitHub', when: 'hoje', used: true },
  { id: 'f4', text: 'Cards da importação vão para Dados › Backlog', from: 'você, num cartão', when: '16/12' },
  { id: 'f5', text: 'A equipe de suporte responde no #loja-suporte', from: 'você, na conversa', when: '10/12' },
]

function memoria(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'qual é a regra do frete grátis hoje?')
    .route(1.3, 'r1', 'fretes', 'pelo frete')
    .think(1.4, 'th1', 'fretes', [[0.3, 'lembrei 3 coisas sobre o frete']], 2.2, 'lembrou 3', 'US$ 0,009')
    .stream(2.3, 't1', 'fretes', 'Grátis acima de **R$ 300**, desde o reajuste de dezembro.', 1)
    .gate(4.2, 'lembrou', {}, 'clique em «lembrou 3»')
    .at(4.3, (w) => void (w.memory = true))
    .gate(6.2, 'esquecer', {}, 'marque «Não vale mais» no frete grátis de R$ 300')
    .on('esquecer', 0.05, (w) => void (w.facts.find((f) => f.id === 'f1')!.gone = true))
    .at(7.9, (w) => void (w.memory = false))
    .at(8, (w) => void w.items.push({ k: 'note', id: 'n1', text: 'Não vale mais: «O frete grátis vale acima de R$ 300».' }))
    .say(9.8, 'm2', 'agora é acima de 150', { typing: 0.7 })
    .at(10.9, (w) => {
      w.facts.unshift({ id: 'f9', text: 'O frete grátis vale acima de R$ 150', from: 'você, agora', when: 'hoje' })
      w.items.push({ k: 'note', id: 'n2', text: 'Guardei: o frete grátis vale acima de R$ 150.' })
    })
    .say(13, 'm3', 'e um carrinho de 180 paga frete?', { typing: 0.7 })
    .think(13.3, 'th3', 'fretes', [[0.3, 'lembrei a regra nova']], 14, 'lembrou 1', 'US$ 0,007')
    .stream(14.1, 't3', 'fretes', 'Não paga: 180 passa de 150.', 0.8)
  return {
    key: 'memoria',
    name: 'Memória',
    what: '«lembrou 3» mostra o que pesou na resposta. Um fato que não vale mais sai com um clique, e a resposta seguinte já usa o novo.',
    init: (w) => {
      w.frente = 'fretes'
      w.facts = structuredClone(FATOS)
    },
    events: s.build(),
    end: 16,
    shots: [[3.8, 'lembrou'], [6, 'aberta'], [7.6, 'nao-vale'], [16, 'regra-nova']],
  }
}

// ---- um PR que pede ação ----------------------------------------------------------------------

function pr(): Scene {
  const s = new Script()
  s.at(1, (w) => {
    w.prs[0].state = 'em revisão'
    w.items.push({
      k: 'proposal', id: 'c1',
      p: {
        id: 'c1', tier: 'T1', kind: 'pr', title: 'O seu PR espera você', to: 'acme/loja#61 · Cupom com data de validade', gate: 'pr', text: 'Ana revisou e pediu duas mudanças.',
        lines: [
          { who: 'src/cupons/validade.rb, linha 24', text: 'Falta o caso do cupom sem data: hoje ele dá erro.' },
          { who: 'spec/validade_spec.rb', text: 'Um teste com o fuso de Manaus ajudaria.' },
        ],
        options: ['Fazer as duas', 'Responder no PR', 'Depois'], ui: {}, status: 'pendente',
      },
    })
  })
    .gate(3.3, 'pr', { answer: 'Fazer as duas' }, 'escolha o que fazer com o PR')
    .at(3.4, (w, c) => {
      const p = prop(w, 'c1')!
      const a = c.choice('pr').answer
      p.chosen = a
      if (a === 'Depois') return void Object.assign(p, { status: 'recusado', result: 'fica para depois' })
      Object.assign(p, { status: 'feito', result: a === 'Responder no PR' ? 'a resposta está abaixo' : 'começou' })
      if (a === 'Responder no PR') {
        w.items.push({ k: 'proposal', id: 'c2', p: { id: 'c2', tier: 'T2', kind: 'envio', title: 'Comentar no PR', to: 'acme/loja#61', text: 'Boa! Vou tratar o cupom sem data e acrescentar o teste com o fuso de Manaus.', gate: 'envio', verb: ['Comentar', 'Comentando', 'Comentado'], ui: {}, status: 'pendente' } })
        return
      }
      w.tasks.w1 = { id: 'w1', kind: 'trabalho', title: 'As duas mudanças do acme/loja#61', short: 'Mudanças do loja#61', words: 'fazer as duas mudanças do loja#61', frente: 'pedidos', place: 'acme/loja', state: 'rodando', start: 3.4, progress: 0.08, now: 'Escrevo o teste do cupom sem data.', sources: [], steps: plan('Cupom sem data', 'Teste com o fuso de Manaus', 'Rodar os testes', 'Responder à revisão').map((x, i) => ({ ...x, state: i === 0 ? 'agora' : 'depois', at: i === 0 ? 3.4 : undefined })), diff: [] }
      w.items.push({ k: 'live', id: 'live-w1', task: 'w1' })
    })
    .stepTo(5.2, 'w1', 1, 'Tratei o cupom sem data. Agora Manaus.', 0.35)
    .upd(5.3, 'w1', (t) => void t.diff!.push({ file: 'src/cupons/validade.rb', add: 6, del: 1 }))
    .stepTo(7, 'w1', 2, 'Rodo os 44 testes.', 0.6)
    .upd(7.1, 'w1', (t) => void t.diff!.push({ file: 'spec/validade_spec.rb', add: 18, del: 0 }))
    .stepTo(8.8, 'w1', 3, 'Respondo aos dois comentários.', 0.86)
    .upd(10.5, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', end: 10.5, progress: 1, now: undefined, summary: 'As duas mudanças estão no acme/loja#61, e a revisão foi pedida de novo à Ana.', cost: 'US$ 0,36', prs: [{ ...w.prs[0], state: 'em revisão' }] })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
    .at(12.4, (w) => {
      if (!w.tasks.w1) return
      w.prs[0].state = 'mergeado'
      if (w.tasks.w1.prs) w.tasks.w1.prs[0].state = 'mergeado'
      w.items.push({ k: 'note', id: 'n1', text: 'Ana aprovou, e o acme/loja#61 entrou.' })
    })
    .gate(12.6, 'envio', { action: 'enviar' }, 'comente (Enter) ou recuse', (c) => c.pr?.answer === 'Responder no PR')
    .on('envio', 0.1, (w, c) => {
      const p = prop(w, 'c2')
      if (p) Object.assign(p, c.choice('envio').action === 'recusar' ? { status: 'recusado', result: 'nada foi comentado' } : { status: 'rodando', result: 'comentando…' })
    })
    .on('envio', 1.2, (w, c) => {
      const p = prop(w, 'c2')
      if (p && c.choice('envio').action !== 'recusar') Object.assign(p, { status: 'feito', result: 'comentado no PR ✓' })
    })
  return {
    key: 'pr',
    name: 'PR que pede ação',
    what: 'Uma revisão pediu mudanças num PR seu. O cartão mostra o que pediram e resolve dali mesmo.',
    init: (w) => {
      antes(w, 'pedidos', 'o que falta para o cupom com validade entrar?', 'Só a revisão do acme/loja#61. Aviso quando ela sair.')
      w.prs = [{ name: 'acme/loja#61', title: 'Cupom com data de validade', state: 'em revisão', frente: 'pedidos' }]
    },
    events: s.build(),
    end: 14,
    shots: [[3, 'pede'], [8, 'fazendo'], [14, 'entrou']],
  }
}

// ---- o resumo do dia --------------------------------------------------------------------------

function resumo(): Scene {
  const s = new Script()
  s.at(0.8, (w) =>
    void w.items.push({
      k: 'day', id: 'dia',
      day: {
        title: 'Desde ontem às 19:07',
        wait: [
          { title: 'Fixture do frete', what: 'responde uma pergunta', task: 'w1' },
          { title: 'acme/loja#61', what: 'Ana pediu duas mudanças' },
        ],
        done: [
          { title: 'Prazo por região', what: 'acme/fretes#205 entrou às 20:15' },
          { title: 'Paginação dos pedidos', what: 'acme/loja#84 entrou às 08:40' },
          { title: 'A fila de e-mails atrasou?', what: 'não: 40 s no pior momento' },
        ],
        next: [{ title: 'Olhar o estoque', what: 'hoje às 17:00' }],
      },
    }),
  )
    .at(2.6, (w) => void w.items.push({ k: 'ask', id: 'q1', task: 'w1' }))
    .gate(5, 'pergunta', { answer: 'Atualizar a fixture' }, 'responda à pergunta do frete')
    .on('pergunta', 0.1, (w, c) => {
      const t = w.tasks.w1
      t.question!.answer = c.choice('pergunta').answer
      Object.assign(t, { state: 'rodando', now: 'Atualizo a tabela de CEP do teste.', progress: 0.6 })
      const d = find<'day'>(w, 'dia')
      if (d) d.day.wait = d.day.wait.filter((x) => !x.task)
    })
    .on('pergunta', 1.9, (w) => (passo(w.tasks.w1, 2), void Object.assign(w.tasks.w1, { now: 'Rodo o teste de prazo.', progress: 0.85 })))
    .say(7, 'm1', 'e o que eu fiz ontem à tarde?', { typing: 0.8 })
    .route(7.3, 'r1', 'geral', 'continua')
    .think(7.4, 'th1', 'geral', [[0.3, 'relendo a conversa de ontem']], 8.4, 'lembrou 4', 'US$ 0,012')
    .stream(8.5, 't1', 'geral', 'Três coisas: fechou o prazo por região, pediu a paginação dos pedidos e revisou o acme/loja#80.', 1.6)
    .upd(10.4, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', end: 10.4, progress: 1, now: undefined, summary: 'O teste de prazo passa com a tabela de CEP nova. O acme/fretes#215 está em revisão.', cost: 'US$ 0,12' })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
  return {
    key: 'resumo',
    name: 'Resumo do dia',
    what: 'Ao abrir de manhã: o que espera por você, o que saiu enquanto você não estava e o que vem hoje.',
    init: (w) => {
      w.frente = 'geral'
      w.tasks.w1 = { id: 'w1', kind: 'trabalho', title: 'CI vermelho no acme/fretes#215', short: 'Fixture do frete', words: 'corrige o CI do fretes#215', frente: 'fretes', place: 'acme/fretes', state: 'atenção', start: -28000, progress: 0.5, now: 'esperando você', sources: [], steps: plan('Achar a falha', 'Corrigir', 'Testar').map((x, i) => ({ ...x, state: i === 0 ? 'feito' : i === 1 ? 'agora' : 'depois' })), question: { text: 'A tabela de CEP de dezembro mudou. Atualizo a fixture do teste ou corrijo o cálculo do prazo?', options: ['Atualizar a fixture', 'Corrigir o cálculo'] } }
    },
    events: s.build(),
    end: 12.5,
    shots: [[2.2, 'abriu'], [4.4, 'pergunta'], [12.5, 'depois']],
  }
}

// ---- sem rede ---------------------------------------------------------------------------------

function rede(): Scene {
  const s = new Script()
  s.stepTo(1, 'w1', 1, 'Escrevo o filtro por status.', 0.4)
    .at(2.2, (w) => {
      w.offline = true
      Object.assign(w.tasks.w1, { paused: true, now: 'Parado até a rede voltar.' })
    })
    .say(4, 'm1', 'e põe o filtro na busca do celular também', { typing: 0.9, queued: 'rede' })
    .say(6, 'm2', 'quantos pedidos entraram hoje?', { typing: 0.8, queued: 'rede' })
    .at(8.2, (w) => {
      w.offline = false
      Object.assign(w.tasks.w1, { paused: false, now: 'Voltei. Sigo no filtro por status.' })
    })
    .at(8.6, (w) => {
      find<'mine'>(w, 'm1')!.queued = undefined
      Object.assign(w.tasks.w1, { title: 'Filtro por status, também no celular', short: 'Filtro por status', now: 'Acrescento a busca do celular.', progress: 0.55 })
      dest(w, 'm1', { say: 'juntou no filtro por status', task: 'w1' })
    })
    .at(9.2, (w) => {
      find<'mine'>(w, 'm2')!.queued = undefined
    })
    .think(9.3, 'th2', 'pedidos', [[0.3, 'contando na tabela_pedidos']], 10.2, 'consultou 1 tabela', 'US$ 0,010')
    .stream(10.3, 't2', 'pedidos', '**187 pedidos** até agora, 12 a mais que ontem a esta hora.', 1.1)
    .stepTo(11.6, 'w1', 2, 'Rodo os testes do admin.', 0.8)
    .upd(13.4, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', end: 13.4, progress: 1, now: undefined, summary: 'O filtro por status funciona no admin e no celular. O acme/admin#35 está aberto.', cost: 'US$ 0,29' })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
  return {
    key: 'rede',
    name: 'Sem rede, e a volta',
    what: 'A rede cai: o trabalho espera, as mensagens ficam guardadas e saem sozinhas na volta.',
    init: (w) => {
      antes(w, 'pedidos', 'faz o filtro de pedidos por status no admin', 'Subi o trabalho no acme/admin.')
      w.tasks.w1 = { id: 'w1', kind: 'trabalho', title: 'Filtro de pedidos por status', short: 'Filtro por status', words: 'faz o filtro de pedidos por status', frente: 'pedidos', place: 'acme/admin', state: 'rodando', start: -40, progress: 0.25, now: 'Leio a lista de pedidos.', sources: [], steps: plan('Ler a lista de pedidos', 'Escrever o filtro', 'Testar', 'Abrir o PR').map((x, i) => ({ ...x, state: i === 0 ? 'agora' : 'depois' })) }
      w.items.push({ k: 'live', id: 'live-w1', task: 'w1' })
    },
    events: s.build(),
    end: 15,
    shots: [[3, 'caiu'], [7, 'guardadas'], [9, 'voltou'], [15, 'tudo-saiu']],
  }
}

// ---- primeiro uso -----------------------------------------------------------------------------

function primeiro(): Scene {
  const s = new Script()
  s.op('comecar', 2, (w) => void (w.folders[2].on = false))
    .gate(3.4, 'comecar', {}, 'escolha as pastas e clique em «Começar»')
    .at(3.5, (w) => {
      w.items = []
      w.items.push({ k: 'think', id: 'th0', frente: 'geral', start: 3.5, lines: [] })
    })
    .at(4.9, (w) => find<'think'>(w, 'th0')?.lines.push({ at: 4.9, text: 'lendo o acme/loja' }))
    .at(5.9, (w) => find<'think'>(w, 'th0')?.lines.push({ at: 5.9, text: 'lendo o acme/admin' }))
    .at(7, (w) => {
      const th = find<'think'>(w, 'th0')
      if (th) Object.assign(th, { end: 7, sum: 'leu 2 pastas', cost: 'US$ 0,020' })
    })
    .stream(7.1, 't0', 'geral', 'Já conheço as suas pastas: uma loja em Ruby e o painel dela. Vi dois PRs seus abertos, e um está com o CI vermelho.\n\nPeça o que quiser, do seu jeito. Pode mandar várias coisas seguidas.', 2.6)
    .say(11.4, 'm1', 'arruma o CI vermelho', { typing: 0.7 })
    .task(11.8, { id: 'w1', kind: 'trabalho', title: 'CI vermelho no acme/loja#58', short: 'CI do loja#58', words: 'arruma o CI vermelho', frente: 'geral', place: 'acme/loja', steps: plan('Ler o log', 'Corrigir', 'Testar'), progress: 0.06, now: 'Leio o log do CI.' })
    .stepTo(12.4, 'w1', 0, 'Leio o log do CI.', 0.2)
    .stepTo(13.8, 'w1', 1, 'Faltava uma variável no teste.', 0.6)
    .stepTo(15.2, 'w1', 2, 'Rodo de novo.', 0.85)
    .upd(16.4, 'w1', (t, w) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, { state: 'pronto', end: 16.4, progress: 1, now: undefined, summary: 'CI verde no acme/loja#58: faltava uma variável no teste.', cost: 'US$ 0,08' })
      w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' })
    })
  return {
    key: 'primeiro',
    name: 'Primeiro uso',
    what: 'A primeira vez: escolher as pastas que o leme lê, e a primeira mensagem.',
    init: (w) => {
      w.folders = [
        { path: '~/acme/loja', note: 'mexida hoje', on: true },
        { path: '~/acme/admin', note: 'mexida ontem', on: true },
        { path: '~/acme/site-antigo', note: 'parada há 8 meses', on: true },
      ]
      w.items.push({ k: 'welcome', id: 'oi' })
    },
    events: s.build(),
    end: 18,
    shots: [[1.6, 'pastas'], [10.4, 'conheceu'], [18, 'primeiro-trabalho']],
  }
}

export const NOVAS: Scene[] = [varias(), ditar(), parte(), pasta(), imagem(), memoria(), pr(), resumo(), rede(), primeiro()]
