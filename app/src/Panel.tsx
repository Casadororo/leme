// Um painel de 420 px por cima da folha, à direita: a memória, as configurações e os PRs. Não bloqueia a conversa: dá
// para continuar escrevendo com ele aberto. Quem fecha com o Esc é o App, uma coisa por vez.
import { useEffect, useRef, type ReactNode, type RefObject } from 'react'
import { Icon } from './icons'
import './panel.css'

/** O foco entra no que abriu e, ao fechar, volta para o último lugar fora dele: quem o abriu, ou a caixa em que se escrevia.
 * `polite`: não o tira de quem escreve. */
export function useFocus(box: RefObject<HTMLElement | null>, polite = false) {
  useEffect(() => {
    let back = document.activeElement as HTMLElement | null
    const el = box.current
    const went = (e: FocusEvent) => void (el?.contains(e.target as Node) || (back = e.target as HTMLElement))
    document.addEventListener('focusin', went)
    if (!polite || !(back instanceof HTMLTextAreaElement)) el?.focus({ preventScroll: true })
    return () => {
      document.removeEventListener('focusin', went)
      if (el && !el.contains(document.activeElement) && document.activeElement !== document.body) return
      if (back && back !== document.body && document.contains(back)) back.focus({ preventScroll: true })
      else document.querySelector<HTMLElement>('textarea[aria-label=mensagem]')?.focus({ preventScroll: true })
    }
  }, [box, polite])
}

export default function Panel({ title, close, children, head, testid }: { title: string; close: () => void; children: ReactNode; /** Fica à vista com o painel rolado. */ head?: ReactNode; testid: string }) {
  const box = useRef<HTMLElement>(null)
  useFocus(box)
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
