// A tela de configurações, no desenho do Obsidian: as seções à esquerda e, à direita, uma linha por
// configuração, com o nome em negrito, uma frase que explica e o controle à direita. Só aparece o que
// existe. Quem guarda é o núcleo (`app.toml`): cada troca vai a ele inteira, e a tela mostra o que ele
// devolve. Abre pela engrenagem do topo ou Ctrl+, e fecha com Esc.
import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react'
import type { AppInfo } from './core'
import { Icon } from './icons'
import type { Notifications } from './protocol/Notifications'
import type { Reading } from './protocol/Reading'
import type { Rule } from './protocol/Rule'
import type { RuleChange } from './protocol/RuleChange'
import type { Settings } from './protocol/Settings'
import type { Sound } from './protocol/Sound'
import type { Theme } from './protocol/Theme'
import type { Tone } from './protocol/Tone'
import type { Voice } from './protocol/Voice'
import type { VoiceStatus } from './protocol/VoiceStatus'
import Rules from './Rules'
import type { Need } from './VoiceModal'
import { play, type Kind } from './sound'
import { LAYOUTS, PALETTES } from './themes'
import { observeSystemVoices } from './voice'
import './settings.css'

const SECTIONS = ['Aparência', 'Conversa', 'Leitura', 'Editor', 'Sons', 'Voz', 'Notificações', 'Agenda', 'Análises', 'Regras', 'Atalho', 'Sobre'] as const
type Section = (typeof SECTIONS)[number]

const THEMES: [Theme, string][] = [
  ['sistema', 'Do sistema'],
  ['claro', 'Claro'],
  ['escuro', 'Escuro'],
]

const READING: [Reading, string, string][] = [
  ['no-fim', 'Acompanhar quando estiver no fim', 'Segue o fim só se você já estava nele. Fora do fim, a conversa fica parada e um botão leva ao que chegou.'],
  ['sempre', 'Acompanhar sempre', 'A conversa vai sempre para o fim quando chega coisa nova, inclusive o texto que chega palavra por palavra.'],
  ['no-lugar', 'Ficar no lugar', 'A conversa nunca anda sozinha: o que chega aparece abaixo, e um botão «novas ↓» leva até lá.'],
]

const TONES: [Tone, string][] = [
  ['gota', 'Gota'],
  ['sino', 'Sino'],
  ['bolha', 'Bolha'],
  ['acorde', 'Acorde'],
]

const SOUNDS: [Kind, string, string][] = [
  ['reply', 'A resposta terminou', 'Quando o leme acaba de responder.'],
  ['task', 'Uma tarefa terminou', 'Quando uma pesquisa ou um trabalho termina, pronto ou não.'],
  ['asks', 'Precisa de você', 'Quando um trabalho pergunta algo, um cartão espera o seu Enter ou chega a hora de um lembrete.'],
]

const NOTICES: [Exclude<keyof Notifications, 'unfocused_only'>, string, string][] = [
  ['question', 'Um trabalho pergunta algo', 'Quando um trabalho para numa pergunta e espera a sua resposta.'],
  ['card', 'Um cartão espera o seu Enter', 'Quando o leme prepara algo que sai para outras pessoas e só vai com a sua aprovação.'],
  ['task', 'Uma tarefa terminou', 'Quando uma pesquisa ou um trabalho termina, pronto ou não.'],
  ['agenda', 'A agenda chama você', 'Quando chega a hora de um lembrete ou uma ordem agendada acha novidade.'],
]

const DICT: Record<string, string> = {
  baixando: 'baixando o dicionário…',
  falhou: 'sem dicionário: não marca erros. O leme tenta baixar de novo sozinho.',
}

const names = new Intl.DisplayNames(['pt-BR'], { type: 'language' })
const named = (code: string) => {
  try {
    return names.of(code) ?? code
  } catch {
    return code
  }
}

/** O clique no fundo escurecido fecha o diálogo. Só conta se o botão desceu e subiu no fundo: o arrasto
 * que começa dentro (selecionando texto) e termina fora não fecha. */
