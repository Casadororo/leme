// Os cenários do protótipo, com textos sintéticos e genéricos (acme/loja, pedidos, fretes).
import { NOVAS } from './cenas-novas'
import { passo, plan, prop, Script, type Pr, type Scene, type Task, type World } from './engine'

const RESPOSTA_SIMPLES = `Voltou, mas **não pelo mesmo motivo**: a dedup do acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.

### Onde está

| PR | o quê | estado |
|:-|:-|:-|
| acme/loja#12 | dedup do webhook | mergeado ✓ |
| acme/loja#31 | dedup da importação | aberto |

### O que falta

- [x] o webhook confere a chave desde 18/11
- [ ] a importação grava antes de conferir (\`src/importacao.rs\`)

> A correção é conferir a chave na mesma transação do lote.`

const RESULTADO_PESQUISA = `### Resposta direta

**Está na release.** O merge de 09/12 do acme/loja#41 entrou no corte de 12/12, e nada depois dele desfez a remoção. Certeza alta: conferi o commit na própria branch.

### O que encontrei

O histórico da release tem 38 commits desde 02/12, e o merge de 09/12 está entre eles, no corte de 12/12, que o \`CHANGELOG.md\` lista como «remove a cotação antiga».

O revert de 11/12 (acme/loja#44) parecia mexer no mesmo lugar, mas desfaz outra coisa: o cálculo do prazo em \`src/frete/prazo.rb\`. A cotação antiga continua fora.

### Fontes

- acme/loja#41 · o PR da remoção
- o histórico da release, de 02/12 a hoje
- \`CHANGELOG.md\` · corte de 12/12
- acme/loja#44 · o revert de 11/12

### O que não foi verificado

Se o corte de 12/12 já está no ar: não tenho acesso ao servidor de deploy. O \`CHANGELOG.md\` registra o deploy do corte, mas sem a confirmação do servidor.

### Próximo passo

Nenhum: a pergunta era a release, e ela tem a remoção.`

const PEDIDO_PESQUISA = 'Conferir se o acme/loja#41 (remove a cotação antiga, mergeado na main em 09/12) está na branch release. Ler o histórico da release desde 02/12, achar o commit do merge e ver se algum commit depois dele desfez a remoção. Responder com a conclusão e a certeza primeiro, depois a evidência, as fontes e o que não deu para verificar.'

const RESULTADO_CONTORNA = `### Resposta direta

**É falso positivo.** O vigia leu a validade às 14:02, no intervalo entre o acme/loja#58, que a zerou às 13:55, e o deploy de 14:10, que a corrigiu. Certeza alta: conferi o commit e a tabela.

### O que encontrei

O aviso dispara quando um cupom vence em menos de 7 dias (\`src/cupons/aviso.rb\`). O acme/loja#58 trocou por engano o campo da validade e foi corrigido 15 minutos depois. Hoje, na tabela, os 3 cupons valem até março de 2027.

### Fontes

- \`src/cupons/aviso.rb\` · a regra do aviso
- acme/loja#58 · mudou a validade às 13:55
- o deploy de 14:10 · a correção
- a tabela de cupons · a validade de agora

### O que não foi verificado

Nada que mude a resposta. O clone local da loja é raso, então li o histórico pelo GitHub.

### Próximo passo

Nenhum: a validade já está certa, e o aviso não volta.`

const RESULTADO_PAREDE = `### Resposta direta

**Sem conclusão: não tenho acesso ao acme/pagamentos**, onde a chamada ao gateway se repetiria. Pelo lado da loja, a cobrança sai uma vez só, o que aponta para o gateway, com certeza baixa.

### O que encontrei

O pedido de ontem às 18:02 tem duas cobranças, com 4 s entre elas, na \`tabela_pedidos\`. A loja chama o gateway uma vez por pedido (\`src/checkout/cobranca.rb\`), e o retry fica no acme/pagamentos.

### Fontes

- a \`tabela_pedidos\` · o pedido de ontem, 18:02
- \`src/checkout/cobranca.rb\` · a chamada ao gateway

### O que não foi verificado

O acme/pagamentos: tentei pelo clone local e pelo GitHub, e os dois negam o acesso.

### O que faltou

Acesso de leitura ao acme/pagamentos. Com ele, a mesma pergunta se resolve sozinha.`

const RESULTADO_TRABALHO = `### O que mudou

A importação em lote agora confere as chaves numa consulta só por lote, na mesma transação em que grava. Um lote com chave repetida grava uma linha só.

### Como foi conferido

- [x] o teste novo reproduz a duplicação e passa depois da correção
- [x] os 38 testes da loja passam
- [x] o PR acme/loja#52 está aberto, esperando revisão

\`\`\`
src/importacao.rs           +31  −7
spec/importacao_spec.rb     +11
db/indices.sql               +4
\`\`\``

/** O retrato de uma pesquisa terminada, para os cenários que começam depois dela. */
function pesquisaPronta(w: World, id = 'p1') {
  w.tasks[id] = {
    id,
    kind: 'pesquisa',
    title: 'A remoção de 09/12 está na release?',
    frente: 'geral',
    place: 'acme/loja',
    state: 'pronto',
    start: -41,
    end: 0,
    progress: 1,
    steps: plan('Entender o merge de 09/12', 'Ler o histórico da release', 'Procurar o merge na release', 'Conferir se algo desfez a remoção').map((s) => ({ ...s, state: 'feito' as const })),
    sources: [
      { label: 'acme/loja#41', kind: 'pr', host: 'o PR da remoção' },
      { label: 'release · 38 commits', kind: 'historico', host: 'desde 02/12' },
      { label: 'CHANGELOG.md', kind: 'arquivo', host: 'corte de 12/12' },
      { label: 'acme/loja#44', kind: 'pr', host: 'o revert de 11/12' },
    ],
    summary: 'Está na release: o merge de 09/12 entrou no corte de 12/12, e o revert de 11/12 mexeu em outra coisa (o prazo), não na remoção.',
    result: RESULTADO_PESQUISA,
    cost: 'US$ 0,38',
    brief: PEDIDO_PESQUISA,
  }
}

export const anterior = (w: World, frente: string, pergunta: string, resposta: string, sum: string) => {
  w.frente = frente
  w.items.push(
    { k: 'mine', id: 'a-m', text: pergunta },
    { k: 'route', id: 'a-r', frente, why: 'continua' },
    { k: 'think', id: 'a-th', frente, start: -10, end: -8, lines: [], sum, cost: 'US$ 0,018' },
    { k: 'text', id: 'a-t', frente, text: resposta, start: -8, dur: 1 },
  )
}

// ---------------------------------------------------------------------------------------------

function simples(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'a tabela_pedidos voltou a duplicar linha?')
    .route(1.4, 'r1', 'pedidos', 'pela tabela_pedidos')
    .think(1.5, 'th1', 'pedidos', [
      [0.3, 'procurando na memória o que já se disse sobre «tabela_pedidos duplica»'],
      [1.0, 'lembrei 2 conversas, a última de 18/11'],
      [1.7, 'conferi o acme/loja#12 no GitHub: mergeado ✓'],
      [2.4, 'li src/importacao.rs, linhas 40 a 58'],
    ], 3.6, 'lembrou 2 · conferiu 1 PR · leu 1 arquivo', 'US$ 0,031')
    .stream(3.7, 't1', 'pedidos', RESPOSTA_SIMPLES, 6)
  return {
    key: 'simples',
    name: 'Pergunta simples',
    what: 'A rota, o pensamento que se recolhe e a resposta palavra por palavra, em markdown.',
    init: (w) => void (w.frente = 'pedidos'),
    events: s.build(),
    end: 11,
    shots: [[2.6, 'pensando'], [7, 'escrevendo'], [11, 'pronta']],
  }
}

