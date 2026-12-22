// O modal do motor de voz: o que falta baixar, o andamento, o fim e a falha. Quem lê não sabe o nome
// de nenhum motor. Fechar não para o download; o microfone de novo mostra o andamento.
import { useEffect, useRef } from 'react'
import { useBackdrop } from './SettingsView'
import type { VoiceStatus } from './protocol/VoiceStatus'

/** Do que o clique precisa: ouvir a pessoa, ler em voz alta, ou os dois (o botão das configurações). */
export type Need = 'stt' | 'tts' | 'both'

export const voiceReady = (s: VoiceStatus, need: Need) => (need === 'tts' || s.stt_ready) && (need === 'stt' || s.tts_local_ready)

const mb = (bytes: number) => Math.round(bytes / 1e6)

type Props = {
  status: VoiceStatus
  need: Need
  /** O botão do fim e o que ele faz (gravar, ouvir, ligar a opção); sem ele, só «Fechar». */
  then: { label: string; go: () => void } | null
  install: () => void
  close: () => void
  /** O modal voltou sozinho, no fim do download: o Enter que estava a caminho só o fecha. */
  unasked?: boolean
}

export default function VoiceModal({ status, need, then, install, close, unasked }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    dialog.current?.showModal()
    if (unasked) dialog.current?.querySelector<HTMLElement>('.voice-acts button:last-child')?.focus()
  }, [unasked])
  const shut = () => dialog.current?.close()
  const backdrop = useBackdrop(shut)
  const state = status.downloading ? (status.installing ? 'instalando' : 'baixando') : voiceReady(status, need) ? 'pronto' : status.error ? 'falhou' : 'ausente'
  const title = {
    ausente: 'Baixar o motor de voz',
    baixando: 'Baixando o motor de voz',
    instalando: 'Instalando o motor de voz',
    pronto: 'Pronto',
    falhou: 'Não deu para instalar',
  }[state]
  return (
    <dialog ref={dialog} className="voice-modal" aria-label="Motor de voz" data-testid="modal-voz" data-state={state} onClose={close} {...backdrop}>
      <div>
        <h2>{title}</h2>
        {state === 'ausente' && (
          <p>
            Ele transforma a sua fala em texto e lê as respostas em voz alta, no seu computador. O download tem {mb(status.total)} MB e leva alguns minutos, conforme a
            internet. A sua voz não sai do computador.
          </p>
        )}
        {(state === 'baixando' || state === 'instalando') && (
          <>
            <progress aria-label="Andamento do download" max={status.total || 1} value={status.done} />
            <p className="voice-step" data-testid="andamento-voz">
              {state === 'instalando' ? (
                <>
                  <span className="spin" aria-hidden="true" /> Instalando: conferindo e abrindo os arquivos, o que pode levar alguns minutos.
                </>
              ) : (
                `${mb(status.done)} de ${mb(status.total)} MB`
              )}
            </p>
            <p>Pode fechar e continuar usando o leme: o download segue.</p>
          </>
        )}
        {state === 'pronto' && <p>O motor de voz está instalado.</p>}
        {state === 'falhou' && <p data-testid="motivo-voz">{sentence(status.error ?? '')}</p>}
        {/* `key`: cada estado tem botões novos, e um Enter repetido não cai no «Gravar agora». */}
        <div className="voice-acts" key={state}>
          {state === 'ausente' && (
            <button className="primary" onClick={install}>
              Baixar e instalar
            </button>
          )}
          {state === 'falhou' && (
            <button className="primary" onClick={install}>
              Tentar de novo
            </button>
          )}
          {state === 'pronto' && then && (
            <button
              className="primary"
              onClick={() => {
                shut()
                then.go()
              }}
            >
              {then.label}
            </button>
          )}
          <button onClick={shut}>{state === 'ausente' || state === 'falhou' ? 'Agora não' : 'Fechar'}</button>
        </div>
      </div>
    </dialog>
  )
}

const sentence = (s: string) => `${s.charAt(0).toUpperCase()}${s.slice(1)}.`
