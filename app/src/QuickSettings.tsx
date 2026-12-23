// O painel das configurações: as chaves que se mexe no dia a dia, e a porta para todas as outras. Quem guarda é o
// núcleo (`app.toml`), como na tela inteira.
import { Icon } from './icons'
import Panel from './Panel'
import type { Settings } from './protocol/Settings'
import type { Voice } from './protocol/Voice'

type Props = {
  s: Settings
  change: (s: Settings) => void
  patchVoice: (part: Partial<Voice>) => void
  /** Ligar o que precisa do motor de voz oferece baixá-lo, se ele falta. */
  withVoice: (label: string | null, go: () => void) => void
  all: () => void
  close: () => void
}

export default function QuickSettings({ s, change, patchVoice, withVoice, all, close }: Props) {
  const rows: [string, boolean, (on: boolean) => void][] = [
    ['Avisar com som quando algo precisa de mim', s.sounds.asks.on, (on) => change({ ...s, sounds: { ...s.sounds, asks: { ...s.sounds.asks, on } } })],
    ['Enviar o ditado sem conferir', s.voice.stt_auto_send, (stt_auto_send) => (stt_auto_send ? withVoice('Ligar agora', () => patchVoice({ stt_auto_send })) : patchVoice({ stt_auto_send }))],
    ['Abrir o dia com o resumo', s.day_summary, (day_summary) => change({ ...s, day_summary })],
  ]
  return (
    <Panel title="Configurações" close={close} testid="painel-config">
      <ul className="opcoes">
        {rows.map(([label, on, flip]) => (
          <li key={label}>
            <label>
              <span>{label}</span>
              <input type="checkbox" role="switch" className="switch" checked={on} onChange={(e) => flip(e.target.checked)} />
            </label>
          </li>
        ))}
      </ul>
      <button className="ghost todas" onClick={all}>
        Todas as configurações
        <Icon n="seta" size={13} />
      </button>
    </Panel>
  )
}
