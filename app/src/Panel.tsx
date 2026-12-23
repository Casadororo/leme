// Um painel de 420 px por cima da folha, à direita: a memória, as configurações e os PRs. Não bloqueia a conversa: dá
// para continuar escrevendo com ele aberto. Quem fecha com o Esc é o App, uma coisa por vez.
import { useEffect, useRef, type ReactNode, type RefObject } from 'react'
import { Icon } from './icons'
import './panel.css'

/** Quem fica com o foco quando o que vai abrir fechar: a caixa em que se escreve. Só quem chegou a um botão pelo teclado
 * (Tab e Enter) volta a ele; o clique deixa o foco no botão, e o que se digitasse em seguida não iria a lugar nenhum. */
export function home(): HTMLElement | null {
  const at = document.activeElement
  return at instanceof HTMLElement && at.matches(':focus-visible') ? at : document.querySelector<HTMLElement>('textarea[aria-label=mensagem]')
}

/** Abre um diálogo por cima de tudo. Ao fechar, o navegador devolve o foco a quem o tinha. */
export function modal(d: HTMLDialogElement | null) {
  home()?.focus({ preventScroll: true })
  d?.showModal()
}

/** O foco entra no que abriu e, ao fechar, volta para `home`, ou para a caixa em que se escreveu depois disso.
 * `polite`: não o tira de quem escreve. */
export function useFocus(box: RefObject<HTMLElement | null>, polite = false) {
  useEffect(() => {
    let back = home()
    const el = box.current
    const went = (e: FocusEvent) => void (e.target instanceof HTMLTextAreaElement && !el?.contains(e.target) && (back = e.target))
    document.addEventListener('focusin', went)
    if (!polite || !(document.activeElement instanceof HTMLTextAreaElement)) el?.focus({ preventScroll: true })
    return () => {
      document.removeEventListener('focusin', went)
      const at = document.activeElement
      if (!el?.contains(at) && at?.matches(':focus-visible')) return
      ;(back && document.contains(back) ? back : home())?.focus({ preventScroll: true })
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
