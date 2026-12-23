// Para onde o foco volta quando fecha o que estava por cima da conversa (um painel, a ficha, as Configurações, uma imagem):
// ao campo em que se escrevia. Só volta a um botão quem chegou a ele pelo teclado; o clique deixa o foco no botão, e o que
// se digitasse em seguida não iria a lugar nenhum.
import { useEffect, type RefObject } from 'react'

const writes = (e: Element) => e.matches('textarea, input:not([type=checkbox], [type=radio], [type=range])')
/** O último campo em que se escreveu. */
let field: HTMLElement | null = null
/** O que tem o foco porque o teclado o levou até ali. */
let tabbed: Element | null = null
document.addEventListener('focusin', ({ target }) => {
  if (!(target instanceof HTMLElement)) return
  if (writes(target)) field = target
  tabbed = target.matches(':focus-visible') ? target : null
})
document.addEventListener('pointerdown', () => void (tabbed = null), true)

const home = () => {
  const at = document.activeElement
  if (at instanceof HTMLElement && at === tabbed) return at
  return field?.isConnected ? field : document.querySelector<HTMLElement>('textarea[aria-label=mensagem]')
}

/** A volta que espera: o que abre no lugar do que fechou (outro painel, outra ficha) fica com ela, e o foco vai a ele. */
let back: HTMLElement | null = null
const take = () => {
  const to = back
  back = null
  return to
}

/** O que cobria a conversa saiu: um cartão que nasceu embaixo aparece agora, e a tecla ainda não o decide. */
export const uncovered = () => void dispatchEvent(new Event('descoberto'))

const leave = (to: HTMLElement | null) => {
  back = to?.isConnected ? to : home()
  queueMicrotask(() => take()?.focus({ preventScroll: true }))
}

/** O foco entra no que abriu e, ao fechar, volta ao lugar dele, ou ao campo em que se escreveu depois disso. `polite`: não
 * o tira de quem escreve. */
export function useFocus(box: RefObject<HTMLElement | null>, polite = false) {
  useEffect(() => {
    let to = take() ?? home()
    const el = box.current
    const went = ({ target }: FocusEvent) => void (target instanceof HTMLElement && writes(target) && !el?.contains(target) && (to = target))
    document.addEventListener('focusin', went)
    if (!polite || !(document.activeElement instanceof HTMLTextAreaElement)) el?.focus({ preventScroll: true })
    return () => {
      document.removeEventListener('focusin', went)
      uncovered()
      const at = document.activeElement
      // Quem já está noutro lugar, a escrever ou pelo teclado, fica nele.
      if (!at || el?.contains(at) || !(at === tabbed || writes(at))) leave(to)
    }
  }, [box, polite])
}

/** Abre um diálogo por cima de tudo, com a mesma volta do foco. O navegador também o devolve ao botão que o abriu, e depois
 * do Esc isso parece coisa do teclado: aqui vale quem tinha o foco ao abrir, a não ser que ele já esteja num campo (o
 * atalho do sistema fecha tudo e põe o cursor na caixa). */
export function useModal(box: RefObject<HTMLDialogElement | null>) {
  useEffect(() => {
    const [el, to] = [box.current, take() ?? home()]
    el?.showModal()
    return () => {
      uncovered()
      const at = document.activeElement
      if (!at || el?.contains(at) || !writes(at)) leave(to)
    }
  }, [box])
}