export function useBackdrop(close: () => void) {
  const at = useRef({ down: false, up: false })
  const hit = (e: MouseEvent) => e.target === e.currentTarget
  return {
    onMouseDown: (e: MouseEvent) => void (at.current.down = hit(e)),
    onMouseUp: (e: MouseEvent) => void (at.current.up = hit(e)),
    onClick: () => {
      if (at.current.down && at.current.up) close()
      at.current = { down: false, up: false }
    },
  }
}

type Props = {
  s: Settings
  app: AppInfo | null
  voiceStatus: VoiceStatus | null
  speaking: boolean
  testVoice: (v: Voice) => void
  stopVoice: () => void
  withVoice: (need: Need, label: string | null, go: () => void) => void
  refreshVoice: () => void
  patchVoice: (part: Partial<Voice>) => void
  change: (s: Settings) => void
  rules: Rule[]
  changeRule: (c: RuleChange) => void
  close: () => void
}

export default function SettingsView({ s, app, voiceStatus, speaking, testVoice, stopVoice, withVoice, refreshVoice, patchVoice, change, rules, changeRule, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [at, setAt] = useState<Section>('Aparência')
  useEffect(() => {
    dialog.current?.showModal()
  }, [])
  // O campo que se salva ao sair é salvo antes do Esc fechar.
  const backdrop = useBackdrop(() => dialog.current?.close())
  return (
    <dialog
      ref={dialog}
      className="settings"
      aria-label="Configurações"
      data-testid="configuracoes"
      onCancel={() => (document.activeElement as HTMLElement | null)?.blur()}
      onClose={close}
      {...backdrop}
    >
      <nav>
        <p className="s-title">Configurações</p>
        {SECTIONS.map((x) => (
          <button key={x} aria-current={x === at ? 'page' : undefined} onClick={() => setAt(x)}>
            {x}
          </button>
        ))}
      </nav>
      <section className="s-body" data-testid={`secao-${at}`}>
        <header>
          <h2>{at}</h2>
          <button className="ghost s-close" aria-label="Fechar" onClick={() => dialog.current?.close()}>
            <Icon n="x" size={16} />
          </button>
        </header>
        {at === 'Aparência' && (
          <>
            <Row name="Disposição" says="Fio: o painel das tarefas fica à direita da conversa. Doca: o trabalho que roda vira ladrilhos acima da caixa de mensagem, e o painel abre numa gaveta.">
              <div className="palettes" role="radiogroup" aria-label="Disposição">
                {LAYOUTS.map(([l, n]) => (
                  <button key={l} role="radio" aria-checked={s.layout === l} className="palette" onClick={() => change({ ...s, layout: l })}>
                    <span className={`wire ${l}`} aria-hidden="true">
                      <i />
                      <i />
                      <i />
                    </span>
                    {n}
                  </button>
                ))}
              </div>
            </Row>
            <Row name="Cores" says="O jeito de colorir a tela. Vale para o claro e para o escuro.">
              <div className="palettes" role="radiogroup" aria-label="Cores">
                {PALETTES.map(([p, n]) => (
                  <button key={p} role="radio" aria-checked={s.palette === p} className="palette" onClick={() => change({ ...s, palette: p })}>
                    <span className="swatch" data-palette={p} aria-hidden="true">
                      <i />
                      <i />
                      <i />
                      <i />
                    </span>
                    {n}
                  </button>
                ))}
              </div>
            </Row>
            <Row name="Claro ou escuro" says="Claro, escuro ou o do sistema, que acompanha o sistema quando ele troca.">
              <Choose label="Claro ou escuro" value={s.theme} list={THEMES} pick={(theme) => change({ ...s, theme })} />
            </Row>
          </>
        )}
        {at === 'Conversa' && (
          <Row name="Modo de leitura" says={READING.find(([r]) => r === s.reading)?.[2] ?? ''}>
            <Choose label="Modo de leitura" value={s.reading} list={READING.map(([r, n]) => [r, n])} pick={(reading) => change({ ...s, reading })} />
          </Row>
        )}
        {at === 'Leitura' && <Folders s={s} change={change} />}
        {at === 'Editor' && <Editor s={s} app={app} change={change} />}
        {at === 'Sons' && <Sounds s={s} change={change} />}
        {at === 'Voz' && (
          <VoiceSection
            s={s}
            status={voiceStatus}
            speaking={speaking}
            testVoice={testVoice}
            stopVoice={stopVoice}
            withVoice={withVoice}
            refreshVoice={refreshVoice}
            patchVoice={patchVoice}
            change={change}
          />
        )}
        {at === 'Notificações' && <Notifying s={s} change={change} />}
        {at === 'Agenda' && <Agenda s={s} change={change} />}
        {at === 'Análises' && <Analyses s={s} change={change} />}
        {at === 'Regras' && <Rules rules={rules} change={changeRule} />}
        {at === 'Atalho' && <Shortcut app={app} />}
        {at === 'Sobre' && (
          <>
            <Row name="Versão" says="A versão do leme instalada.">
              <span className="s-value" data-testid="versao">
                {app ? `leme ${app.version}` : '…'}
              </span>
            </Row>
            <Row name="Atualização" says="O leme procura a versão nova no GitHub ao abrir e a cada 4 horas, e a instala quando você fechar.">
              <span className="s-value" data-testid="atualizacao">
                {app?.update ?? '…'}
              </span>
            </Row>
          </>
        )}
      </section>
    </dialog>
  )
}

/** `wide`: o controle vai embaixo da descrição, na largura toda (listas de caminhos). */
function Row({ name, says, children, wide }: { name: string; says: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <div className={wide ? 'setting wide' : 'setting'}>
      <div className="s-info">
        <b>{name}</b>
        <p>{says}</p>
      </div>
      <div className="s-ctl">{children}</div>
    </div>
  )
}

function Choose<T extends string>({ label, value, list, pick }: { label: string; value: T; list: [T, string][]; pick: (v: T) => void }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => pick(e.target.value as T)}>
      {list.map(([v, n]) => (
        <option key={v} value={v}>
          {n}
        </option>
      ))}
    </select>
  )
}

