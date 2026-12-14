// Só o que a interface precisa: onde está o núcleo (a porta e o token). Nada de Node na página.
const { contextBridge, ipcRenderer } = require('electron')

contextBridge.exposeInMainWorld('leme', { core: () => ipcRenderer.invoke('leme:core') })
