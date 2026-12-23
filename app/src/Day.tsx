// O cartão do dia: na primeira abertura, o que espera a pessoa, o que saiu enquanto o leme esteve fechado e o que vem
// hoje. Do núcleo vêm os PRs que mudaram e desde quando; as perguntas, os trabalhos e a agenda a tela já tem, e por isso
// o que se resolve sai da lista.
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { HOUR, plain, type Chat, type Event } from './chat'
import { and } from './pieces'
import { Notice } from './Results'
import type { Does } from './Talk'
import { asked } from './tasks'
import './day.css'

type Line = { key: string; title: ReactNode; what: string }

/** O resumo de hoje vira o cartão. O de outro dia, ou o que uma versão antiga gravou sem os itens, segue uma linha: as
 * listas são as de agora, e nele estariam no dia errado. */
export const isToday = (e: Event) => e.kind === 'resumo' && e.since !== null && new Date(e.at).toDateString() === new Date().toDateString()

/** O que mudou num PR e é notícia mesmo que nada espere a pessoa. O resto (CI vermelho, conflito, review pedido) só interessa
 * enquanto espera, e aí está em «Espera você». */
const NEWS = ['aprovado', 'comentado', 'voltou ao verde']
/** Como o núcleo diz que uma tarefa parou sem a pessoa mandar. */
const CUT = /^(parou (sem terminar|antes de começar)|o limite)/
/** Quantas linhas uma lista mostra antes do «Mostrar as N». */
const MANY = 6

/** « às 08:40», com o dia quando faz mais de um. */
const came = (at: number, now: number) => {
  const [d, hour] = [new Date(at), new Date(at).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' })]
  return `${now - at < 24 * HOUR ? '' : ` em ${d.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit' })}`} às ${hour}`
}

export function Day({ e, chat, does }: { e: Event; chat: Chat; does: Does }) {
  const elo = (title: string, go: () => void) => (
    <button className="elo" onClick={go}>
      {title}
    </button>
  )
  const jobs = Object.values(chat.tasks)
    .filter((t) => t.kind === 'trabalho' || t.kind === 'pesquisa')
    .map((t) => ({ t, end: t.done_at ?? t.ended_at ?? 0 }))
    // Desde a última passada: pela hora em que o leme viu o fim. A última mensagem de quem parou pode ser de bem antes.
    .filter(({ t }) => (t.ended_at ?? 0) > e.since!)
    .sort((a, b) => a.end - b.end)
  const wait: Line[] = [
    ...asked(chat).map((x) => ({ key: `${x.to.k}:${x.to.id}`, title: elo(x.title, () => (x.t?.open ? does.send(x.t.open) : does.go(x.to))), what: x.t ? 'responde uma pergunta' : x.what })),
    // O que falhou, ou parou sem a pessoa mandar: ela decide se continua.
    ...jobs.flatMap(({ t }): Line[] => {
      const said = t.summary?.split('\n')[0] ?? ''
      if (t.started_at > e.at || !(t.state === 'falhou' || (t.state === 'parado' && CUT.test(said)))) return []
      return [{ key: t.id, title: elo(t.title, () => t.open && does.send(t.open)), what: t.state === 'falhou' && !/^falhou/i.test(said) ? `falhou${said && `: ${said}`}` : said }]
    }),
    ...chat.waiting.map((w) => ({
      key: w.url,
      title: (
        <a className="elo" href={w.url} target="_blank" rel="noreferrer" title={w.title}>
          {w.name}
        </a>
      ),
      what: w.what,
    })),
  ]
  const waits = new Set(chat.waiting.map((w) => w.name))
  const prs = e.items.flatMap((i): Line[] => {
    const news = i.what.filter((x) => NEWS.includes(x))
    // O aprovado que a pessoa mergeou depois: a hora vem do painel dos PRs.
    const at = i.at ?? chat.prs.find((p) => p.url === i.url && p.state === 'entrou')?.at
    const what = at || i.what.includes('mergeado') ? `entrou${at ? came(at, e.at) : ''}` : waits.has(i.name) || !news.length ? null : and(news)
    return what ? [{ key: i.url, title: <b>{i.title || i.name}</b>, what: `${i.name} ${what}` }] : []
  })
  const told = new Set(e.items.map((i) => i.name))
  const works = jobs
    .filter(({ t, end }) => (t.state === 'pronto' || t.state === 'sem conclusão') && end < e.at && !t.prs.some((p) => told.has(p.name)))
    .map(({ t }): Line => ({ key: t.id, title: <b>{t.title}</b>, what: t.summary?.split('\n')[0] ?? t.state }))
  // O `when` de uma ordem que se repete diz o ritmo dela, e é o `next` que diz se a próxima é hoje.
  const next = chat.agenda.flatMap((s): Line[] => {
    const at = s.when.startsWith('hoje') ? s.when : s.next.startsWith('próxima às') ? s.next.replace('próxima', 'hoje') : null
    return at ? [{ key: s.id, title: <b>{s.title}</b>, what: at }] : []
  })
  const done = [...prs, ...works]
  // O cartão que muda acima da vista não empurra o que se lê: a rolagem anda o mesmo tanto. No fim, quem a leva é a leitura
  // (`useReading`). As listas abertas ficam aqui para a altura delas também contar.
  const [full, setFull] = useState<Record<string, boolean>>({})
  const card = useRef<HTMLElement>(null)
  const tall = useRef(0)
  useLayoutEffect(() => {
    const [now, was] = [card.current?.offsetHeight ?? 0, tall.current]
    tall.current = now
    if (!was || now === was) return
    const talk = card.current?.closest('[data-rola]')
    if (talk && talk.scrollHeight - talk.clientHeight - talk.scrollTop >= 2 && card.current!.getBoundingClientRect().bottom - (now - was) <= talk.getBoundingClientRect().top) talk.scrollTop += now - was
  })
  if (!wait.length && !done.length && !next.length) return <Notice e={e} open={does.send} />
  const [title] = /^Desde .*? às \d\d:\d\d/.exec(plain(e)) ?? ['Desde a última vez']
  const list = (name: string, lines: Line[], className?: string) => <List {...{ name, lines, className }} all={!!full[name]} turn={() => setFull((f) => ({ ...f, [name]: !f[name] }))} />
  return (
    <section className="dia" ref={card} data-testid="dia" data-m="dia" data-home="conversa" aria-label="resumo do dia">
      <h2>{title}</h2>
      {list('Espera você', wait, 'espera')}
      {list('Saiu', done)}
      {list('Vem hoje', next)}
    </section>
  )
}

function List({ name, lines, className, all, turn }: { name: string; lines: Line[]; className?: string; all: boolean; turn(): void }) {
  if (!lines.length) return null
  const cut = lines.length > MANY + 1
  return (
    <div className={className}>
      <h3>{name}</h3>
      <ul>
        {(all || !cut ? lines : lines.slice(0, MANY)).map((x) => (
          <li key={x.key}>
            {x.title}
            <span>{x.what}</span>
          </li>
        ))}
      </ul>
      {cut && (
        <button className="ghost resto" aria-expanded={all} onClick={turn}>
          {all ? 'Mostrar menos' : `Mostrar as ${lines.length}`}
        </button>
      )}
    </div>
  )
}