function Switch({ label, on, flip }: { label: string; on: boolean; flip: (on: boolean) => void }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={on} onChange={(e) => flip(e.target.checked)} />
}

/** A verificação ortográfica e os idiomas dela: os escolhidos em fichas, com o estado do dicionário
 * de cada um, e a lista dos que o Chromium tem para acrescentar. */
function Editor({ s, app, change }: { s: Settings; app: AppInfo | null; change: (s: Settings) => void }) {
  const rest = (app?.languages ?? []).filter((l) => !s.languages.includes(l))
  return (
    <>
      <Row name="Verificação ortográfica" says="Marca as palavras erradas na caixa de mensagem; o botão direito traz as sugestões.">
        <Switch label="Verificação ortográfica" on={s.spellcheck} flip={(spellcheck) => change({ ...s, spellcheck })} />
      </Row>
      {s.spellcheck && (
        <Row
          name="Idiomas"
          says="Os dicionários da verificação. Na primeira vez, cada um vem do servidor do Google e fica guardado no leme."
        >
          <div className="langs">
            <ul data-testid="idiomas">
              {s.languages.map((l) => {
                const state = app && !app.languages.includes(l) ? 'indisponível' : DICT[app?.dictionaries[l] ?? '']
                return (
                  <li key={l} className={state ? 'warn' : ''}>
                    <span>{named(l)}</span>
                    {state && <small>{state}</small>}
                    <button className="ghost" aria-label={`Tirar ${named(l)}`} onClick={() => change({ ...s, languages: s.languages.filter((x) => x !== l) })}>
                      <Icon n="x" size={12} />
                    </button>
                  </li>
                )
              })}
            </ul>
            <select aria-label="Acrescentar idioma" value="" onChange={(e) => e.target.value && change({ ...s, languages: [...s.languages, e.target.value] })}>
              <option value="">Acrescentar idioma…</option>
              {rest
                .map((l) => [l, named(l)])
                .sort((a, b) => a[1].localeCompare(b[1], 'pt-BR'))
                .map(([l, n]) => (
                  <option key={l} value={l}>
                    {n}
                  </option>
                ))}
            </select>
          </div>
        </Row>
      )}
    </>
  )
}

/** Um caminho numa linha só: o que não cabe some no meio (o começo e o fim identificam a pasta). */
function Path({ path }: { path: string }) {
  // O fim identifica a pasta: fica inteiro (a última parte, com a barra, ou os últimos 24 caracteres).
  const last = path.lastIndexOf('/', path.length - 2)
  const cut = path.length - last > 24 ? path.length - 24 : Math.max(last, 0)
  return (
    <span className="path">
      <span className="path-head">{path.slice(0, cut)}</span>
      <span className="path-tail">{path.slice(cut)}</span>
    </span>
  )
}

