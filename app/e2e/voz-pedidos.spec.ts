// A leitura em voz alta sem abrir o app (nada toca som): a resposta de um pedido velho é ignorada, a
// leitura anterior para antes de a nova tocar, os trechos tocam em fila e o «Parar» avisa o núcleo,
// cada resposta tem o seu id (o mesmo no botão e na leitura automática) e a voz do sistema é só
// local.
import { expect, test } from '@playwright/test'
import { empty, step } from '../src/chat'
import { autoVoiceListener, createSpeaker, pickSystemVoice } from '../src/voice'
import type { Out } from '../src/protocol/Out'
import type { Settings } from '../src/protocol/Settings'
import type { Voice } from '../src/protocol/Voice'

const local = { tts_engine: 'local', tts_voice: '', tts_rate: 1, tts_volume: 1, tts_auto: true } as unknown as Voice
const system = { ...local, tts_engine: 'sistema' } as Voice

function fakeBrowser(voices: unknown[] = []) {
  const log = { started: 0, stopped: 0, spoken: [] as string[], sources: [] as { onended: (() => void) | null }[], voicesArrive: () => {} }
  const listeners = new Set<() => void>()
  let current = voices
  const g = globalThis as unknown as Record<string, unknown>
  g.window = {
    speechSynthesis: {
      cancel() {},
      getVoices: () => current,
      speak: (u: { text: string; voice?: { name: string } }) => log.spoken.push(`${u.voice?.name ?? 'padrão'}: ${u.text}`),
      addEventListener: (_: string, f: () => void) => listeners.add(f),
      removeEventListener: (_: string, f: () => void) => listeners.delete(f),
    },
  }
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
    createBufferSource = () => {
      const source = {
        connect: (n: unknown) => n,
        disconnect() {},
        start: () => log.started++,
        stop: () => log.stopped++,
        onended: null as (() => void) | null,
      }
      log.sources.push(source)
      return source
    }
  }
  return Object.assign(log, {
    voicesArrive(list: unknown[]) {
      current = list
      for (const f of [...listeners]) f()
    },
  })
}

const flush = () => new Promise((r) => setTimeout(r, 20))

test('a resposta de um pedido velho não toca, e a leitura anterior para antes da nova', async () => {
  const log = fakeBrowser()
  const sent: number[] = []
  const errors: (string | null)[] = []
  const sp = createSpeaker(
    (req) => sent.push(req),
    (_id, err) => errors.push(err),
    () => {},
  )
  sp.speak('a', 'primeira resposta', local)
  sp.speak('b', 'segunda resposta', local)
  expect(sent).toHaveLength(2)
  expect(sent[0]).not.toBe(sent[1])

  sp.onSpeech(sent[0], 'AAAA', null, false) // o áudio da primeira chega atrasado
  await flush()
  expect(log.started).toBe(0)

  sp.onSpeech(sent[1], 'AAAA', null, false)
  await flush()
  expect(log.started).toBe(1)
  expect(sp.current()).toBe('b')

  sp.onSpeech(sent[0], 'AAAA', null, false) // e outra vez, já tocando a segunda
  await flush()
  expect(log.started).toBe(1)

  sp.speak('c', 'terceira', local) // pedir outra leitura para a que toca
  expect(log.stopped).toBeGreaterThanOrEqual(1)
  sp.onSpeech(sent[1], 'AAAA', null, false) // o áudio da segunda, depois de a terceira ser pedida
  await flush()
  expect(log.started).toBe(1)
  expect(errors.filter(Boolean)).toEqual([])
})

test('os trechos tocam um depois do outro, e o botão só volta a «Ouvir» no fim do último', async () => {
  const log = fakeBrowser()
  const sent: number[] = []
  let speaking: string | null = null
  let hushed = 0
  const sp = createSpeaker(
    (req) => sent.push(req),
    (id) => (speaking = id),
    () => hushed++,
  )
  sp.speak('a', 'resposta longa', local)
  sp.onSpeech(sent[0], 'AAAA', null, true)
  sp.onSpeech(sent[0], 'AAAA', null, true)
  await flush()
  expect(log.started).toBe(1) // o segundo espera o primeiro acabar
  log.sources[0].onended!()
  expect(log.started).toBe(2)
  log.sources[1].onended!() // acabou antes de o terceiro chegar: a leitura segue
  expect(speaking).toBe('a')
  sp.onSpeech(sent[0], 'AAAA', null, false)
  await flush()
  expect(log.started).toBe(3)
  log.sources[2].onended!()
  expect(speaking).toBeNull()
  expect(hushed).toBe(0) // acabou sozinha: nada a cancelar
})

test('«Parar» no meio avisa o núcleo, e os trechos que faltavam não tocam', async () => {
  const log = fakeBrowser()
  const sent: number[] = []
  let hushed = 0
  const sp = createSpeaker(
    (req) => sent.push(req),
    () => {},
    () => hushed++,
  )
  sp.speak('a', 'resposta longa', local)
  sp.onSpeech(sent[0], 'AAAA', null, true)
  sp.onSpeech(sent[0], 'AAAA', null, true)
  await flush()
  sp.stop()
  expect(hushed).toBe(1)
  expect(log.stopped).toBe(1)
  sp.onSpeech(sent[0], 'AAAA', null, false)
  await flush()
  expect(log.started).toBe(1)
})

test('cada resposta tem o seu id, o mesmo no botão e na leitura automática', () => {
  const heard: string[] = []
  const settings = { voice: local } as unknown as Settings
  const ear = autoVoiceListener(
    () => settings,
    (id) => heard.push(id),
  )
  ear.live()
  let chat = empty
  for (let turn = 0; turn < 2; turn++) {
    // Duas respostas iguais, uma depois da outra.
    for (const o of [{ t: 'text', ws: 'w', text: 'Feito.' }, { t: 'done', ws: 'w', interrupted: false }] as unknown as Out[]) {
      ear.hear(o)
      chat = step(chat, o)
    }
  }
  const shown = chat.items.flatMap((it) => (it.k === 'text' ? [(it as { id?: string }).id] : []))
  expect(shown).toEqual(heard)
  expect(new Set(heard).size).toBe(2)
})

test('o número do pedido não recomeça do mesmo lugar quando a janela recarrega', () => {
  fakeBrowser()
  const first: number[] = []
  for (let load = 0; load < 2; load++) {
    const sp = createSpeaker(
      (req) => first.push(req),
      () => {},
      () => {},
    )
    sp.speak('a', 'texto', local)
  }
  expect(first[0]).not.toBe(first[1])
  for (const req of first) expect(Number.isInteger(req) && req >= 0 && req < 2 ** 32).toBe(true)
})

test('com a lista de vozes ainda vazia, espera ela chegar em vez de usar a voz padrão', () => {
  const log = fakeBrowser([])
  const sp = createSpeaker(
    () => {},
    () => {},
    () => {},
  )
  sp.speak('a', 'texto da resposta', system)
  expect(log.spoken).toEqual([])
  log.voicesArrive([{ name: 'Maria', lang: 'pt-BR', localService: true }])
  expect(log.spoken).toEqual(['Maria: texto da resposta'])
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
    () => {},
  )
  sp.speak('a', 'texto da resposta', system)
  expect(log.spoken).toEqual([])
  expect(errors.at(-1)).toContain('voz em português')
  expect(sp.current()).toBeNull()
})