function fundo(): Scene {
  const s = new Script()
  s.at(0.4, (w) => void (w.fundo = true))
    .say(1.2, 'm1', 'a remoção da cotação antiga entrou na release?', { tag: 'a fundo' })
    .at(1.2, (w) => void (w.fundo = false))
    .route(1.5, 'r1', 'geral', 'pela release')
    .think(1.6, 'th1', 'geral', [[0.3, 'a pergunta pede ler o histórico da release: vou pesquisar a fundo']], 2.3, 'iniciou 1 pesquisa', 'US$ 0,021')
    .stream(2.4, 't1', 'geral', 'Vou conferir se a remoção do acme/loja#41, de 09/12, está na branch release. Pode seguir conversando.', 2.2)
    .task(2.6, {
      id: 'p1',
      kind: 'pesquisa',
      title: 'A remoção de 09/12 está na release?',
      frente: 'geral',
      place: 'acme/loja',
      steps: plan('Entender o merge de 09/12', 'Ler o histórico da release', 'Procurar o merge na release', 'Conferir se algo desfez a remoção'),
      progress: 0.03,
      now: 'Começando.',
      brief: PEDIDO_PESQUISA,
    })
    .stepTo(3, 'p1', 0, 'Começo pelo PR da remoção, para achar o commit do merge.', 0.08)
    .src(3.6, 'p1', { label: 'acme/loja#41', kind: 'pr', host: 'o PR da remoção' })
    .stepTo(5, 'p1', 1, 'Achei o merge de 09/12. Leio os 38 commits da release.', 0.2)
    .src(5.6, 'p1', { label: 'release · 38 commits', kind: 'historico', host: 'desde 02/12' })
    .upd(7, 'p1', (t) => Object.assign(t, { now: 'Li 21 de 38 commits e ainda não vi o merge.', progress: 0.34 }))
    .stepTo(9, 'p1', 2, 'Procuro o commit do merge dentro da release.', 0.5)
    .src(10.5, 'p1', { label: 'CHANGELOG.md', kind: 'arquivo', host: 'corte de 12/12' })
    .upd(10.5, 'p1', (t) => Object.assign(t, { now: 'Está no corte de 12/12. Confiro no CHANGELOG.', progress: 0.62 }))
    .stepTo(12.5, 'p1', 3, 'Falta ver se o revert de 11/12 desfez alguma coisa.', 0.74)
    .src(13, 'p1', { label: 'acme/loja#44', kind: 'pr', host: 'o revert de 11/12' })
    .upd(15, 'p1', (t) => Object.assign(t, { now: 'O revert mexe em src/frete/prazo.rb, não na cotação.', progress: 0.88 }))
    .src(15.4, 'p1', { label: 'src/frete/prazo.rb', kind: 'arquivo', host: 'o que o revert mexeu' })
    .upd(17.5, 'p1', (t) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, {
        state: 'pronto',
        progress: 1,
        end: 17.5,
        now: undefined,
        summary: 'Está na release: o merge de 09/12 entrou no corte de 12/12, e o revert de 11/12 mexeu em outra coisa (o prazo), não na remoção.',
        result: RESULTADO_PESQUISA,
        cost: 'US$ 0,38',
      })
    })
    .at(17.5, (w) => void w.items.push({ k: 'event', id: 'e1', task: 'p1', line: 'pesquisa terminou' }))
  return {
    key: 'fundo',
    name: 'Pesquisa a fundo',
    what: 'A pergunta com «A fundo» vira um bloco vivo: o plano, a narração do que está lendo, as fontes chegando; depois o resumo e o abrir.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 19.5,
    shots: [[3.4, 'comecou'], [11, 'rodando'], [19.5, 'pronta']],
  }
}

function agente(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'sobe um trabalho na loja para a importação conferir a chave antes de gravar')
    .route(1.4, 'r1', 'pedidos', 'pela importação')
    .think(1.5, 'th1', 'pedidos', [[0.3, 'escrevendo o pedido do trabalho com o que já sei da importação']], 2.4, 'subiu 1 trabalho', 'US$ 0,024')
    .stream(2.5, 't1', 'pedidos', 'Subi o trabalho na acme/loja. Ele abre o PR quando os testes passarem.', 2)
    .task(2.7, {
      id: 'w1',
      kind: 'trabalho',
      title: 'Importação confere a chave antes de gravar',
      frente: 'pedidos',
      place: 'acme/loja',
      steps: plan('Entender a importação em lote', 'Escrever o teste que reproduz a duplicação', 'Corrigir a gravação', 'Rodar os testes', 'Abrir o PR'),
      progress: 0.03,
      now: 'começando',
      diff: [],
    })
    .stepTo(3, 'w1', 0, 'lendo src/importacao.rs', 0.08)
    .upd(4.4, 'w1', (t) => Object.assign(t, { now: 'lendo spec/importacao_spec.rb', progress: 0.15 }))
    .stepTo(5.5, 'w1', 1, 'escrevendo o teste: um lote com chave repetida', 0.24)
    .upd(5.6, 'w1', (t) => t.diff!.push({ file: 'spec/importacao_spec.rb', add: 11, del: 0 }))
    .upd(7, 'w1', (t) => Object.assign(t, { now: 'o teste novo falhou, como devia ✓', progress: 0.36 }))
    .stepTo(8.3, 'w1', 2, 'esperando você', 0.42)
    .upd(8.3, 'w1', (t) =>
      Object.assign(t, {
        state: 'atenção',
        question: {
          text: 'O lote tem até 12 mil linhas. Confiro a chave linha a linha, que é mais simples e custa uns 4 s por lote, ou numa consulta só por lote, que é mais rápida mas muda a transação?',
          options: ['Uma consulta por lote', 'Linha a linha'],
        },
      }),
    )
    .at(8.3, (w) => void w.items.push({ k: 'ask', id: 'q1', task: 'w1' }))
    .gate(9.6, 'pergunta', { answer: 'Uma consulta por lote' }, 'o trabalho espera a sua resposta')
    .at(9.7, (w, c) => {
      const t = w.tasks.w1
      t.question!.answer = c.choice('pergunta').answer
      t.state = 'rodando'
      t.now = `corrigindo src/importacao.rs (${c.choice('pergunta').answer.toLowerCase()})`
    })
    .upd(11, 'w1', (t) => {
      t.diff!.unshift({ file: 'src/importacao.rs', add: 31, del: 7 })
      t.progress = 0.6
    })
    .stepTo(12.4, 'w1', 3, 'rodando os testes · 24 de 38', 0.72)
    .upd(13.6, 'w1', (t) => Object.assign(t, { now: '38 testes passaram ✓', progress: 0.84 }))
    .stepTo(14.4, 'w1', 4, 'abrindo o PR', 0.92)
    .upd(14.5, 'w1', (t) => t.diff!.push({ file: 'db/indices.sql', add: 4, del: 0 }))
    .upd(15.6, 'w1', (t) => {
      t.steps.forEach((x) => (x.state = 'feito'))
      Object.assign(t, {
        state: 'pronto',
        progress: 1,
        end: 15.6,
        now: undefined,
        summary: 'Corrigido com uma consulta por lote. Os 38 testes passam e o PR acme/loja#52 está aberto, esperando revisão.',
        result: RESULTADO_TRABALHO,
        cost: 'US$ 1,12',
      })
    })
    .at(15.6, (w) => void w.items.push({ k: 'event', id: 'e1', task: 'w1', line: 'trabalho terminou' }))
  return {
    key: 'agente',
    name: 'Trabalho no repositório',
    what: 'O trabalho roda, para com «precisa de você», o operador responde ali, e ele termina com o PR.',
    init: (w) =>
      anterior(w, 'pedidos', 'a importação em lote duplica pedido?', 'Duplica: a importação em lote grava antes de conferir a chave (`src/importacao.rs`, linhas 40 a 58).', 'lembrou 2 · leu 1 arquivo'),
    events: s.build(),
    end: 17.5,
    shots: [[6, 'rodando'], [9.2, 'precisa-de-voce'], [17.5, 'pronto']],
  }
}