/** As pastas que o leme lê além das dos repositórios: as que existem, uma ficha cada, e o campo que
 * acrescenta outra (o caminho como se escreve no terminal, `~/notas`). Quem confere e limpa é o núcleo. */
function Folders({ s, change }: { s: Settings; change: (s: Settings) => void }) {
  const [typed, setTyped] = useState('')
  const add = () => {
    const f = typed.trim()
    if (f) change({ ...s, folders: [...s.folders, f] })
    setTyped('')
  }
  return (
    <Row
      wide
      name="Pastas que o leme lê"
      says="Além das pastas dos repositórios, o leme lê estas para responder: o índice de cada uma vai com a conversa, e ele procura nelas antes de dizer que não sabe. Os arquivos de segredo (.env, chaves, credenciais) continuam fora, e a sua pasta pessoal inteira não entra. Acrescente só uma pasta em que você confia: o leme passa a aceitar as configurações que vieram nela."
    >
      <div className="folders">
        <ul data-testid="pastas">
          {s.folders.map((f) => (
            <li key={f} title={f}>
              <Path path={f} />
              <button className="ghost" aria-label={`Tirar ${f}`} onClick={() => change({ ...s, folders: s.folders.filter((x) => x !== f) })}>
                <Icon n="x" size={12} />
              </button>
            </li>
          ))}
        </ul>
        <form
          onSubmit={(e) => {
            e.preventDefault()
            add()
          }}
        >
          <input type="text" aria-label="Acrescentar pasta" placeholder="~/notas" value={typed} onChange={(e) => setTyped(e.target.value)} />
        </form>
      </div>
    </Row>
  )
}

/** Os tetos de custo das ordens agendadas, em dólares: o de cada vez que uma roda e o do dia, todas
 * somadas. O valor vai ao núcleo quando se sai do campo ou com Enter, e a tela mostra o que ele
 * guardou (entre 0 e 5 por vez, 0 e 50 por dia). */
function Agenda({ s, change }: { s: Settings; change: (s: Settings) => void }) {
  return (
    <>
      <Row name="Teto por vez" says="Quanto a pesquisa de uma ordem agendada pode gastar cada vez que roda. Passou, ela para com o que tinha.">
        <Money label="Teto por vez" value={s.agenda.per_run_usd} set={(per_run_usd) => change({ ...s, agenda: { ...s.agenda, per_run_usd } })} />
      </Row>
      <Row name="Teto por dia" says="Quanto todas as ordens agendadas podem gastar num dia. Passou, nenhuma roda até amanhã, e o leme avisa uma vez.">
        <Money label="Teto por dia" value={s.agenda.per_day_usd} set={(per_day_usd) => change({ ...s, agenda: { ...s.agenda, per_day_usd } })} />
      </Row>
    </>
  )
}

/** As análises que o leme abre nas pastas dos repositórios: quanto tempo parada até parar (e ficar
 * para retomar), os tetos de custo de cada uma e do dia, e quantas ficam abertas ao mesmo tempo. A
 * tela mostra o que o núcleo guardou (1 a 240 min, até US$ 100 por análise e 300 por dia, 1 a 10). */
function Analyses({ s, change }: { s: Settings; change: (s: Settings) => void }) {
  const l = s.sessions
  const set = (part: Partial<Settings['sessions']>) => change({ ...s, sessions: { ...l, ...part } })
  return (
    <>
      <Row name="Para depois de" says="Parada esse tempo, a análise escreve na memória da frente um resumo do que fez e para. Ela fica no painel, e a próxima mensagem do assunto a retoma de onde parou.">
        <Count label="Para depois de" value={l.idle_min} unit="min" set={(idle_min) => set({ idle_min })} />
      </Row>
      <Row name="Teto por análise" says="Quanto uma análise pode gastar do começo ao fim. Perto dele, o leme avisa; nele, ela não recebe mais pedidos.">
        <Money label="Teto por análise" value={l.per_session_usd} set={(per_session_usd) => set({ per_session_usd })} />
      </Row>
      <Row name="Teto por dia" says="Quanto todas as análises podem gastar num dia. Perto dele, o leme avisa; nele, nenhuma abre nem recebe pedido até amanhã.">
        <Money label="Teto das análises por dia" value={l.per_day_usd} set={(per_day_usd) => set({ per_day_usd })} />
      </Row>
      <Row name="Abertas ao mesmo tempo" says="Quantas análises ficam abertas. Para abrir mais uma, a parada há mais tempo para, com o resumo, e fica para retomar.">
        <Count label="Abertas ao mesmo tempo" value={l.max_alive} unit="" set={(max_alive) => set({ max_alive })} />
      </Row>
    </>
  )
}

