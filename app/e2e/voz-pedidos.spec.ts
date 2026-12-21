// A leitura em voz alta sem abrir o app (nada toca som): a resposta de um pedido velho é ignorada, a
// leitura anterior para antes de a nova tocar, o id da resposta é o mesmo no botão e na leitura
// automática e a voz do sistema só é local.
import { expect, test } from '@playwright/test'
import { autoVoiceListener, createSpeaker, pickSystemVoice, replyId } from '../src/voice'
import type { Out } from '../src/protocol/Out'
import type { Settings } from '../src/protocol/Settings'
import type { Voice } from '../src/protocol/Voice'

const local = { tts_engine: 'local', tts_voice: '', tts_rate: 1, tts_volume: 1, tts_auto: true } as unknown as Voice
const system = { ...local, tts_engine: 'sistema' } as Voice

function fakeBrowser(voices: unknown[] = []) {
  const log = { started: 0, stopped: 0, spoken: [] as string[] }
  const g = globalThis as unknown as Record<string, unknown>
  g.window = { speechSynthesis: { cancel() {}, getVoices: () => voices, speak: (u: { text: string }) => log.spoken.push(u.text) } }
  g.SpeechSynthesisUtterance = class {
    text: string
    constructor(text: string) {
      this.text = text
    }
  }
  g.AudioContext = class {
    state = 'running'
    destination = {}
    decodeAudioData = async () => ({})
    createGain = () => ({ gain: { value: 1 }, connect: (n: unknown) => n })
    createBufferSource = () => ({
      connect: (n: unknown) => n,
      disconnect() {},
      start: () => log.started++,
      stop: () => log.stopped++,
      onended: null,
    })
  }
  return log
}

const flush = () => new Promise((r) => setTimeout(r, 20))

test('a resposta de um pedido velho não toca, e a leitura anterior para antes da nova', async () => {
  const log = fakeBrowser()
  const sent: number[] = []
  const errors: (string | null)[] = []
  const sp = createSpeaker(
    (req) => sent.push(req),
    (_id, err) => errors.push(err),
  )
  sp.speak('a', 'primeira resposta', local)
  sp.speak('b', 'segunda resposta', local)
  expect(sent).toHaveLength(2)
  expect(sent[0]).not.toBe(sent[1])

  sp.onSpeech(sent[0], 'AAAA', null) // o áudio da primeira chega atrasado
  await flush()
  expect(log.started).toBe(0)

  sp.onSpeech(sent[1], 'AAAA', null)
  await flush()
  expect(log.started).toBe(1)
  expect(sp.current()).toBe('b')

  sp.onSpeech(sent[0], 'AAAA', null) // e outra vez, já tocando a segunda
  await flush()
  expect(log.started).toBe(1)

  sp.speak('c', 'terceira', local) // pedir outra leitura para a que toca
  expect(log.stopped).toBeGreaterThanOrEqual(1)
  sp.onSpeech(sent[1], 'AAAA', null) // o áudio da segunda, depois de a terceira ser pedida
  await flush()
  expect(log.started).toBe(1)
  expect(errors.filter(Boolean)).toEqual([])
})

test('o id da resposta é o mesmo no botão e na leitura automática', () => {
  const heard: string[] = []
  const settings = { voice: local } as unknown as Settings
  const ear = autoVoiceListener(
    () => settings,
    (id) => heard.push(id),
  )
  ear.live()
  ear.hear({ t: 'text', ws: 'w', text: 'só esta resposta' } as Out)
  ear.hear({ t: 'done', ws: 'w', interrupted: false } as unknown as Out)
  expect(heard).toEqual([replyId('só esta resposta')])
  expect(replyId('só esta resposta')).toBe(replyId('só esta resposta'))
  expect(replyId('outra')).not.toBe(replyId('só esta resposta'))
})

test('a voz do sistema é só local: sem voz local em português, avisa em vez de falar', () => {
  const online = { name: 'Online', lang: 'pt-BR', localService: false } as SpeechSynthesisVoice
  const maria = { name: 'Maria', lang: 'pt-BR', localService: true } as SpeechSynthesisVoice
  const alex = { name: 'Alex', lang: 'en-US', localService: true } as SpeechSynthesisVoice
  expect(pickSystemVoice([online, alex], '')).toBeNull()
  expect(pickSystemVoice([online, maria, alex], '')).toBe(maria)
  expect(pickSystemVoice([online, maria], 'Online')).toBe(maria) // pedida pelo nome, mas não é local

  const log = fakeBrowser([online, alex])
  const errors: (string | null)[] = []
  const sp = createSpeaker(
    () => {},
    (_id, err) => errors.push(err),
  )
  sp.speak('a', 'texto da resposta', system)
  expect(log.spoken).toEqual([])
  expect(errors.at(-1)).toContain('voz em português')
  expect(sp.current()).toBeNull()
})
