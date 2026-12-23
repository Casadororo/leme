// O motor de voz, num cartão acima da caixa: o que falta baixar, o andamento, o fim e a falha. Quem lê não sabe o nome de
// nenhum motor. Ele não segura a conversa nem toma o foco; fechar não para o download.
import { Icon } from './icons'
import type { VoiceStatus } from './protocol/VoiceStatus'

/** Do que o clique precisa: ouvir a pessoa, ler em voz alta, ou os dois (o botão das configurações). */
export type Need = 'stt' | 'tts' | 'both'

export const voiceReady = (s: VoiceStatus, need: Need) => (need === 'tts' || s.stt_ready) && (need === 'stt' || s.tts_local_ready)

const mb = (bytes: number) => Math.round(bytes / 1e6)
export const sentence = (s: string) => `${s.charAt(0).toUpperCase()}${s.slice(1)}.`

type Props = {
  status: VoiceStatus
  need: Need
  /** O botão do fim e o que ele faz (gravar, ouvir, ligar a opção); sem ele, só «Fechar». */
  then: { label: string; go: () => void } | null
  install: () => void
  close: () => void
}

export default function VoiceCard({ status, need, then, install, close }: Props) {
  const state = status.downloading ? (status.installing ? 'instalando' : 'baixando') : voiceReady(status, need) ? 'pronto' : status.error ? 'falhou' : 'ausente'
  const [total, done] = [mb(status.total), mb(status.done)]
  const [title, says] = {
    ausente: [{ stt: 'Ditar precisa do motor de voz', tts: 'Ouvir precisa do motor de voz', both: 'Baixar o motor de voz' }[need], `São ${total} MB. Ele roda aqui, e a sua voz não sai do computador.`],
    baixando: ['Baixando o motor de voz', `${done} de ${total} MB. Pode continuar usando.`],
    instalando: ['Instalando', 'Falta pouco. Pode continuar usando.'],
    pronto: [{ stt: 'Pronto para ditar', tts: 'Pronto para ouvir', both: 'Pronto' }[need], 'O motor está instalado.'],
    falhou: ['Não deu para instalar', sentence(status.error ?? '')],
  }[state]
  return (
    <section className="motor" aria-label="Motor de voz" data-testid="modal-voz" data-state={state} data-m="motor">
      <span className="selo">
        <Icon n="mic" size={18} />
      </span>
      <div role="status">
        <b>{title}</b>
        <p className={state === 'falhou' ? 'mal' : 'dim'}>{says}</p>
        {(state === 'baixando' || state === 'instalando') && (
          <div className="trilha" role="progressbar" aria-label="Andamento do download" aria-valuenow={done} aria-valuemax={total}>
            <i style={{ transform: `scaleX(${state === 'instalando' ? 1 : status.done / (status.total || 1)})` }} />
          </div>
        )}
      </div>
      {/* `key`: cada estado tem botões novos, e um Enter repetido não cai no «Gravar agora». */}
      <div className="acoes" key={state}>
        {(state === 'ausente' || state === 'falhou') && (
          <button className="primary" onClick={install}>
            {state === 'ausente' ? 'Baixar e instalar' : 'Tentar de novo'}
          </button>
        )}
        {state === 'pronto' && then && (
          <button
            className="primary"
            onClick={() => {
              close()
              then.go()
            }}
          >
            {then.label}
          </button>
        )}
        <button className="ghost" onClick={close}>
          {state === 'ausente' || state === 'falhou' ? 'Agora não' : 'Fechar'}
        </button>
      </div>
    </section>
  )
}