/** A notificação do sistema de cada acontecimento, e se ela sai só com a janela fora de foco. Seguidas,
 * elas se juntam numa só («3 terminaram»), e o clique leva ao que aconteceu. */
function Notifying({ s, change }: { s: Settings; change: (s: Settings) => void }) {
  const n = s.notifications
  const set = (k: keyof Notifications, on: boolean) => change({ ...s, notifications: { ...n, [k]: on } })
  return (
    <>
      {NOTICES.map(([k, name, says]) => (
        <Row key={k} name={name} says={says}>
          <Switch label={name} on={n[k]} flip={(on) => set(k, on)} />
        </Row>
      ))}
      <Row
        name="Só com a janela fora de foco"
        says="Com o leme na frente, fica só o som. Desligada, a notificação sai também com ele na frente. Seguidas, elas se juntam numa só, e o clique leva ao que aconteceu."
      >
        <Switch label="Só com a janela fora de foco" on={n.unfocused_only} flip={(on) => set('unfocused_only', on)} />
      </Row>
    </>
  )
}

/** Um número inteiro, com a unidade ao lado: vai ao núcleo quando se sai do campo ou com Enter. */
function Count({ label, value, unit, set }: { label: string; value: number; unit: string; set: (v: number) => void }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  const commit = () => {
    const v = Number(text)
    if (Number.isInteger(v) && v !== value) set(v)
    else setText(String(value))
  }
  return (
    <label className="money">
      <input aria-label={label} inputMode="numeric" value={text} onChange={(e) => setText(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === 'Enter' && commit()} />
      {unit}
    </label>
  )
}

/** Dólares como se escrevem aqui: «0,30». */
const usd = (v: number) => v.toFixed(2).replace('.', ',')

function Money({ label, value, set }: { label: string; value: number; set: (v: number) => void }) {
  const [text, setText] = useState(usd(value))
  useEffect(() => setText(usd(value)), [value])
  const commit = () => {
    const v = Number(text.replace(',', '.'))
    if (Number.isFinite(v) && v !== value) set(v)
    else setText(usd(value))
  }
  return (
    <label className="money">
      US$
      <input
        aria-label={label}
        inputMode="decimal"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === 'Enter' && commit()}
      />
    </label>
  )
}

/** O atalho do sistema que traz o leme para a frente. Quando o leme não ouve a tecla (no Wayland, ou
 * outro programa já a usa), uma frase diz como ligá-la pelo sistema ao comando que acorda o leme. */
function Shortcut({ app }: { app: AppInfo | null }) {
  const k = app?.shortcut
  const how = k && (
    <>
      ligue a tecla que quiser a <code className="s-cmd">{k.command}</code> nas configurações do sistema, em Teclado › Atalhos personalizados.
    </>
  )
  const why = { wayland: <>No Wayland o sistema não deixa o leme ouvir o teclado: {how}</>, ocupado: <>Outro programa já usa {k?.keys}: {how}</> }
  return (
    <Row
      name="Abrir o leme"
      says={
        <>
          Traz a janela do leme para a frente, de qualquer programa, com o cursor na caixa de mensagem.
          {k && (k.state === 'wayland' || k.state === 'ocupado') && <span data-testid="atalho-como"> {why[k.state]}</span>}
        </>
      }
    >
      <span className="s-value" data-testid="atalho">
        {!k ? '…' : k.state === 'ligado' ? k.keys.split('+').map((x) => <kbd key={x}>{x}</kbd>) : k.state === 'dev' ? 'só no app instalado' : 'pelo sistema'}
      </span>
    </Row>
  )
}

