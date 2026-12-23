// As imagens da mensagem. Na caixa, cada uma é reduzida aqui (o lado maior até 1568 px, o que o
// modelo enxerga sem cortar) e vai em base64 ao núcleo, que confere, guarda e passa só o id adiante.
// Na conversa, a tela pede cada imagem ao núcleo pelo id (`In::Image`) e a guarda enquanto a janela
// está aberta; um clique a abre grande, e o Esc fecha.
import { useEffect, useRef, useState } from 'react'
import { modal } from './Panel'
import type { Pasted } from './protocol/Pasted'

/** O lado maior, em px, e o teto de bytes antes do base64 (o núcleo recusa acima de 3,75 MB). */
const SIDE = 1568
const BYTES = 3_500_000
const KINDS = ['image/png', 'image/jpeg', 'image/gif', 'image/webp']

/** Uma imagem na caixa: o que vai ao núcleo e o endereço da miniatura. */
export type Picked = Pasted & { url: string }

const dataUrl = (b: Blob) =>
  new Promise<string>((ok, fail) => {
    const r = new FileReader()
    r.onload = () => ok(r.result as string)
    r.onerror = () => fail(r.error)
    r.readAsDataURL(b)
  })

const blob = (c: HTMLCanvasElement, type: string, quality?: number) => new Promise<Blob | null>((ok) => c.toBlob(ok, type, quality))

/** Reduz se passar do lado ou do teto; senão vai como veio. PNG fica PNG (texto de print nítido), o
 * resto vira JPEG; se ainda passar do teto, JPEG. */
export async function pick(file: Blob): Promise<Picked | null> {
  if (!file.type.startsWith('image/')) return null
  const bmp = await createImageBitmap(file).catch(() => null)
  if (!bmp) return null
  let out: Blob = file
  const scale = Math.min(1, SIDE / Math.max(bmp.width, bmp.height))
  if (scale < 1 || file.size > BYTES || !KINDS.includes(file.type)) {
    const c = document.createElement('canvas')
    c.width = Math.round(bmp.width * scale)
    c.height = Math.round(bmp.height * scale)
    c.getContext('2d')?.drawImage(bmp, 0, 0, c.width, c.height)
    out = (await blob(c, file.type === 'image/png' ? 'image/png' : 'image/jpeg', 0.9)) ?? file
    if (out.size > BYTES) out = (await blob(c, 'image/jpeg', 0.85)) ?? out
  }
  bmp.close()
  const url = await dataUrl(out)
  return { media_type: out.type, data: url.slice(url.indexOf(',') + 1), url }
}

// As imagens da conversa, pelo id: o endereço quando chegou, e quem espera por ele.
const urls = new Map<string, string>()
const waiting = new Map<string, Set<(url: string) => void>>()
let ask: (id: string) => void = () => {}

/** Como pedir uma imagem ao núcleo; o App o liga quando conecta. */
export function asking(fn: (id: string) => void) {
  ask = fn
}

/** A resposta do núcleo (`Out::Image`); vazia se a imagem não existe mais. */
export function arrived(id: string, url: string) {
  urls.set(id, url)
  waiting.get(id)?.forEach((fn) => fn(url))
  waiting.delete(id)
}

function usePicture(id: string): string | undefined {
  const [url, setUrl] = useState(urls.get(id))
  useEffect(() => {
    if (urls.has(id)) return setUrl(urls.get(id))
    const set = waiting.get(id) ?? new Set()
    if (!waiting.has(id)) {
      waiting.set(id, set)
      ask(id)
    }
    set.add(setUrl)
    return () => void set.delete(setUrl)
  }, [id])
  return url
}

/** A imagem grande, num diálogo: o Esc e o clique fora fecham. */
export function Big({ url, close }: { url: string; close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => modal(ref.current), [])
  return (
    <dialog ref={ref} className="big" data-testid="imagem-aberta" aria-label="Imagem" onClose={close} onClick={(e) => e.target === e.currentTarget && close()}>
      <img src={url} alt="" />
    </dialog>
  )
}

/** Uma miniatura da conversa; um clique abre a imagem grande. */
export function Thumb({ id, n }: { id: string; n: number }) {
  const url = usePicture(id)
  const [open, setOpen] = useState(false)
  if (url === '') return <span className="foto gone">imagem {n} não está mais aqui</span>
  return (
    <>
      <button className="foto" data-testid="miniatura" aria-label={`Abrir a imagem ${n}`} onClick={() => url && setOpen(true)}>
        {url && <img src={url} alt="" />}
      </button>
      {open && url && <Big url={url} close={() => setOpen(false)} />}
    </>
  )
}