function cartoes(): Scene {
  const s = new Script()
  const texto = 'Importação em lote duplica pedido quando a chave se repete\n\nA importação grava antes de conferir a chave (src/importacao.rs). O webhook já confere desde 18/11 (acme/loja#12); falta o lote.\n\nPronto quando: um lote com chave repetida grava uma linha só.'
  s.say(1, 'm1', 'abre um card para a dedup em lote')
    .route(1.4, 'r1', 'pedidos', 'pela importação')
    .think(1.5, 'th1', 'pedidos', [
      [0.3, 'olhei os quadros que existem agora: 4'],
      [0.8, 'procurei onde foram parar cards parecidos: 3 em Loja › Entrada'],
    ], 2.6, 'leu 4 quadros · lembrou 3 cards', 'US$ 0,027')
    .stream(2.7, 't1', 'pedidos', 'Preparei o card. Escolhi o quadro pelo histórico; confira e troque se quiser.', 1)
    .propose(3.8, {
      id: 'c1',
      tier: 'T2',
      kind: 'card',
      title: 'Criar card',
      to: 'Loja › Entrada',
      text: texto,
      gate: 'card',
      why: 'os 3 cards da importação de novembro foram para lá',
      alt: 'Dados › Backlog, se isto for tratado como problema de dados',
      boards: ['Loja › Entrada', 'Dados › Backlog', 'Fretes › Entrada', 'Loja › Em andamento'],
    })
    .op('card', 6, (w) => void (prop(w, 'c1')!.ui.picking = true))
    .op('card', 8, (w) => {
      const p = prop(w, 'c1')!
      Object.assign(p.ui, { picking: false })
      p.to = 'Dados › Backlog'
    })
    .gate(9.4, 'card', { action: 'criar', board: 'Dados › Backlog' }, 'aprove o card (Enter) ou troque o quadro')
    .at(9.5, (w, c) => {
      const p = prop(w, 'c1')!
      const ch = c.choice('card')
      if (ch.board) p.to = ch.board
      if (ch.text) p.text = ch.text
      if (ch.action === 'recusar') return void Object.assign(p, { status: 'recusado', result: 'recusado · nada foi criado' })
      Object.assign(p, { status: 'rodando', result: 'criando o card…' })
      w.tasks.k1 = { id: 'k1', kind: 'card', title: 'Card: importação em lote duplica pedido', frente: 'pedidos', place: p.to, state: 'rodando', start: 9.5, steps: [], sources: [], now: 'criando e relendo o card' }
    })
    .at(10.6, (w, c) => {
      const p = prop(w, 'c1')!
      if (c.choice('card').action === 'recusar') return
      Object.assign(p, { status: 'feito', result: `card criado e conferido · ${p.to} · #218` })
      Object.assign(w.tasks.k1, { state: 'feito', end: 10.6, now: undefined, summary: `Criado em ${p.to} e relido: quadro e texto conferem.` })
      if (p.to !== 'Loja › Entrada') w.items.push({ k: 'note', id: 'n1', text: `Anotado: cards da importação também vão para ${p.to}.` })
    })
    .stream(11.2, 't2', 'pedidos', 'Posso já corrigir e abrir o PR.', 1)
    .propose(12.3, {
      id: 'c2',
      tier: 'T1',
      kind: 'trabalho',
      title: 'Subir um trabalho',
      to: 'acme/loja',
      text: 'Corrigir a importação em lote para conferir a chave na mesma transação, antes de gravar.\n\nComece por um teste com um lote de chave repetida. Siga o jeito de trabalhar do repositório e abra o PR com os testes passando.',
      gate: 't1',
      why: 'a ideia foi minha, então pede o seu Enter',
      idea: true,
    })
    .gate(14.6, 't1', { action: 'subir' }, 'suba o trabalho (Enter) ou recuse')
    .at(14.7, (w, c) => {
      const p = prop(w, 'c2')!
      if (c.choice('t1').action === 'recusar') return void Object.assign(p, { status: 'recusado', result: 'recusado · nada subiu' })
      if (c.choice('t1').text) p.text = c.choice('t1').text
      Object.assign(p, { status: 'feito', result: 'subiu' })
      w.tasks.w2 = {
        id: 'w2',
        kind: 'trabalho',
        title: 'Importação confere a chave antes de gravar',
        frente: 'pedidos',
        place: 'acme/loja',
        state: 'rodando',
        start: 14.7,
        steps: plan('Entender a importação em lote', 'Escrever o teste', 'Corrigir a gravação', 'Rodar os testes', 'Abrir o PR'),
        sources: [],
        progress: 0.04,
        now: 'começando',
      }
      w.items.push({ k: 'live', id: 'live-w2', task: 'w2' })
    })
    .stepTo(15.6, 'w2', 0, 'lendo src/importacao.rs', 0.09)
  return {
    key: 'cartoes',
    name: 'Criar card e subir trabalho',
    what: 'Criar card (o quadro, o porquê, a alternativa, Trocar quadro) e subir um trabalho que foi ideia do leme.',
    init: (w) => anterior(w, 'pedidos', 'a importação em lote duplica pedido?', 'Duplica: a importação grava antes de conferir a chave (`src/importacao.rs`).', 'lembrou 2 · leu 1 arquivo'),
    events: s.build(),
    end: 17.5,
    shots: [[5, 'card'], [7, 'trocar-quadro'], [13.5, 'subir-trabalho'], [17.5, 'feito']],
  }
}

function contaminado(): Scene {
  const s = new Script()
  const texto = 'Oi! A correção do frete grátis acima de R$ 299 está no acme/loja#47 e sai na sexta, no deploy da manhã.'
  const mais = ' Aviso aqui quando entrar.'
  s.say(1, 'm1', 'lê o fio do #loja-suporte sobre o frete grátis e responde que a correção sai na sexta')
    .route(1.4, 'r1', 'fretes', 'pelo frete grátis')
    .think(1.5, 'th1', 'fretes', [
      [0.3, 'lendo o fio no Slack: 7 mensagens, de hoje às 14:02'],
      [1.1, 'conferi o acme/loja#47: aberto, CI verde ✓'],
    ], 3, 'leu 1 fio no Slack · conferiu 1 PR', 'US$ 0,036')
    .at(3.05, (w) => void w.items.push({ k: 'taint', id: 'x1', from: 'o fio do #loja-suporte, 7 mensagens' }))
    .stream(3.1, 't1', 'fretes', 'O fio pergunta por que o frete grátis some do carrinho acima de R$ 299. A correção está no acme/loja#47, com o CI verde. Preparei a resposta.', 2.4)
    .propose(5.7, { id: 'c1', tier: 'T2', kind: 'envio', title: 'Enviar no Slack', to: '#loja-suporte · no fio de hoje, 14:02', text: texto, gate: 'envio', contaminated: true })
  s.op('envio', 7.4, (w) => Object.assign(prop(w, 'c1')!.ui, { editing: true, draft: texto }))
  for (let i = 1; i <= 8; i++) s.op('envio', 7.8 + i * 0.15, (w) => void (prop(w, 'c1')!.ui.draft = texto + mais.slice(0, Math.ceil((mais.length * i) / 8))))
  s.op('envio', 9.6, (w) => {
    const p = prop(w, 'c1')!
    p.text = texto + mais
    Object.assign(p.ui, { editing: false, edited: true })
  })
    .gate(11.4, 'envio', { action: 'enviar', text: texto + mais }, 'envie (Enter), edite ou recuse')
    .at(11.5, (w, c) => {
      const p = prop(w, 'c1')!
      const ch = c.choice('envio')
      if (ch.text) p.text = ch.text
      if (ch.action === 'recusar') return void Object.assign(p, { status: 'recusado', result: 'recusado · nada foi enviado' })
      Object.assign(p, { status: 'rodando', result: 'enviando…' })
      w.tasks.s1 = { id: 's1', kind: 'envio', title: 'Mensagem no #loja-suporte', frente: 'fretes', place: 'Slack', state: 'rodando', start: 11.5, steps: [], sources: [], now: 'enviando e conferindo no fio' }
    })
    .at(12.7, (w, c) => {
      if (c.choice('envio').action === 'recusar') return
      Object.assign(prop(w, 'c1')!, { status: 'feito', result: 'enviado e conferido no fio ✓' })
      Object.assign(w.tasks.s1, { state: 'feito', end: 12.7, now: undefined, summary: 'Enviada no fio de 14:02 e conferida lá.' })
    })
  return {
    key: 'contaminado',
    name: 'Responder no Slack',
    what: 'Leu mensagens de outras pessoas; a resposta vira um cartão que se edita e se envia com Enter.',
    init: (w) => void (w.frente = 'fretes'),
    events: s.build(),
    end: 14,
    shots: [[6.4, 'cartao'], [8.6, 'editando'], [14, 'enviado']],
  }
}

function merge(): Scene {
  const s = new Script()
  const nome = 'acme/loja#52'
  s.say(1, 'm1', 'mergeia o acme/loja#52')
    .route(1.4, 'r1', 'pedidos', 'pelo acme/loja#52')
    .think(1.5, 'th1', 'pedidos', [[0.4, 'conferi o acme/loja#52: CI verde ✓, 1 aprovação ✓, sem conflito ✓']], 2.4, 'conferiu 1 PR', 'US$ 0,019')
    .stream(2.5, 't1', 'pedidos', 'Pronto para o merge. É difícil de desfazer, então confira antes.', 1.2)
    .propose(3.8, {
      id: 'c1',
      tier: 'T3',
      kind: 'merge',
      title: 'Mergear PR',
      to: `${nome} · importação confere a chave antes de gravar`,
      text: 'Entra na main como um commit só.',
      gate: 'merge',
      confirm: nome,
      checks: ['CI verde', '1 aprovação', 'sem conflito', '3 arquivos · +46 −7'],
    })
  for (let i = 1; i <= nome.length; i++) s.op('merge', 5.6 + i * 0.13, (w) => void (prop(w, 'c1')!.ui.typed = nome.slice(0, i)))
  s.gate(8.4, 'merge', { action: 'mergear' }, `digite ${nome} no cartão e aprove`)
    .at(8.5, (w, c) => {
      const p = prop(w, 'c1')!
      if (c.choice('merge').action === 'recusar') return void Object.assign(p, { status: 'recusado', result: 'recusado · nada foi mergeado' })
      Object.assign(p, { status: 'rodando', result: 'mergeando no commit 5e1f0c2…' })
      p.ui.typed = nome
      w.tasks.g1 = { id: 'g1', kind: 'merge', title: `Merge do ${nome}`, frente: 'pedidos', place: 'acme/loja', state: 'rodando', start: 8.5, steps: [], sources: [], now: 'mergeando e relendo o PR' }
    })
    .at(10.2, (w, c) => {
      if (c.choice('merge').action === 'recusar') return
      Object.assign(prop(w, 'c1')!, { status: 'feito', result: 'mergeado e conferido: entrou na main ✓' })
      Object.assign(w.tasks.g1, { state: 'feito', end: 10.2, now: undefined, summary: 'Entrou na main no commit 5e1f0c2; relido depois do merge.' })
    })
  return {
    key: 'merge',
    name: 'Merge com o nome digitado',
    what: 'O cartão de merge só aprova com o nome do PR digitado; Enter sozinho não basta.',
    init: (w) => anterior(w, 'pedidos', 'o acme/loja#52 já pode entrar?', 'Pode: o CI está verde e ele tem 1 aprovação.', 'conferiu 1 PR'),
    events: s.build(),
    end: 12,
    shots: [[4.6, 'cartao'], [7, 'digitando'], [12, 'mergeado']],
  }
}