/** O volume e um som para cada acontecimento: ligar ou desligar, escolher e ouvir. O volume vai ao
 * núcleo quando se solta a barra (e não a cada passo do arrasto), e toca o som da resposta para ouvir
 * como ficou; enquanto a seção está aberta, a barra é dela. */
function Sounds({ s, change }: { s: Settings; change: (s: Settings) => void }) {
  const [volume, setVolume] = useState(s.sounds.volume)
  const set = (k: Kind, sound: Sound) => change({ ...s, sounds: { ...s.sounds, [k]: sound } })
  const commit = () => {
    if (volume === s.sounds.volume) return
    change({ ...s, sounds: { ...s.sounds, volume } })
    play(s.sounds.reply.tone, volume)
  }
  return (
    <>
      <Row name="Volume" says="O volume de todos os sons do leme.">
        <input
          type="range"
          aria-label="Volume"
          min={0}
          max={1}
          step={0.05}
          value={volume}
          onChange={(e) => setVolume(Number(e.target.value))}
          onPointerUp={commit}
          onKeyUp={commit}
        />
      </Row>
      {SOUNDS.map(([k, name, says]) => {
        const sound = s.sounds[k]
        return (
          <Row key={k} name={name} says={says}>
            <button className="ghost s-play" aria-label={`Ouvir ${name.toLowerCase()}`} onClick={() => play(sound.tone, s.sounds.volume)}>
              <Icon n="tocar" size={13} />
            </button>
            <Choose label={`Som de ${name.toLowerCase()}`} value={sound.tone} list={TONES} pick={(tone) => set(k, { ...sound, tone })} />
            <Switch label={name} on={sound.on} flip={(on) => set(k, { ...sound, on })} />
          </Row>
        )
      })}
    </>
  )
}

const VOICE_ENGINES: [string, string][] = [
  ['sistema', 'Do sistema (imediato, 0 MB)'],
  ['local', 'Offline (português, no seu computador)'],
]

const STT_LANGS: [string, string][] = [
  ['pt', 'Português'],
  ['en', 'Inglês'],
  ['es', 'Espanhol'],
  ['auto', 'Automático'],
]

const LOCAL_SPEAKERS: [string, string][] = Array.from({ length: 10 }, (_, i) => [String(i), `Locutor ${i + 1}`])

/** Leitura das respostas em voz alta (TTS) e entrada por microfone (STT): todas as opções vão ao
 * núcleo e ficam salvas em `app.toml`. */
