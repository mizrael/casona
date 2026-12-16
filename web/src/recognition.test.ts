import { afterEach, expect, it, vi } from 'vitest'
import createClient from 'openapi-fetch'
import type { paths } from './api/schema'
import { setLang } from './i18n'
import { recognitionError, useRecognition } from './recognition'
import { transcribe } from './speech'

const { get, put, post } = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn(), post: vi.fn() }))
vi.mock('./api/client', () => ({ api: { GET: get, PUT: put, POST: post }, errorText: () => 'Failed' }))

afterEach(() => {
  vi.resetAllMocks()
  setLang('en')
})

it('posts speech tests only to transcription, even when the result is a command', async () => {
  setLang('it')
  const reply = { language: 'en', text: 'turn the radio on' }
  const fetch = vi.fn<(request: Request) => Promise<Response>>().mockResolvedValue(Response.json(reply))
  const client = createClient<paths>({ baseUrl: 'https://home.invalid/api/v1', fetch })
  post.mockImplementation(client.POST)
  const controller = new AbortController()
  const { data } = await transcribe(new Blob(['RIFF'], { type: 'audio/wav' }), controller.signal)
  expect(data).toEqual(reply)
  expect(fetch).toHaveBeenCalledOnce()
  const request = fetch.mock.calls[0][0]
  expect(request.url).toBe('https://home.invalid/api/v1/assistant/transcribe')
  expect(request.mode).toBe('same-origin')
  expect(request.redirect).toBe('error')
  expect(request.headers.get('Content-Type')).toBe('audio/wav')
  expect(await request.text()).toBe('RIFF')
  controller.abort()
  expect(request.signal.aborted).toBe(true)
})

it('saves managed language immediately, serializes taps and rolls back to the last saved choice', async () => {
  setLang('it')
  const { refresh, status, pick, error } = useRecognition()
  const settings = { origin: '', ip: '', language: null }
  get.mockResolvedValueOnce({ data: { managed: true, settings, online: false } })
  await refresh()
  expect(status.value?.settings.language).toBeNull()
  put.mockResolvedValueOnce({ response: { ok: true } }).mockResolvedValueOnce({ response: { ok: false } })
  await Promise.all([pick('en'), pick('it'), refresh()])
  expect(put).toHaveBeenCalledExactlyOnceWith('/assistant/settings', { body: { origin: '', ip: '', language: 'en' } })
  expect(get).toHaveBeenCalledOnce()
  await pick(null)
  expect(put).toHaveBeenLastCalledWith('/assistant/settings', { body: { origin: '', ip: '', language: null } })
  expect(status.value?.settings.language).toBe('en')
  expect(error.value).toBe('Failed')
  put.mockRejectedValueOnce(new TypeError())
  await pick('it')
  expect(status.value?.settings.language).toBe('en')
  get.mockResolvedValueOnce({ data: { managed: true, settings, online: true } })
  await refresh()
  expect(status.value?.online).toBe(true)
  expect(error.value).toBe('')
})

it('never approves a restored manual endpoint on a language tap', async () => {
  const { refresh, pick, status } = useRecognition()
  const settings = { origin: 'https://speech.lan', ip: '192.168.1.2', language: null }
  get.mockResolvedValueOnce({ data: { managed: false, approved: false, settings } })
  await refresh()
  await pick('it')
  expect(status.value?.settings).toEqual({ ...settings, language: 'it' })
  expect(put).not.toHaveBeenCalled()
})

it('accepts only a paired HTTPS origin and LAN IP or both blank', () => {
  const validate = (origin: string, ip = '192.168.1.2') => recognitionError({ origin, ip, language: null })
  expect(validate('https://speech.lan:8443')).toBeUndefined()
  expect(validate('', '')).toBeUndefined()
  for (const origin of ['', 'http://speech.lan', 'https://user@speech.lan', 'https://speech.lan/abc', 'https://speech.lan?query']) {
    expect(validate(origin)).toBe('recognition.invalid')
  }
  expect(validate('https://speech.lan', '127.0.0.1')).toBe('address.notLan')
})
