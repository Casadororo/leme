import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// No pacote, a página não abre ligação nenhuma (o núcleo chega pelo preload) e não roda nada que não
// veio dela. Em desenvolvimento, o Vite precisa de script inline e do próprio WebSocket, e a CSP fica
// de fora.
const csp = "default-src 'self'; connect-src 'none'; img-src 'self' data:"

export default defineConfig({
  plugins: [
    react(),
    {
      name: 'csp',
      apply: 'build',
      transformIndexHtml: (html) =>
        html.replace('<head>', `<head>\n    <meta http-equiv="Content-Security-Policy" content="${csp}" />`),
    },
  ],
  base: './', // o index.html do build abre por file:// no Electron
  server: { port: 5173, strictPort: true },
})
