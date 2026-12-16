import { afterEach, expect, it, vi } from 'vitest'
import { setLang } from './i18n'
import { recognitionError, useRecognition } from './recognition'

const { get, put } = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn() }))
vi.mock('./api/client', () => ({ api: { GET: get, PUT: put }, errorText: () => 'Failed' }))

afterEach(() => {
  vi.resetAllMocks()
  setLang('en')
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
