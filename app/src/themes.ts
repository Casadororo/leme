// Os temas de cor que a tela de configurações oferece: o id é o do núcleo (`Palette`) e o do bloco em
// `themes.css`. Um tema novo é uma linha aqui, um enum no núcleo e dois blocos de CSS.
import type { Palette } from './protocol/Palette'

export const PALETTES: [Palette, string][] = [
  ['papel', 'Papel'],
  ['grafite', 'Grafite'],
  ['petroleo', 'Petróleo'],
]
