import { createRoot } from 'react-dom/client'
import App from './App'
import './themes.css'
import './base.css'
import './talk.css'
import './composer.css'

// Com a janela escondida, nenhuma animação anda (o CSS as tira com `data-hidden`).
const hidden = () => document.documentElement.toggleAttribute('data-hidden', document.hidden)
document.addEventListener('visibilitychange', hidden)
hidden()

// Sem a barra de menu (main.cjs), as teclas que vinham dela: o zoom, a tela cheia, recarregar e
// fechar (Ctrl+Q também, porque a janela é uma só). Copiar, colar, desfazer e selecionar tudo o
// Chromium faz sozinho no texto.
window.addEventListener('keydown', (e) => {
  const ctrl = e.ctrlKey || e.metaKey
  const k = e.key.toLowerCase()
  if (ctrl && (k === '=' || k === '+')) window.leme?.zoom(0.5)
  else if (ctrl && k === '-') window.leme?.zoom(-0.5)
  else if (ctrl && k === '0') window.leme?.zoom(0)
  else if (k === 'f11') void (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen())
  else if (ctrl && k === 'r') location.reload()
  else if (ctrl && (k === 'w' || k === 'q')) window.close()
  else return
  e.preventDefault()
})

createRoot(document.getElementById('root')!).render(<App />)
