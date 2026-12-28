// Um trabalho que só leu e para numa pergunta no fim de uma mensagem longa, numa pasta cuja branch já
// trazia muitos arquivos mudados: o que o CLI, o git e a pasta de dados mostram dele, sintéticos.
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'

/** O que ele pede, na última seção da mensagem, sem «?», com um link comprido e formatação. */
const LINK = `https://exemplo.com/medidas/${'importacao-em-lote-'.repeat(12)}fim`
const RAW = `Diga qual das duas eu faço **primeiro**: criar o índice único em \`tabela_pedidos\` já, com a importação parada por uns dois minutos, ou limpar as linhas repetidas antes e criar o índice depois, sem parar nada, mas com mais um dia de duplicação. As medidas estão em ${LINK}`
export const ASKED = RAW.replace(/\*\*|`/g, '')
/** A pergunta como a tela a desenha: o endereço solto num nome curto. */
export const SHOWN = ASKED.replace(LINK, `${LINK.slice('https://'.length, 'https://exemplo.com'.length + 31)}…`)
const found = 'A importação em lote grava um pedido por linha e só confere a chave depois de gravar, então duas linhas com a mesma chave no mesmo lote passam as duas. O webhook confere antes e não duplica. '
export const MESSAGE = [
  '**O que encontrei**',
  'Será que o webhook também duplica? Não: li os dois caminhos e só o lote repete a chave.',
  ...Array.from({ length: 6 }, (_, i) => `${i + 1}. ${found.repeat(6).trim()}`),
  '```sql\nSELECT chave, count(*) FROM tabela_pedidos GROUP BY chave HAVING count(*) > 1;\n```',
  '**Próximo passo**',
  RAW,
  '- Criar o índice já\n- Limpar antes',
  '---',
  'P.S. O teste do frete também falha na principal, por outro motivo.',
].join('\n\n')

export function seedLongAsk(demo: string) {
  const id = 'd0c0b101'
  const now = Date.now()
  const repo = path.join(demo, 'loja-lote')
  const env = { ...process.env, GIT_AUTHOR_DATE: '2026-12-01T10:00:00Z', GIT_COMMITTER_DATE: '2026-12-01T10:00:00Z' }
  const git = (...args: string[]) => execFileSync('git', ['-C', repo, '-c', 'user.name=demo', '-c', 'user.email=demo@example.com', '-c', 'commit.gpgsign=false', ...args], { env })
  const put = (file: string, body: string) => {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, body)
  }
  put(path.join(repo, 'README.md'), '# loja\n')
  git('init', '-q', '-b', 'feat/lote')
  git('add', '.')
  git('commit', '-qm', 'loja')
  git('update-ref', 'refs/remotes/origin/main', 'HEAD')
  for (let i = 0; i < 40; i++) put(path.join(repo, `gerado/tabela_${i}.sql`), 'INSERT INTO tabela_pedidos VALUES (1);\n'.repeat(900 - i))
  git('add', '.')
  git('commit', '-qm', 'o que a branch já trazia')

  const session = `${id}-0000-4000-8000-000000000000`
  const line = (type: string, uuid: string, at: number, text: string) =>
    JSON.stringify({ type, uuid, sessionId: session, timestamp: new Date(at).toISOString(), message: { role: type, stop_reason: type === 'assistant' ? 'end_turn' : null, content: [{ type: 'text', text }] } }) + '\n'
  const began = now + 2_000
  const transcript = path.join(demo, 'claude', 'projects', repo.replace(/[^A-Za-z0-9]/g, '-'), `${session}.jsonl`)
  put(
    transcript,
    line('user', 'u0', began, 'Leia inteiro o briefing') +
      line('assistant', 'a0', began + 10, 'Plano:\n- Ler a importação\n- Ler o webhook\n- Comparar os dois\n- Dizer o que fazer\n\nLendo a importação.') +
      line('assistant', 'a1', began + 20, `Passo 4: escrevendo o que achei.\n\n${MESSAGE}`),
  )
  const bg = (ext: string, body: string) => put(path.join(demo, 'bg', `${id}.${ext}`), body)
  bg('pasta', repo)
  bg('inicio', String(began))
  bg('pergunta', String(began))
  bg('nome', 'leme · por que o lote duplica')
  const task = {
    id: 'trabalho:longa', kind: 'trabalho', title: 'por que o lote duplica', ws: 'pedidos', state: 'rodando', place: 'loja', started_at: began, since: '',
    detail: [`pasta ${repo}`, 'modelo sonnet · esforço high'], pergunta: 'Leia a importação em lote e o webhook, compare os dois e diga por que o lote duplica. Não mude nada.',
    repos: ['acme/loja'], cli: id, conversa: session, pasta: repo,
  }
  put(path.join(demo, 'data', 'tarefas', 'trabalho_longa.json'), JSON.stringify(task))
  return { transcript, line }
}
