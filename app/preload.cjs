// A ponte da tela com o processo principal, que é quem fala com o núcleo: só mandar e receber as
// mensagens do protocolo, o zoom da própria página (as teclas que eram do menu) e pedir a notificação
// do sistema. Nada de Node, nem nada que abra o núcleo por fora, na página.
const { contextBridge, ipcRenderer, webFrame } = require('electron')

// O tema de cor e a disposição da última vez, que o processo principal guardou: `aparencia.js` os põe antes
// da primeira pintura, para a janela não abrir no Papel e no Fio enquanto as configurações não chegam.
const arg = (name) => process.argv.find((a) => a.startsWith(`--leme-${name}=`))?.slice(8 + name.length) ?? ''
contextBridge.exposeInMainWorld('lemePalette', arg('palette'))
contextBridge.exposeInMainWorld('lemeLayout', arg('layout'))

contextBridge.exposeInMainWorld('leme', {
  send: (i) => ipcRenderer.send('leme:in', i),
  // Recebe cada mensagem e pede a conversa desde o começo; devolve como parar de receber.
  listen: (fn) => {
    const on = (_e, m) => fn(m)
    ipcRenderer.on('leme:out', on)
    ipcRenderer.send('leme:hello')
    return () => ipcRenderer.removeListener('leme:out', on)
  },
  // Soma ao zoom da página; 0 volta ao tamanho normal.
  zoom: (step) => webFrame.setZoomLevel(step ? webFrame.getZoomLevel() + Number(step) : 0),
  // O título, o texto, o grupo e o alvo do clique (`notify.ts`).
  notify: (n) => ipcRenderer.send('leme:notify', n),
})

// A rede voltou: o processo principal não recebe esse aviso, e com ele baixa o dicionário que faltou.
window.addEventListener('online', () => ipcRenderer.send('leme:online'))
