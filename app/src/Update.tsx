// A janelinha de atualização: a versão, o que mudou na nova, o botão da vez e a chave «Atualizar sozinho». O passo vem
// do processo principal (`update.cjs`); aqui só se mostra e se pede. Nunca abre sozinha.
import { useMemo, useRef } from 'react'
import type { AppInfo, Update, UpdateAct } from './core'
import { useModal } from './focus'
import { Icon } from './icons'
import { releaseNotes } from './markdown'
import type { SessionRow } from './protocol/SessionRow'
import type { Task } from './protocol/Task'
import { useBackdrop } from './SettingsView'
import './settings.css'

/** O passo em poucas palavras, para a linha de Configurações › Sobre. */
export function updateLine({ step, version, checked }: Update): string {
  const at = checked ? ` · procurou às ${checked}` : ''
  return {
    fora: 'só no app instalado',
    parada: 'ainda não procurou',
    procurando: 'procurando…',
    'em-dia': `em dia${at}`,
    disponivel: `há a ${version}`,
    baixando: `baixando a ${version}…`,
    pronta: `a ${version} está baixada`,
    instalando: 'reiniciando…',
    erro: `falhou${at}`,
  }[step]
}

/** O botão da barra lateral, só quando há versão nova. */
export function updateButton(u: Update | undefined, open: () => void) {
  if (!u?.version || u.step === 'erro') return null
  const label = `Versão ${u.version} ${u.step === 'disponivel' ? 'disponível' : u.step === 'baixando' ? 'baixando' : 'pronta'}`
  return (
    <button data-testid="versao-nova" title={label} onClick={open}>
      <Icon n="subir" size={16} />
      <span>{label}</span>
    </button>
  )
}

/** O que acontece, ao reiniciar, com o que está em andamento (o que o núcleo faz ao fechar: `chat.rs`, `stop`). */
export function stopping(busy: boolean, tasks: Task[], analyses: SessionRow[]): string[] {
  const run = (kind: string) => tasks.some((t) => t.state === 'rodando' && t.kind === kind)
  const acting = tasks.some((t) => t.state === 'rodando' && !['trabalho', 'pesquisa', 'analise', 'versao'].includes(t.kind))
  return [
    busy && 'A resposta em andamento para no meio; o leme retoma o seu pedido quando reabrir.',
    run('pesquisa') && 'A pesquisa em andamento para e não recomeça sozinha.',
    (run('analise') || analyses.some((a) => a.busy)) && 'A análise em andamento para e continua quando o leme reabrir.',
    acting && 'O que você aprovou e ainda está sendo feito pode ficar sem confirmação: confira no destino.',
    run('trabalho') && 'Os trabalhos nos repositórios continuam rodando.',
  ].filter((x): x is string => !!x)
}

type Props = {
  app: AppInfo | null
  auto: boolean
  flip: (on: boolean) => void
  act: (a: UpdateAct) => void
  stops: string[]
  close: () => void
}

export default function UpdateDialog({ app, auto, flip, act, stops, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  useModal(dialog)
  const backdrop = useBackdrop(() => dialog.current?.close())
  const u: Update = app?.update ?? { step: 'parada' }
  const { step, version, checked } = u
  const notes = useMemo(() => u.notes && releaseNotes(u.notes), [u.notes])
  const says = {
    fora: 'A atualização só roda no app instalado.',
    parada: 'O leme ainda não procurou uma versão nova.',
    procurando: 'Procurando uma versão nova…',
    'em-dia': 'O leme está em dia.',
    disponivel: `Há uma versão nova, a ${version}.`,
    baixando: `Baixando a ${version}: ${u.percent ?? 0}%`,
    pronta: auto ? `A ${version} está baixada e entra quando você fechar o leme.` : `A ${version} está baixada e só entra quando você clicar em «Reiniciar e atualizar».`,
    instalando: 'Reiniciando para atualizar…',
    erro: u.error,
  }[step]
  const button: [string, UpdateAct | null] | null = {
    fora: null,
    parada: ['Procurar agora', 'check'],
    procurando: ['Procurando…', null],
    'em-dia': ['Procurar agora', 'check'],
    disponivel: [`Baixar a ${version}`, 'download'],
    baixando: null,
    pronta: ['Reiniciar e atualizar', 'install'],
    instalando: ['Reiniciando…', null],
    erro: ['Tentar de novo', version ? 'download' : 'check'],
  }[step] as [string, UpdateAct | null] | null
  return (
    <dialog ref={dialog} className="atualizacao" aria-label="Atualização" data-testid="janela-atualizacao" data-step={step} onClose={close} {...backdrop}>
      <header>
        <h2>Atualização</h2>
        <button className="ghost s-close" aria-label="Fechar" onClick={() => dialog.current?.close()}>
          <Icon n="x" size={16} />
        </button>
      </header>
      <p className="s-value" style={{ textAlign: 'left' }} data-testid="versoes">
        Instalada: leme {app?.version}
        {version && ` · nova: ${version}`}
        {checked && ` · última procura às ${checked}`}
      </p>
      <p role="status" className={step === 'erro' ? 'mal' : undefined} data-testid="passo">
        {says}
      </p>
      {step === 'baixando' && (
        <div className="trilha" role="progressbar" aria-label="Andamento do download" aria-valuenow={u.percent ?? 0} aria-valuemax={100}>
          <i style={{ transform: `scaleX(${(u.percent ?? 0) / 100})` }} />
        </div>
      )}
      {notes && <div className="notas md" data-testid="notas" tabIndex={0} dangerouslySetInnerHTML={{ __html: notes }} />}
      {step === 'pronta' && stops.length > 0 && (
        <ul className="aviso" data-testid="em-andamento">
          {stops.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ul>
      )}
      <div className="setting">
        <div className="s-info">
          <b>Atualizar sozinho</b>
          <p>Ligado, baixa a versão nova e a instala quando você fecha o leme. Desligado, só avisa.</p>
        </div>
        <input type="checkbox" role="switch" className="switch" aria-label="Atualizar sozinho" checked={auto} onChange={(e) => flip(e.target.checked)} />
      </div>
      {/* `key`: cada passo tem um botão novo, e um Enter repetido não cai no «Reiniciar». */}
      {button && (
        <div className="acoes" key={step}>
          <button className="primary" disabled={!button[1]} onClick={() => button[1] && act(button[1])}>
            {button[0]}
          </button>
        </div>
      )}
    </dialog>
  )
}