function VoiceSection({
  s,
  status,
  speaking,
  testVoice,
  stopVoice,
  withVoice,
  refreshVoice,
  patchVoice,
  change,
}: {
  s: Settings
  status: VoiceStatus | null
  speaking: boolean
  testVoice: (v: Voice) => void
  stopVoice: () => void
  withVoice: (need: Need, label: string | null, go: () => void) => void
  refreshVoice: () => void
  patchVoice: (part: Partial<Voice>) => void
  change: (s: Settings) => void
}) {
  const v = s.voice
  const [rate, setRate] = useState(v.tts_rate)
  const [volume, setVolume] = useState(v.tts_volume)
  const [sysVoices, setSysVoices] = useState<SpeechSynthesisVoice[]>([])
  useEffect(() => setRate(v.tts_rate), [v.tts_rate])
  useEffect(() => setVolume(v.tts_volume), [v.tts_volume])
  useEffect(() => observeSystemVoices(setSysVoices), [])
  useEffect(() => refreshVoice(), [refreshVoice])

  const set = (part: Partial<Voice>) => change({ ...s, voice: { ...v, ...part } })
  const commitRate = () => {
    if (rate !== v.tts_rate) set({ tts_rate: rate })
  }
  const commitVolume = () => {
    if (volume !== v.tts_volume) set({ tts_volume: volume })
  }

  const voiceOptions: [string, string][] =
    v.tts_engine === 'local'
      ? LOCAL_SPEAKERS
      : [
          ['', 'Automática (pt-BR)'],
          // Só as locais: uma voz `localService === false` nunca é usada (`pickSystemVoice`).
          ...sysVoices.filter((sv) => sv.localService).map((sv) => [sv.name, `${sv.name} (${sv.lang})`] as [string, string]),
        ]
  const currentVoice = voiceOptions.some(([id]) => id === v.tts_voice) ? v.tts_voice : voiceOptions[0][0]
  const needsDownload = status ? !status.stt_ready || !status.tts_local_ready : false
  // Uma opção que depende do motor só liga com ele pronto; sem ele, o modal oferece baixar e ligar.
  const needing = (need: Need, part: Partial<Voice>) => withVoice(need, 'Ligar agora', () => patchVoice(part))
  const engine = !status ? '' : status.downloading ? 'baixando' : needsDownload ? 'não instalado' : status.stt_engine === 'comando local' && status.tts_local_engine === 'comando local' ? 'o seu comando' : 'instalado'

  return (
    <>
      <Row
        name="Ler respostas automaticamente"
        says="Lê em voz alta cada resposta nova do leme assim que ela termina. Nunca lê o histórico antigo ao abrir o app."
      >
        <Switch label="Ler respostas automaticamente" on={v.tts_auto} flip={(tts_auto) => (tts_auto && v.tts_engine === 'local' ? needing('tts', { tts_auto }) : set({ tts_auto }))} />
      </Row>
      <Row
        name="Motor de voz"
        says={
          <>
            Do sistema funciona na hora, sem baixar nada. Offline usa uma voz em português que roda no seu computador.
            {status && (
              <span className="s-voice-meta" data-testid="voz-estado">
                Motor de voz offline (microfone e leitura): {engine}
              </span>
            )}
          </>
        }
      >
        <div className="s-voice-col">
          <Choose
            label="Motor de voz"
            value={v.tts_engine}
            list={VOICE_ENGINES}
            pick={(tts_engine) => (tts_engine === 'local' ? needing('tts', { tts_engine, tts_voice: '' }) : set({ tts_engine, tts_voice: '' }))}
          />
          {needsDownload && (
            <button className="ghost s-download" data-testid="baixar-voz" onClick={() => withVoice('both', null, () => {})}>
              {status?.downloading ? 'Ver o download' : 'Baixar motor offline'}
            </button>
          )}
        </div>
      </Row>
      <Row name="Voz" says="A voz usada na leitura das respostas.">
        <Choose label="Voz" value={currentVoice} list={voiceOptions} pick={(tts_voice) => set({ tts_voice })} />
      </Row>
      <Row name="Velocidade" says="Ritmo da fala, de 0,75× a 1,75×.">
        <span className="s-num" data-testid="voz-velocidade">
          {rate.toFixed(2).replace('.', ',')}×
        </span>
        <input
          type="range"
          aria-label="Velocidade da voz"
          min={0.75}
          max={1.75}
          step={0.05}
          value={rate}
          onChange={(e) => setRate(Number(e.target.value))}
          onPointerUp={commitRate}
          onKeyUp={commitRate}
        />
      </Row>
      <Row name="Volume da voz" says="Volume da leitura em voz alta.">
        <input
          type="range"
          aria-label="Volume da voz"
          min={0}
          max={1}
          step={0.05}
          value={volume}
          onChange={(e) => setVolume(Number(e.target.value))}
          onPointerUp={commitVolume}
          onKeyUp={commitVolume}
        />
        <button
          className="ghost s-test-voice"
          data-testid="testar-voz"
          onClick={() => (speaking ? stopVoice() : testVoice({ ...v, tts_rate: rate, tts_volume: volume }))}
        >
          <Icon n={speaking ? 'parar' : 'tocar'} size={13} />
          {speaking ? 'Parar' : 'Testar voz'}
        </button>
      </Row>
      <Row name="Idioma da transcrição" says="Idioma esperado ao falar pelo microfone (Ctrl+Shift+M).">
        <Choose label="Idioma da transcrição" value={v.stt_lang} list={STT_LANGS} pick={(stt_lang) => set({ stt_lang })} />
      </Row>
      <Row
        name="Enviar automaticamente após falar"
        says="Envia a mensagem logo depois de transcrever. Desligado (padrão), o texto entra na caixa para você revisar. Cartões de aprovação nunca são confirmados por voz."
      >
        <Switch label="Enviar automaticamente após falar" on={v.stt_auto_send} flip={(stt_auto_send) => (stt_auto_send ? needing('stt', { stt_auto_send }) : set({ stt_auto_send }))} />
      </Row>
    </>
  )
}