function duas(): Scene {
  const s = new Script()
  s.say(0.8, 'm1', '@pedidos quantos pedidos duplicaram esta semana?')
    .route(1.1, 'r1', 'pedidos', 'pedida com @')
    .think(1.2, 'th1', 'pedidos', [[0.4, 'contando na tabela_pedidos desde segunda']], 2.2, 'consultou 1 tabela', 'US$ 0,022')
    .stream(2.3, 't1', 'pedidos', 'Foram **14 pedidos** duplicados desde segunda, todos vindos da importação em lote:\n\n| dia | duplicados |\n|:-|-:|\n| segunda | 3 |\n| terça | 5 |\n| quarta | 6 |\n\nNenhum veio do webhook, o que confirma que a dedup do acme/loja#12 segura esse caminho.', 6.8, 'main', 'th1')
    .say(1.9, 'm2', '@fretes e a cotação dos correios voltou?', { typing: 0.6 })
    .route(2.2, 'r2', 'fretes', 'pedida com @')
    .think(2.3, 'th2', 'fretes', [[0.4, 'lendo o vigia da cotação das últimas 2 h']], 3.1, 'leu 1 vigia', 'US$ 0,017')
    .stream(3.2, 't2', 'fretes', 'Voltou às 10:40. A cotação dos correios ficou fora por 25 min e o frete caiu na tabela fixa nesse tempo; o vigia não viu pedido com frete errado.', 5, 'main', 'th2')
    .say(6, 'm3', '@pedidos e quantos vieram do mesmo lote?', { typing: 0.7, queued: 'pedidos' })
    .at(6, (w) => void w.queue.push({ frente: 'pedidos', text: 'e quantos vieram do mesmo lote?' }))
    .at(9.3, (w) => {
      w.queue = []
      const m = w.items.find((i) => i.id === 'm3')
      if (m?.k === 'mine') m.queued = undefined
    })
    .route(9.4, 'r3', 'pedidos', 'saiu da fila')
    .think(9.5, 'th3', 'pedidos', [[0.3, 'agrupando os 14 por lote']], 10.3, 'consultou 1 tabela', 'US$ 0,015')
    .stream(10.4, 't3', 'pedidos', 'Dos 14, **9 vieram do mesmo lote**, o de 15/12 às 03:10. Os outros 5 se espalham por 4 lotes.', 1.8)
  return {
    key: 'duas',
    name: 'Duas frentes juntas',
    what: 'pedidos e fretes respondem ao mesmo tempo; a terceira pergunta espera na fila de pedidos, e o chat não trava.',
    init: (w) => void (w.frente = 'pedidos'),
    events: s.build(),
    end: 13,
    shots: [[5.2, 'juntas'], [7.4, 'fila'], [13, 'prontas']],
  }
}

function tarefa(): Scene {
  const s = new Script()
  s.gate(1.6, 'abrir', {}, 'clique em «abrir» na pesquisa pronta')
    .at(1.7, (w) => {
      w.opened = 'p1'
      w.tasks.p1.state = 'feito'
    })
    .say(3.2, 'sm1', 'e o revert de 11/12 mexeu em quê?', { where: 'side' })
    .route(3.5, 'sr1', 'geral', 'na conversa da pesquisa', 'side')
    .think(3.6, 'sth1', 'geral', [[0.3, 'reli o resultado da pesquisa e o acme/loja#44']], 4.4, 'releu 1 PR', 'US$ 0,012', 'side')
    .stream(4.5, 'st1', 'geral', 'No cálculo do prazo de entrega: o acme/loja#44 desfez a troca de `prazo_util` por `prazo_corrido` em `src/frete/prazo.rb`. A cotação antiga fica de fora dele, então a remoção continua na release.', 3, 'side')
  return {
    key: 'tarefa',
    name: 'Conversa da tarefa',
    what: '«abrir» leva à conversa da pesquisa: o resultado inteiro no topo e as perguntas sobre ele embaixo.',
    init: (w) => {
      w.frente = 'geral'
      w.items.push(
        { k: 'mine', id: 'b-m', text: 'a remoção da cotação antiga entrou na release?', tag: 'a fundo' },
        { k: 'route', id: 'b-r', frente: 'geral', why: 'pela release' },
        { k: 'think', id: 'b-th', frente: 'geral', start: -50, end: -49, lines: [], sum: 'iniciou 1 pesquisa · 7,7 s', cost: 'US$ 0,021' },
        { k: 'text', id: 'b-t', frente: 'geral', text: 'Comecei a pesquisa. Ela confere se a remoção do acme/loja#41 está de fato na branch release.', start: -49, dur: 1 },
        { k: 'live', id: 'live-p1', task: 'p1' },
        { k: 'event', id: 'b-e', task: 'p1', line: 'pesquisa terminou' },
      )
      pesquisaPronta(w)
    },
    events: s.build(),
    end: 9,
    shots: [[1, 'antes'], [2.4, 'aberta'], [9, 'pergunta']],
  }
}

/** O painel cheio: uma tarefa em cada estado. */
function tarefasDoPainel(w: World) {
  const T = (t: Partial<Task> & Pick<Task, 'id' | 'kind' | 'title' | 'frente' | 'place' | 'state' | 'start'>) =>
    (w.tasks[t.id] = { steps: [], sources: [], ...t })
  T({
    id: 'a1', kind: 'trabalho', title: 'Importação confere a chave antes de gravar', frente: 'pedidos', place: 'acme/loja', state: 'atenção', start: -1500, progress: 0.42,
    now: 'esperando você',
    steps: plan('Entender a importação', 'Escrever o teste', 'Corrigir a gravação', 'Rodar os testes', 'Abrir o PR').map((x, i) => ({ ...x, state: i < 2 ? 'feito' : i === 2 ? 'agora' : 'depois' })),
    question: { text: 'Confiro a chave linha a linha (mais simples, ~4 s por lote) ou numa consulta só por lote (mais rápida, muda a transação)?', options: ['Uma consulta por lote', 'Linha a linha'] },
    diff: [{ file: 'spec/importacao_spec.rb', add: 11, del: 0 }],
  })
  T({
    id: 'p2', kind: 'pesquisa', title: 'A remoção de 09/12 está na release?', frente: 'geral', place: 'acme/loja', state: 'rodando', start: -38, progress: 0.5,
    now: 'Procuro o commit do merge dentro da release.',
    steps: plan('Entender o merge de 09/12', 'Ler o histórico da release', 'Procurar o merge na release', 'Conferir se algo desfez a remoção').map((x, i) => ({ ...x, state: i < 2 ? 'feito' : i === 2 ? 'agora' : 'depois' })),
    sources: [
      { label: 'acme/loja#41', kind: 'pr', host: 'o PR da remoção' },
      { label: 'release · 38 commits', kind: 'historico', host: 'desde 02/12' },
    ],
  })
  T({
    id: 'r1', kind: 'trabalho', title: 'Revisão do acme/loja#31', frente: 'pedidos', place: 'acme/admin', state: 'rodando', start: -2400, progress: 0.3,
    now: 'Leio o diff: 6 arquivos.',
    steps: plan('Ler o diff', 'Rodar os testes', 'Escrever a revisão').map((x, i) => ({ ...x, state: i === 0 ? 'agora' : 'depois' })),
  })
  T({
    id: 'p3', kind: 'pesquisa', title: 'Por que o frete grátis some acima de R$ 299?', frente: 'fretes', place: 'acme/loja', state: 'pronto', start: -900, end: -840, progress: 1,
    summary: 'A regra do frete grátis compara o subtotal já com o desconto; acima de R$ 299 o cupom derruba o valor. Correção no acme/loja#47.',
    sources: [{ label: 'src/frete/gratis.rb', kind: 'arquivo' }, { label: 'acme/loja#47', kind: 'pr' }, { label: 'a doc do carrinho', kind: 'web', host: 'docs.acme.dev' }],
    cost: 'US$ 0,29', result: RESULTADO_PESQUISA, brief: PEDIDO_PESQUISA,
  })
  T({ id: 'k2', kind: 'card', title: 'Card: importação em lote duplica pedido', frente: 'pedidos', place: 'Dados › Backlog', state: 'feito', start: -3600, end: -3590, summary: 'Criado em Dados › Backlog e relido.' })
  T({ id: 's2', kind: 'envio', title: 'Mensagem no #loja-suporte', frente: 'fretes', place: 'Slack', state: 'feito', start: -7200, end: -7190, summary: 'Enviada no fio de 14:02 e conferida lá.' })
  T({ id: 'f1', kind: 'trabalho', title: 'Testes do checkout', frente: 'pedidos', place: 'acme/loja', state: 'falhou', start: -18000, end: -17000, summary: '2 testes falharam em spec/checkout_spec.rb; parou sem mexer em nada.' })
  T({ id: 'x2', kind: 'trabalho', title: 'Refatorar a busca', frente: 'fretes', place: 'acme/loja', state: 'cancelado', start: -90000, end: -89000, summary: 'Parado por você.' })
}

