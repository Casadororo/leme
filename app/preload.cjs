// A ponte da tela com o processo principal, que é quem fala com o núcleo: só mandar e receber as
// mensagens do protocolo, o zoom da própria página (as teclas que eram do menu), pedir a notificação
// do sistema e procurar, baixar ou instalar a atualização. Nada de Node, nem nada que abra o núcleo por fora, na página.
const { contextBridge, ipcRenderer, webFrame } = require('electron')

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
  // «check», «download» ou «install» (a janelinha de atualização).
  update: (act) => ipcRenderer.send('leme:update', act),
})

// A rede voltou: o processo principal não recebe esse aviso, e com ele baixa o dicionário que faltou.
window.addEventListener('online', () => ipcRenderer.send('leme:online'))
