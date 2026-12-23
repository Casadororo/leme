// O painel das configurações: as chaves que se mexe no dia a dia, e a porta para todas as outras. Quem guarda é o
// núcleo (`app.toml`), como na tela inteira.
import { Icon } from './icons'
import Panel from './Panel'
import type { Settings } from './protocol/Settings'
import type { Voice } from './protocol/Voice'
import type { Need } from './VoiceCard'

type Props = {
  s: Settings
  change: (s: Settings) => void
  patchVoice: (part: Partial<Voice>) => void
  /** Ligar o que precisa do motor de voz oferece baixá-lo, se ele falta. */
  withVoice: (need: Need, label: string | null, go: () => void) => void
  all: () => void
  close: () => void
}

export default function QuickSettings({ s, change, patchVoice, withVoice, all, close }: Props) {
  const needing = (on: boolean, need: Need | null, part: Partial<Voice>) => (on && need ? withVoice(need, 'Ligar agora', () => patchVoice(part)) : patchVoice(part))
  const rows: [string, boolean, (on: boolean) => void][] = [
    ['Avisar com som quando algo precisa de mim', s.sounds.asks.on, (on) => change({ ...s, sounds: { ...s.sounds, asks: { ...s.sounds.asks, on } } })],
    ['Ler as respostas em voz alta', s.voice.tts_auto, (tts_auto) => needing(tts_auto, s.voice.tts_engine === 'local' ? 'tts' : null, { tts_auto })],
    ['Enviar o ditado sem conferir', s.voice.stt_auto_send, (stt_auto_send) => needing(stt_auto_send, 'stt', { stt_auto_send })],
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
