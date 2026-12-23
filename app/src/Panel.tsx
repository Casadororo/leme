// Um painel de 420 px por cima da folha, à direita: a memória, as configurações e os PRs. Não bloqueia a conversa: dá
// para continuar escrevendo com ele aberto. Quem fecha com o Esc é o App, uma coisa por vez.
import { useRef, type ReactNode } from 'react'
import { useFocus } from './focus'
import { Icon } from './icons'
import './panel.css'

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