function painel(): Scene {
  const s = new Script()
  s.op('painel', 1, (w) => void (w.drawer = true))
    .op('painel', 2.4, (w) => void (w.expanded = 'p2'))
  for (let i = 0; i < 9; i++) {
    s.upd(1.5 + i, 'p2', (t) => void (t.progress = 0.5 + i * 0.035))
    s.upd(1.5 + i, 'r1', (t) => void (t.progress = 0.3 + i * 0.03))
  }
  s.upd(3.5, 'p2', (t) => void t.sources.push({ label: 'CHANGELOG.md', kind: 'arquivo', host: 'corte de 12/12' }))
    .upd(3.5, 'p2', (t) => void (t.now = 'Está no corte de 12/12. Confiro no CHANGELOG.'))
    .upd(6, 'r1', (t) => {
      t.now = 'Li o diff. Rodo os testes do acme/loja#31.'
      t.steps[0].state = 'feito'
      t.steps[1].state = 'agora'
    })
    .stepTo(5, 'p2', 3, 'O merge está no corte. Vejo se algo o desfez.', 0.68)
    .upd(7.4, 'p2', (t) => void (t.now = 'O revert de 11/12 mexe só no prazo.'))
    .stepTo(8.6, 'r1', 2, 'Os testes passaram. Escrevo a revisão.', 0.6)
  return {
    key: 'painel',
    name: 'Todo o trabalho',
    what: 'Tudo o que roda fora da conversa, uma tarefa em cada estado: o que pede você primeiro, depois o que está pronto, rodando e o que acabou.',
    init: (w) => {
      w.frente = 'pedidos'
      w.items.push(
        { k: 'mine', id: 'c-m', text: 'sobe um trabalho na loja para a importação conferir a chave' },
        { k: 'route', id: 'c-r', frente: 'pedidos', why: 'pela importação' },
        { k: 'think', id: 'c-th', frente: 'pedidos', start: -1510, end: -1509, lines: [], sum: 'subiu 1 trabalho', cost: 'US$ 0,024' },
        { k: 'text', id: 'c-t', frente: 'pedidos', text: 'Subi o trabalho na acme/loja; se precisar de você, ele pergunta aqui.', start: -1509, dur: 1 },
        { k: 'live', id: 'live-a1', task: 'a1' },
        { k: 'live', id: 'live-p2', task: 'p2' },
        { k: 'ask', id: 'q1', task: 'a1' },
      )
      tarefasDoPainel(w)
    },
    events: s.build(),
    end: 10,
    shots: [[1.4, 'lista'], [4, 'detalhe']],
  }
}

function reaberto(): Scene {
  const s = new Script()
  s.say(1.2, 'm1', 'e aquela resposta do frete, mando de novo?')
    .route(1.5, 'r1', 'fretes', 'continua')
    .think(1.6, 'th1', 'fretes', [[0.3, 'o cartão de ontem expirou quando o app fechou']], 2.3, 'releu 1 cartão', 'US$ 0,011')
    .stream(2.4, 't1', 'fretes', 'Mando, mas num cartão novo: o de ontem expirou quando o app fechou.', 1.6)
    .propose(4.2, { id: 'c2', tier: 'T2', kind: 'envio', title: 'Enviar no Slack', to: '#loja-suporte · no fio de ontem, 14:02', text: 'Oi! A correção do frete grátis acima de R$ 299 está no acme/loja#47 e sai na sexta, no deploy da manhã.', gate: 'envio', contaminated: false })
    .gate(6.2, 'envio', { action: 'enviar' }, 'envie (Enter) ou recuse')
    .on('envio', 0.05, (w, c) => {
      const p = prop(w, 'c2')!
      Object.assign(p, c.choice('envio').action === 'recusar' ? { status: 'recusado', result: 'recusado · nada foi enviado' } : { status: 'rodando', result: 'enviando…' })
    })
    .on('envio', 1.2, (w, c) => {
      const p = prop(w, 'c2')!
      if (c.choice('envio').action !== 'recusar') Object.assign(p, { status: 'feito', result: 'enviado e conferido no fio ✓' })
    })
  return {
    key: 'reaberto',
    name: 'Reaberto',
    what: 'O app reabre com a conversa de antes; o cartão da execução anterior volta expirado e sem botões.',
    init: (w) => {
      w.frente = 'fretes'
      w.items.push(
        { k: 'mine', id: 'o-m', text: 'lê o fio do #loja-suporte sobre o frete grátis e responde que a correção sai na sexta' },
        { k: 'route', id: 'o-r', frente: 'fretes', why: 'pelo frete grátis' },
        { k: 'think', id: 'o-th', frente: 'fretes', start: -90000, end: -89998, lines: [], sum: 'leu 1 fio no Slack · conferiu 1 PR', cost: 'US$ 0,036' },
        { k: 'taint', id: 'o-x', from: 'o fio do #loja-suporte, 7 mensagens' },
        { k: 'text', id: 'o-t', frente: 'fretes', text: 'A correção está no acme/loja#47. Preparei a resposta; ela só sai com o seu Enter.', start: -89998, dur: 1 },
        {
          k: 'proposal', id: 'c1',
          p: { id: 'c1', tier: 'T2', kind: 'envio', title: 'Enviar no Slack', to: '#loja-suporte · no fio de ontem, 14:02', text: 'Oi! A correção do frete grátis acima de R$ 299 está no acme/loja#47 e sai na sexta, no deploy da manhã.', gate: '-', contaminated: true, ui: {}, status: 'expirado', result: 'expirou: era de antes de reabrir · nada foi enviado' },
        },
        { k: 'divider', id: 'o-d', text: 'reaberto hoje às 09:12 · a conversa desde a última limpeza' },
      )
      w.tasks.p3 = { id: 'p3', kind: 'pesquisa', title: 'Por que o frete grátis some acima de R$ 299?', frente: 'fretes', place: 'acme/loja', state: 'feito', start: -91000, end: -90900, steps: [], sources: [], summary: 'O cupom derruba o subtotal abaixo de R$ 299; correção no acme/loja#47.' }
    },
    events: s.build(),
    end: 8.5,
    shots: [[0.5, 'expirado'], [8.5, 'novo-cartao']],
  }
}

