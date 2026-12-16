import { createRoot } from 'react-dom/client'
import App from './App'
import './app.css'

// Com a janela escondida, nenhuma animação anda (o CSS as pausa com `data-hidden`).
const hidden = () => document.documentElement.toggleAttribute('data-hidden', document.hidden)
document.addEventListener('visibilitychange', hidden)
hidden()

createRoot(document.getElementById('root')!).render(<App />)
