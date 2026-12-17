// O último tema de cor e a última disposição (o processo principal os guardou e o preload os entrega),
// antes da primeira pintura: sem isto a janela abriria no Papel e no Fio até as configurações chegarem.
// Arquivo à parte porque a CSP da página não deixa script dentro do HTML.
if (window.lemePalette) document.documentElement.dataset.palette = window.lemePalette
if (window.lemeLayout) document.documentElement.dataset.layout = window.lemeLayout