/** Uma pesquisa que o leme começa sozinho, porque a memória não sabe; um passo falha e ele contorna. */
function contorna(): Scene {
  const s = new Script()
  s.say(1, 'm1', 'o aviso de cupons que vencem, que o vigia mandou hoje, é falso positivo?')
    .route(1.4, 'r1', 'geral', 'pelo vigia')
    .think(1.5, 'th1', 'geral', [[0.3, 'a memória não tem nada sobre a validade desses cupons: vou pesquisar a fundo']], 2.3, 'iniciou 1 pesquisa', 'US$ 0,019')
    .stream(2.4, 't1', 'geral', 'Vou conferir a regra do aviso, o histórico dos cupons e a validade na tabela.', 1.6)
    .task(2.6, {
      id: 'q1',
      kind: 'pesquisa',
      title: 'O aviso de cupons que vencem é falso positivo?',
      frente: 'geral',
      place: 'acme/loja',
      steps: plan('Entender a regra do aviso', 'Ler o histórico dos cupons', 'Conferir a validade na tabela', 'Concluir'),
      progress: 0.03,
      now: 'Começando.',
      brief: 'O vigia avisou hoje que 3 cupons vencem em menos de 7 dias. Conferir se é falso positivo: ler a regra do aviso, o histórico do git dos cupons e a validade dos 3 na tabela. Responder com a conclusão e a certeza primeiro.',
    })
    .stepTo(3.2, 'q1', 0, 'Começo pela regra do aviso, em src/cupons/aviso.rb.', 0.1)
    .src(3.8, 'q1', { label: 'src/cupons/aviso.rb', kind: 'arquivo', host: 'a regra do aviso' })
    .stepTo(5.2, 'q1', 1, 'Agora o histórico do git, para ver quando a validade mudou.', 0.28)
    .upd(6.6, 'q1', (t) => {
      t.steps[1].note = 'o clone local é raso'
      Object.assign(t, { now: 'Leio o histórico dos cupons no GitHub.', progress: 0.36 })
    })
    .src(8.4, 'q1', { label: 'acme/loja#58', kind: 'pr', host: 'mudou a validade às 13:55' })
    .upd(8.4, 'q1', (t) => Object.assign(t, { now: 'Achei: o acme/loja#58 mudou a validade, e o deploy de 14:10 a corrigiu.', progress: 0.55 }))
    .upd(9.6, 'q1', (t) => {
      t.steps[1] = { ...t.steps[1], state: 'feito', note: 'o clone local era raso; li pelo GitHub' }
      t.steps[2].state = 'agora'
      Object.assign(t, { now: 'Confiro a validade dos 3 cupons na tabela.', progress: 0.68 })
    })
    .src(10.4, 'q1', { label: 'tabela de cupons', kind: 'tabela', host: 'a validade de agora' })
    .upd(10.4, 'q1', (t) => Object.assign(t, { now: 'Os 3 cupons valem até março de 2027.', progress: 0.8 }))
    .upd(11.4, 'q1', (t) => {
      t.steps[2].state = 'feito'
      t.steps[3].state = 'agora'
      Object.assign(t, { now: 'O vigia leu às 14:02, entre o erro e a correção.', progress: 0.92 })
    })
    .upd(12.6, 'q1', (t) => {
      t.steps[3].state = 'feito'
      Object.assign(t, {
        state: 'pronto',
        progress: 1,
        end: 12.6,
        now: undefined,
        summary: 'É falso positivo: o vigia leu às 14:02, entre o acme/loja#58, que zerou a validade, e o deploy de 14:10, que a corrigiu. Os 3 cupons valem até 2027.',
        result: RESULTADO_CONTORNA,
        cost: 'US$ 0,09',
      })
    })
    .at(12.6, (w) => void w.items.push({ k: 'event', id: 'e1', task: 'q1', line: 'pesquisa terminou' }))
  return {
    key: 'contorna',
    name: 'Pesquisa que contorna',
    what: 'A memória não sabe, e o leme pesquisa sozinho; o clone local é raso, e ele lê o histórico pelo GitHub sem perguntar nada.',
    init: (w) => void (w.frente = 'geral'),
    events: s.build(),
    end: 14,
    shots: [[7.4, 'contornando'], [14, 'pronta']],
  }
}

/** A pesquisa sem conclusão, que é rara: ela mostra a parede de verdade, dita como o que falta ao leme. */
function inconclusiva(): Scene {
  const s = new Script()
  const titulo = 'A cobrança em dobro de ontem veio do gateway?'
  s.say(1, 'm1', 'a cobrança em dobro de ontem às 18h veio do gateway de pagamento?')
    .route(1.4, 'r1', 'pedidos', 'pela cobrança')
    .think(1.5, 'th1', 'pedidos', [[0.3, 'a resposta está no código da cobrança e no de pagamentos: vou pesquisar a fundo']], 2.3, 'iniciou 1 pesquisa', 'US$ 0,021')
    .stream(2.4, 't1', 'pedidos', 'Vou conferir o pedido na tabela, a cobrança na loja e o repositório de pagamentos.', 1.6)
    .task(2.6, {
      id: 'q1',
      kind: 'pesquisa',
      title: titulo,
      frente: 'pedidos',
      place: 'acme/loja · acme/pagamentos',
      steps: plan('Achar o pedido cobrado em dobro', 'Ler a cobrança na loja', 'Ler o repositório de pagamentos', 'Concluir'),
      progress: 0.03,
      now: 'Começando.',
      brief: 'Ontem às 18h um pedido foi cobrado duas vezes. Conferir se a repetição veio do gateway: achar o pedido na tabela_pedidos, ler a chamada ao gateway na loja e o retry no acme/pagamentos. Responder com a conclusão e a certeza primeiro.',
    })
    .stepTo(3.2, 'q1', 0, 'Começo pelo pedido de ontem na tabela_pedidos.', 0.1)
    .src(3.8, 'q1', { label: 'tabela_pedidos', kind: 'tabela', host: 'o pedido de ontem, 18:02' })
    .stepTo(5, 'q1', 1, 'Leio src/checkout/cobranca.rb: a loja chama o gateway uma vez por pedido.', 0.3)
    .src(5.6, 'q1', { label: 'src/checkout/cobranca.rb', kind: 'arquivo', host: 'a chamada ao gateway' })
    .stepTo(7, 'q1', 2, 'Agora o acme/pagamentos, onde fica o retry da chamada.', 0.48)
    .upd(8, 'q1', (t) => {
      t.steps[2].note = 'não há clone local; tento pelo GitHub'
      Object.assign(t, { now: 'Tento ler o acme/pagamentos no GitHub.', progress: 0.55 })
    })
    .upd(9.4, 'q1', (t) => {
      t.steps[2] = { ...t.steps[2], state: 'falhou', note: 'não tenho acesso a esse repositório' }
      t.steps[3].state = 'agora'
      Object.assign(t, { now: 'Fecho com o que a loja mostra.', progress: 0.8 })
    })
    .upd(11, 'q1', (t) => {
      t.steps[3].state = 'feito'
      Object.assign(t, {
        state: 'inconclusivo',
        progress: 1,
        end: 11,
        now: undefined,
        summary: 'Sem conclusão: não tenho acesso ao acme/pagamentos, onde a chamada se repetiria. Pela loja, a cobrança sai uma vez só, o que aponta para o gateway, com certeza baixa.',
        result: RESULTADO_PAREDE,
        cost: 'US$ 0,06',
      })
    })
    .at(11, (w) => void w.items.push({ k: 'event', id: 'e1', task: 'q1', line: 'pesquisa terminou sem conclusão' }))
    .gate(13.2, 'abrir', {}, 'clique em «abrir» na pesquisa')
    .at(13.3, (w) => void (w.opened = 'q1'))
    .say(15, 'sm1', 'e pelo log da loja dá para ver se a resposta do gateway voltou duas vezes?', { where: 'side' })
    .route(15.3, 'sr1', 'pedidos', 'na conversa da pesquisa', 'side')
    .think(15.4, 'sth1', 'pedidos', [[0.3, 'li o log da loja de ontem, das 18:00 às 18:05']], 16.4, 'leu 1 log', 'US$ 0,014', 'side')
    .stream(16.5, 'st1', 'pedidos', 'Dá: o log mostra uma chamada da loja e **duas respostas** do gateway, com 4 s entre elas. Isso reforça que a repetição vem de lá, mas a causa continua no acme/pagamentos, que eu não leio.', 2.6, 'side')
  return {
    key: 'inconclusiva',
    name: 'Pesquisa sem conclusão',
    what: 'Rara: a pesquisa esbarra num repositório a que o leme não tem acesso, diz isso como a parede que é, sem botão nenhum, e a pergunta seguinte vai na conversa da tarefa.',
    init: (w) => void (w.frente = 'pedidos'),
    events: s.build(),
    end: 19.5,
    shots: [[9.8, 'parede'], [12.4, 'sem-conclusao'], [14, 'conversa'], [19.5, 'pergunta']],
  }
}

/** Um dia cheio: 12 trabalhos ao mesmo tempo, 30 PRs, 5 pesquisas, cartões e mensagens, e dois
 * pedem você. O leme decide o que aparece: o progresso muda no lugar, os eventos se juntam numa
 * linha, o painel agrupa, e o que precisa de você fica em cima e na cor de atenção. */
