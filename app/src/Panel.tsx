// Um painel de 420 px por cima da folha, à direita: a memória, as configurações e os PRs. Não bloqueia a conversa: dá
// para continuar escrevendo com ele aberto. Quem fecha com o Esc é o App, uma coisa por vez.
import { useEffect, useRef, type ReactNode } from 'react'
import { Icon } from './icons'
import './panel.css'

export default function Panel({ title, close, children, head, testid }: { title: string; close: () => void; children: ReactNode; /** Fica à vista com o painel rolado. */ head?: ReactNode; testid: string }) {
  const box = useRef<HTMLElement>(null)
  // O foco entra no painel e, ao fechar, volta para quem o abriu.
  useEffect(() => {
    const back = document.activeElement as HTMLElement | null
    box.current?.focus({ preventScroll: true })
    return () => {
      if (box.current && !box.current.contains(document.activeElement) && document.activeElement !== document.body) return
      if (back && back !== document.body && document.contains(back)) back.focus({ preventScroll: true })
      else document.querySelector<HTMLElement>('textarea[aria-label=mensagem]')?.focus({ preventScroll: true })
    }
  }, [])
  return (
    <aside className="painel-lado" ref={box} tabIndex={-1} role="dialog" aria-label={title} data-testid={testid} data-m={`painel:${title}`} data-rola>
      <header>
        <h2>{title}</h2>
        <button className="icone" aria-label="Fechar" title="Fechar (Esc)" onClick={close}>
          <Icon n="x" size={16} />
        </button>
        {head}
      </header>
      {children}
    </aside>
  )
}
