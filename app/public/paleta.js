// O último tema de cor (o processo principal o guardou e o preload o entrega), antes da primeira pintura:
// sem isto a janela abriria no Papel até as configurações chegarem. Arquivo à parte porque a CSP da
// página não deixa script dentro do HTML.
if (window.lemePalette) document.documentElement.dataset.palette = window.lemePalette