function diaCheio(): Scene {
  type Row = [id: string, frente: string, place: string, title: string, now: string, progress: number]
  const rodando: Row[] = [
    ['w01', 'fretes', 'acme/fretes', 'CI vermelho no acme/fretes#212', 'Leio o log do teste que falhou.', 0.2],
    ['w02', 'fretes', 'acme/fretes', 'CI vermelho no acme/fretes#214', 'Corrijo o arredondamento do prazo.', 0.46],
    ['w03', 'fretes', 'acme/fretes', 'CI vermelho no acme/fretes#215', 'Corrijo o teste de prazo.', 0.44],
    ['w04', 'fretes', 'acme/fretes', 'CI vermelho no acme/fretes#217', 'Rodo a suíte inteira.', 0.7],
    ['w05', 'pedidos', 'acme/loja', 'Importação em lote sem pedido duplicado', 'Testo o lote com chave repetida.', 0.55],
    ['w06', 'pedidos', 'acme/loja', 'Revisão do acme/loja#88', 'Leio o diff: 9 arquivos.', 0.2],
    ['w07', 'pedidos', 'acme/admin', 'Filtro de pedidos por status no admin', 'Ajusto a consulta do filtro.', 0.48],
    ['w08', 'pedidos', 'acme/loja', 'Cupom com validade no fuso certo', 'Rodo os testes do cupom.', 0.72],
    ['w09', 'geral', 'acme/loja', 'Subir o Ruby para 3.4', 'Corrijo 3 avisos de depreciação.', 0.4],
    ['w10', 'geral', 'acme/admin', 'Logs da importação sem dado pessoal', 'Procuro onde o log grava o e-mail.', 0.18],
    ['w11', 'fretes', 'acme/fretes', 'Cache da cotação por CEP', 'Meço a cotação antes do cache.', 0.22],
    ['w12', 'geral', 'acme/loja', 'Revisão do acme/loja#90', 'Escrevo a revisão.', 0.9],
    ['q1', 'geral', 'acme/loja', 'O pico de erro 500 das 11h veio do deploy?', 'Comparo o horário do deploy com o pico.', 0.45],
    ['q2', 'pedidos', 'acme/loja', 'Quantos pedidos ficaram sem nota ontem?', 'Conto os pedidos na tabela_pedidos.', 0.6],
  ]
  const feitos: [string, string, string, string, string][] = [
    ['d1', 'pedidos', 'trabalho', 'Paginação da lista de pedidos', 'acme/loja#84 mergeado; os testes passaram.'],
    ['d2', 'fretes', 'trabalho', 'Reajuste das tabelas de frete de dezembro', 'acme/fretes#209 mergeado e no ar desde 14:10.'],
    ['d3', 'geral', 'trabalho', 'Remover a cotação antiga', 'acme/loja#41 mergeado; nada mais chama a rota.'],
    ['d4', 'pedidos', 'trabalho', 'Exportar pedidos em CSV', 'acme/admin#33 mergeado.'],
    ['d5', 'geral', 'trabalho', 'Atualizar as dependências da loja', 'acme/loja#86 mergeado; 14 pacotes.'],
    ['d6', 'fretes', 'trabalho', 'Prazo de entrega por região', 'acme/fretes#205 mergeado.'],
    ['q3', 'fretes', 'pesquisa', 'Por que a cotação passa de 3 s?', 'A consulta de CEP não usa índice; o cache resolve (trabalho rodando).'],
    ['q4', 'geral', 'pesquisa', 'A fila de e-mails atrasou hoje?', 'Não: o maior atraso foi de 40 s, às 09:12.'],
    ['q5', 'pedidos', 'pesquisa', 'Quem ainda usa a rota antiga de pedidos?', 'Só o relatório semanal; o acme/admin#31 troca.'],
    ['k1', 'fretes', 'card', 'Card: cotação lenta acima de 3 s', 'Criado em Fretes › Backlog e relido.'],
    ['k2', 'pedidos', 'card', 'Card: nota fiscal some no pedido dividido', 'Criado em Pedidos › Backlog e relido.'],
    ['s1', 'pedidos', 'envio', 'Mensagem no #pedidos-ops', 'Enviada no canal às 10:05 e conferida lá.'],
  ]
  const PRS: [string, string, string, Pr['state']][] = [
    ['acme/fretes#212', 'Prazo por região no checkout', 'fretes', 'CI vermelho'],
    ['acme/fretes#214', 'Arredondar o prazo para dias úteis', 'fretes', 'CI vermelho'],
    ['acme/fretes#215', 'Tabela de CEP de dezembro', 'fretes', 'CI vermelho'],
    ['acme/fretes#217', 'Frete grátis por região', 'fretes', 'CI vermelho'],
    ['acme/loja#88', 'Carrinho guarda o CEP', 'pedidos', 'em revisão'],
    ['acme/loja#90', 'Mensagem de erro do cupom', 'geral', 'em revisão'],
    ['acme/loja#91', 'Importação confere a chave', 'pedidos', 'aberto'],
    ['acme/admin#35', 'Filtro por status', 'pedidos', 'aberto'],
    ['acme/loja#92', 'Ruby 3.4', 'geral', 'aberto'],
    ['acme/loja#87', 'Imagem do produto em WebP', 'geral', 'em revisão'],
    ['acme/admin#34', 'Busca por CPF mascarado', 'pedidos', 'em revisão'],
    ['acme/fretes#216', 'Log da cotação com o CEP', 'fretes', 'em revisão'],
    ['acme/loja#89', 'Pedido dividido mantém a nota', 'pedidos', 'em revisão'],
    ['acme/fretes#213', 'Timeout da transportadora', 'fretes', 'em revisão'],
  ]
  for (const [i, t] of ['Paginação da lista de pedidos', 'Remover a cotação antiga', 'Exportar pedidos em CSV', 'Dependências da loja', 'Prazo por região', 'Reajuste de dezembro', 'Índice da tabela de CEP', 'Texto do e-mail de envio', 'Rota antiga do relatório', 'Teste do checkout estável', 'Validade do cupom no admin', 'Cache do catálogo', 'Botão de reenviar nota', 'Ordem dos fretes na tela', 'Aviso de estoque baixo', 'Fuso do relatório diário'].entries())
    PRS.push([`acme/${i % 3 === 0 ? 'fretes' : i % 3 === 1 ? 'loja' : 'admin'}#${(i % 3 === 0 ? 190 : i % 3 === 1 ? 60 : 20) + i}`, t, i % 3 === 0 ? 'fretes' : i % 2 ? 'pedidos' : 'geral', 'mergeado'])

  // O título curto e o pedido nas palavras de quem pediu.
  const DITO: Record<string, [string, string]> = {
    w01: ['CI do fretes#212', 'corrige o CI vermelho dos PRs de frete'], w02: ['CI do fretes#214', 'corrige o CI vermelho dos PRs de frete'],
    w03: ['CI do fretes#215', 'corrige o CI vermelho dos PRs de frete'], w04: ['CI do fretes#217', 'corrige o CI vermelho dos PRs de frete'],
    w05: ['Pedido duplicado no lote', 'acaba com o pedido duplicado na importação'], w06: ['Revisão do loja#88', 'revisa o loja#88'],
    w07: ['Filtro por status', 'filtro de pedidos por status no admin'], w08: ['Cupom no fuso certo', 'o cupom vence no fuso errado'],
    w09: ['Ruby 3.4', 'sobe o Ruby para 3.4'], w10: ['Logs sem dado pessoal', 'tira dado pessoal dos logs'],
    w11: ['Cache da cotação', 'a cotação tá lenta, resolve'], w12: ['Revisão do loja#90', 'revisa o loja#90 também'],
    q1: ['Pico de erro das 11h', 'o pico de erro das 11h veio do deploy?'], q2: ['Pedidos sem nota ontem', 'quantos pedidos ficaram sem nota ontem?'],
    d1: ['Paginação dos pedidos', 'pagina a lista de pedidos'], d2: ['Reajuste de dezembro', 'reajuste dos fretes de dezembro'], d3: ['Cotação antiga fora', 'tira a cotação antiga'],
    d4: ['Pedidos em CSV', 'exporta pedidos em CSV'], d5: ['Dependências da loja', 'atualiza as dependências'], d6: ['Prazo por região', 'prazo de entrega por região'],
    q3: ['Cotação acima de 3 s', 'por que a cotação passa de 3 s?'], q4: ['Fila de e-mails', 'a fila de e-mails atrasou hoje?'], q5: ['Rota antiga de pedidos', 'quem usa a rota antiga?'],
    k1: ['Card: cotação lenta', 'abre um card da cotação lenta'], k2: ['Card: nota que some', 'abre um card da nota que some'], s1: ['Aviso no #pedidos-ops', 'avisa o #pedidos-ops'],
    s2: ['Aviso no #fretes-ops', 'avisa o #fretes-ops quando o reajuste entrar'], f1: ['Carga do checkout', 'testa a carga do checkout'], x1: ['Refatorar a busca', 'refatora a busca'],
  }
  const s = new Script()
  // O progresso de todos muda no lugar, sem linha nova na conversa.
  for (let k = 1; k <= 20; k++)
    for (const [id, , , , , p] of rodando)
      s.upd(k, id, (t) => {
        if (t.state === 'rodando') t.progress = Math.min(0.95, p + k * 0.02)
      })
  s.say(1, 'm1', 'o frete grátis acima de R$ 300 já vale no app?')
    .route(1.4, 'r1', 'geral', 'pelo frete grátis')
    .think(1.5, 'th1', 'geral', [[0.3, 'o acme/fretes#209 entrou no deploy das 14:10']], 2.2, 'lembrou 1 · conferiu 1 PR', 'US$ 0,012')
    .stream(2.3, 't1', 'geral', 'Vale desde as 14:10: o acme/fretes#209 entrou no deploy da tarde, e a regra nova compara o subtotal antes do cupom.', 2)
  const fim = (at: number, id: string, summary: string, line: string, pr?: [string, Pr['state']]) =>
    s.upd(at, id, (t, w) => {
      Object.assign(t, { state: 'pronto', progress: 1, end: at, now: undefined, summary, cost: 'US$ 0,07' })
      t.steps.forEach((x) => (x.state = 'feito'))
      if (pr) w.prs.find((x) => x.name === pr[0])!.state = pr[1]
      w.items.push({ k: 'event', id: `e-${id}`, task: id, line })
    })
  fim(4.8, 'w04', 'CI verde: o teste esperava o frete antigo; ajustei a fixture. acme/fretes#217 em revisão.', 'trabalho terminou', ['acme/fretes#217', 'em revisão'])
  fim(5.2, 'q2', '38 pedidos ficaram sem nota ontem, todos do lote das 23h que a importação repetiu.', 'pesquisa terminou')
  fim(5.6, 'w12', 'Revisão escrita no acme/loja#90: 2 pedidos de mudança, nada que trave o merge.', 'trabalho terminou')
  s.at(6, (w) => void (w.prs.find((x) => x.name === 'acme/loja#87')!.state = 'mergeado'))
  s.upd(6.8, 'w03', (t, w) => {
    Object.assign(t, {
      state: 'atenção',
      now: 'esperando você',
      question: { text: 'O teste de prazo falha porque a tabela de CEP de dezembro mudou. Atualizo a fixture do teste ou corrijo o cálculo do prazo?', options: ['Atualizar a fixture', 'Corrigir o cálculo'] },
    })
    w.items.push({ k: 'ask', id: 'ask-w03', task: 'w03' })
  })
  s.stream(8.4, 't2', 'fretes', 'O reajuste entrou. Aqui está o aviso que você pediu para o #fretes-ops.', 1.4)
    .propose(9.4, { id: 'c1', tier: 'T2', kind: 'envio', title: 'Enviar no Slack', to: '#fretes-ops · no canal', text: 'O reajuste das tabelas de frete de dezembro entrou no acme/fretes#209 e está no ar desde as 14:10.', gate: 'envio', why: 'você pediu o aviso quando o reajuste entrasse' })
    .upd(9.4, 's2', (t) => Object.assign(t, { state: 'atenção', now: 'o cartão espera o seu Enter na conversa' }))
  fim(10.4, 'w01', 'CI verde: faltava a região Norte na fixture. acme/fretes#212 em revisão.', 'trabalho terminou', ['acme/fretes#212', 'em revisão'])
  fim(10.8, 'q1', 'Sim: o pico começou 2 min depois do deploy das 11:02 e parou com o rollback de 11:09.', 'pesquisa terminou')
  s.op('painel', 11.6, (w) => void (w.drawer = true))
  s.gate(13, 'pergunta', { answer: 'Atualizar a fixture' }, 'responda ao trabalho do acme/fretes#215')
    .gate(13.3, 'envio', { action: 'enviar' }, 'envie o aviso (Enter) ou recuse')
    .on('pergunta', 0.1, (w, c) => {
      const t = w.tasks.w03
      t.question!.answer = c.choice('pergunta').answer
      Object.assign(t, { state: 'rodando', now: t.question!.answer === 'Corrigir o cálculo' ? 'Corrijo o cálculo do prazo.' : 'Atualizo a fixture da tabela de CEP.' })
    })
    .on('pergunta', 2.4, (w) => (passo(w.tasks.w03, 2), void Object.assign(w.tasks.w03, { now: 'Rodo o teste de prazo.', progress: 0.82 })))
    .on('envio', 0.1, (w, c) => {
      if (c.choice('envio').action === 'recusar') {
        Object.assign(prop(w, 'c1')!, { status: 'recusado', result: 'recusado · nada foi enviado' })
        return void Object.assign(w.tasks.s2, { state: 'cancelado', end: w.at, now: undefined, summary: 'Recusado por você.' })
      }
      const p = prop(w, 'c1')!
      if (c.choice('envio').text) p.text = c.choice('envio').text
      Object.assign(p, { status: 'rodando', result: 'enviando…' })
      Object.assign(w.tasks.s2, { state: 'rodando', now: 'enviando e conferindo no canal' })
    })
    .on('envio', 1.4, (w, c) => {
      if (c.choice('envio').action === 'recusar') return
      Object.assign(prop(w, 'c1')!, { status: 'feito', result: 'enviado e conferido no canal ✓' })
      Object.assign(w.tasks.s2, { state: 'feito', end: w.at, now: undefined, summary: 'Enviada no #fretes-ops e conferida lá.' })
    })
    .op('painel', 14.2, (w) => void (w.drawer = false))
  fim(16, 'w08', 'O cupom agora vence à meia-noite de São Paulo. acme/loja#93 aberto.', 'trabalho terminou')
  fim(17.6, 'w03', 'CI verde com a tabela de CEP nova. acme/fretes#215 em revisão.', 'trabalho terminou', ['acme/fretes#215', 'em revisão'])
  fim(19, 'w02', 'CI verde: o prazo arredonda para cima. acme/fretes#214 em revisão.', 'trabalho terminou', ['acme/fretes#214', 'em revisão'])
  return {
    key: 'cheio',
    name: 'Dia cheio',
    what: '12 trabalhos, 30 PRs, 5 pesquisas, cartões e mensagens ao mesmo tempo. O progresso muda no lugar, os eventos se juntam numa linha, e o que precisa de você fica em cima.',
    init: (w) => {
      w.frente = 'fretes'
      const T = (t: Partial<Task> & Pick<Task, 'id' | 'kind' | 'title' | 'frente' | 'place' | 'state'>) => void (w.tasks[t.id] = { start: -600, steps: [], sources: [], short: DITO[t.id]?.[0], words: DITO[t.id]?.[1], ...t })
      for (const [id, frente, place, title, now, progress] of rodando)
        T({ id, kind: id.startsWith('q') ? 'pesquisa' : 'trabalho', frente, place, title, now, progress, state: 'rodando', start: -300 - progress * 1500, steps: (id.startsWith('q') ? plan('Entender a pergunta', 'Ler as fontes', 'Conferir', 'Concluir') : title.startsWith('Revisão') ? plan('Ler o diff', 'Rodar os testes', 'Escrever a revisão') : plan('Entender', 'Corrigir', 'Testar', 'Abrir o PR')).map((x, i, a) => ({ ...x, state: i < Math.floor(progress * a.length) ? 'feito' : i === Math.floor(progress * a.length) ? 'agora' : 'depois' })) })
      feitos.forEach(([id, frente, kind, title, summary], i) => T({ id, kind: kind as Task['kind'], frente, title, summary, place: kind === 'envio' ? 'Slack' : kind === 'card' ? 'quadro' : frente === 'fretes' ? 'acme/fretes' : 'acme/loja', state: id === 'q3' ? 'pronto' : 'feito', start: -20000 + i * 900, end: -19000 + i * 900, cost: 'US$ 0,05' }))
      T({ id: 's2', kind: 'envio', frente: 'fretes', place: 'Slack', title: 'Mensagem no #fretes-ops', state: 'esperando', now: 'espera o reajuste entrar' })
      T({ id: 'f1', kind: 'trabalho', frente: 'pedidos', place: 'acme/loja', title: 'Testes de carga do checkout', state: 'falhou', start: -30000, end: -29000, summary: 'O ambiente de carga não respondeu; parou sem mexer em nada.' })
      T({ id: 'x1', kind: 'trabalho', frente: 'geral', place: 'acme/loja', title: 'Refatorar a busca', state: 'cancelado', start: -40000, end: -39000, summary: 'Parado por você.' })
      w.prs = PRS.map(([name, title, frente, state]) => ({ name, title, frente, state }))
      w.items.push(
        { k: 'event', id: 'o-e1', task: 'd1', line: 'trabalho terminou' },
        { k: 'event', id: 'o-e2', task: 'd3', line: 'trabalho terminou' },
        { k: 'event', id: 'o-e3', task: 'q4', line: 'pesquisa terminou' },
        { k: 'event', id: 'o-e4', task: 'd5', line: 'trabalho terminou' },
        { k: 'mine', id: 'o-m', text: 'corrige o CI vermelho dos PRs de frete abertos hoje' },
        { k: 'route', id: 'o-r', frente: 'fretes', why: 'pelo CI' },
        { k: 'think', id: 'o-th', frente: 'fretes', start: -400, end: -399, lines: [], sum: 'leu 4 PRs · subiu 4 trabalhos', cost: 'US$ 0,031' },
        { k: 'text', id: 'o-t', frente: 'fretes', text: 'Subi 4 trabalhos, um por PR com CI vermelho. Daqui eu só aviso o que terminar ou precisar de você.', start: -399, dur: 1 },
        { k: 'batch', id: 'b1', title: 'CI dos PRs de frete', tasks: ['w01', 'w02', 'w03', 'w04'] },
      )
    },
    events: s.build(),
    end: 21,
    shots: [[3.6, 'manha'], [7.6, 'chegando'], [11.4, 'precisa-de-voce'], [12.4, 'painel']],
  }
}

export const SCENES: Scene[] = [simples(), fundo(), contorna(), inconclusiva(), agente(), cartoes(), contaminado(), merge(), duas(), tarefa(), painel(), diaCheio(), reaberto(), ...NOVAS]
