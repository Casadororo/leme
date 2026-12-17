// Os temas de cor que a tela de configurações oferece: o id é o do núcleo (`Palette`) e o do bloco em
// `themes.css`. Um tema novo é uma linha aqui, um enum no núcleo e dois blocos de CSS.
import type { Layout } from './protocol/Layout'
import type { Palette } from './protocol/Palette'

export const PALETTES: [Palette, string][] = [
  ['papel', 'Papel'],
  ['grafite', 'Grafite'],
  ['petroleo', 'Petróleo'],
]

// As disposições (o enum `Layout` do núcleo; o CSS da Doca está em `doca.css`).
export const LAYOUTS: [Layout, string][] = [
  ['fio', 'Fio'],
  ['doca', 'Doca'],
]
