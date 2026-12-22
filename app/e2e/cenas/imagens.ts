// Os prints de mentira que vão nas mensagens: um carrinho no celular com o total cortado, e o resumo do pedido.
const svg = (body: string) => `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="360" height="560" viewBox="0 0 360 560" font-family="system-ui,'Noto Sans',sans-serif"><rect width="360" height="560" fill="#fff"/><rect width="360" height="54" fill="#0b6e63"/>${body}</svg>`)}`
const linha = (y: number, nome: string, q: string, v: string, c: string) =>
  `<rect x="16" y="${y}" width="56" height="56" rx="8" fill="${c}"/><text x="86" y="${y + 24}" font-size="15" fill="#1c1c1e">${nome}</text><text x="86" y="${y + 44}" font-size="13" fill="#6b6b70">${q}</text><text x="344" y="${y + 24}" font-size="15" fill="#1c1c1e" text-anchor="end">${v}</text>`
const corte = (y: number, t: string) =>
  `<svg x="276" y="${y}" width="68" height="34"><text x="0" y="26" font-size="22" font-weight="700" fill="#1c1c1e">${t}</text></svg><rect x="270" y="${y - 6}" width="82" height="46" rx="10" fill="none" stroke="#d93025" stroke-width="3"/>`

export const IMAGENS: Record<string, { url: string; alt: string }> = {
  carrinho: {
    alt: 'carrinho no celular, com o total cortado',
    url: svg(`<text x="20" y="34" font-size="17" font-weight="600" fill="#fff">Seu carrinho</text>${linha(78, 'Caneca azul', '2 unidades', 'R$ 79,80', '#c9def5')}${linha(154, 'Bolsa de lona', '1 unidade', 'R$ 120,10', '#f2dcc0')}${linha(230, 'Cadeira de leitura', '1 unidade', 'R$ 1.100,00', '#d5e8d2')}<rect x="16" y="318" width="328" height="1" fill="#e2e2e5"/><text x="16" y="362" font-size="17" fill="#1c1c1e">Total</text>${corte(338, 'R$ 1.299,90')}<rect x="16" y="430" width="328" height="50" rx="10" fill="#0b6e63"/><text x="180" y="461" font-size="16" font-weight="600" fill="#fff" text-anchor="middle">Fechar pedido</text>`),
  },
  resumo: {
    alt: 'resumo do pedido no celular, com o total cortado',
    url: svg(`<text x="20" y="34" font-size="17" font-weight="600" fill="#fff">Resumo do pedido</text><text x="16" y="96" font-size="15" fill="#1c1c1e">Entrega</text><text x="344" y="96" font-size="15" fill="#1c1c1e" text-anchor="end">Grátis</text><text x="16" y="132" font-size="15" fill="#1c1c1e">Desconto</text><text x="344" y="132" font-size="15" fill="#1c1c1e" text-anchor="end">R$ 0,00</text><rect x="16" y="156" width="328" height="1" fill="#e2e2e5"/><text x="16" y="202" font-size="17" fill="#1c1c1e">Total</text>${corte(178, 'R$ 1.299,90')}<rect x="16" y="260" width="328" height="110" rx="10" fill="#f3f4f6"/><text x="32" y="292" font-size="14" fill="#6b6b70">Rua das Laranjeiras, 120</text><text x="32" y="316" font-size="14" fill="#6b6b70">Chega na quinta</text><rect x="16" y="430" width="328" height="50" rx="10" fill="#0b6e63"/><text x="180" y="461" font-size="16" font-weight="600" fill="#fff" text-anchor="middle">Pagar</text>`),
  },
}
