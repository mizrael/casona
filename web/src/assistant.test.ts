import { afterEach, expect, it, vi } from 'vitest'
import createClient from 'openapi-fetch'
import type { paths } from './api/schema'
import { describeAction, useAssistant } from './assistant'
import { inLanguage, setLang, t } from './i18n'
import { live } from './live'

const { post, cancel } = vi.hoisted(() => ({ post: vi.fn(), cancel: vi.fn(async () => ({ response: { ok: true } })) }))
vi.mock('./api/client', () => ({ api: { POST: post, DELETE: cancel } }))

const action = { entity: 'clock.radio', command: 'play', data: { source: 'Jazz' } }
const reply = { text: 'accendi la radio', language: 'it', actions: [action], outcome: 'ok' }
const confirm = () => ({ data: { ...reply, outcome: 'confirm', id: 'held', expires_in: 30 } })

afterEach(() => {
  post.mockReset()
  cancel.mockClear()
  live.entities.clear()
  vi.useRealTimers()
  setLang('en')
})

it('keeps reply language separate from controls and resolves live targets', () => {
  live.entities.set(action.entity, { id: action.entity, key: 'radio', device: 'clock', name: 'Kitchen radio', kind: 'media_player', available: true, state: null })
  expect(describeAction(action, 'it')).toMatchObject({ name: 'Kitchen radio', command: 'Riproduci Jazz' })
  expect(t('voice.runAll')).toBe('Run {n} commands')
  setLang('it')
  expect(describeAction(action, 'en').command).toBe('Play Jazz')
  expect(inLanguage('voice.unrecognized', 'en')).toBe('Didn’t catch that')
  expect(t('voice.runAll')).toBe('Esegui {n} comandi')
})

it('shows the requested brightness in the utterance language', () => {
  const light = { entity: 'desk.light', command: 'set_brightness', data: { brightness: 65 } }
  expect(describeAction(light, 'it').command).toBe('Luminosità 65%')
  expect(describeAction(light, 'en').command).toBe('Brightness 65%')
})

it.each([403, 503])('sends a raw clip once, and accepts typed input after HTTP %i', async (status) => {
  const voice = useAssistant()
  voice.online.value = true
  const clip = new Blob(['RIFF'], { type: 'audio/wav' })
  const fetch = vi.fn<(request: Request) => Promise<Response>>().mockResolvedValue(new Response(null, { status }))
  const client = createClient<paths>({ baseUrl: 'https://home.invalid/api/v1', fetch })
  post.mockImplementationOnce(client.POST).mockResolvedValueOnce({ data: reply })
  await Promise.all([voice.submit(clip), voice.submit(clip)])
  expect(post).toHaveBeenCalledTimes(1)
  const request = fetch.mock.calls[0][0]
  expect(request.headers.get('Content-Type')).toBe('audio/wav')
  expect(request.redirect).toBe('error')
  expect(await request.text()).toBe('RIFF')
  expect(voice.online.value).toBe(status !== 503)
  expect(voice.error.value).toBe(status === 403 ? 'voice.error' : 'voice.offline')
  await voice.submit('  accendi la radio  ')
  expect(post).toHaveBeenLastCalledWith('/assistant/utterances', { body: { text: reply.text } })
  expect(voice.reply.value).toEqual(reply)
})

it('rejects blank and oversized UTF-8 commands without submission', async () => {
  const voice = useAssistant()
  await voice.submit('  ')
  await voice.submit('è'.repeat(513))
  expect(post).not.toHaveBeenCalled()
  expect(voice.error.value).toBe('voice.tooLong')
})

it('sends only the held id on confirmation, without retrying an unknown result', async () => {
  const voice = useAssistant()
  post.mockResolvedValueOnce(confirm()).mockResolvedValueOnce({ data: { ...reply, outcome: 'unknown' } })
  await voice.submit(reply.text)
  expect(voice.pending.value).toBe('held')
  await Promise.all([voice.submit(), voice.submit()])
  expect(post).toHaveBeenLastCalledWith('/assistant/confirmations/{id}', { params: { path: { id: 'held' } } })
  expect(post).toHaveBeenCalledTimes(2)
  expect(voice.error.value).toBe('voice.unknown')
  expect(voice.pending.value).toBeNull()
})

it('discards a confirmation even if it arrives after close', async () => {
  const voice = useAssistant()
  post.mockResolvedValue(confirm())
  const pending = voice.submit(reply.text)
  voice.reset()
  await pending
  expect(cancel).toHaveBeenCalledWith('/assistant/confirmations/{id}', { params: { path: { id: 'held' } } })
  expect(voice.reply.value).toBeUndefined()
})

it('uses elapsed time, not the device clock, and refuses cancelled or expired confirmations', async () => {
  vi.useFakeTimers()
  const voice = useAssistant()
  post.mockResolvedValue(confirm())
  await voice.submit(reply.text)
  voice.reset()
  await voice.submit()
  expect(cancel).toHaveBeenCalledOnce()
  await voice.submit(reply.text)
  vi.setSystemTime(Date.now() + 60000)
  vi.advanceTimersByTime(5000)
  expect(voice.remaining.value).toBe(25)
  vi.advanceTimersByTime(25000)
  await voice.submit()
  expect(voice.error.value).toBe('voice.expired')
  expect(post).toHaveBeenCalledTimes(2)
})

it('distinguishes expiry on the server from a rate limit', async () => {
  const voice = useAssistant()
  post.mockResolvedValueOnce(confirm()).mockResolvedValueOnce({ response: { status: 404 } }).mockResolvedValueOnce({ response: { status: 429 } })
  await voice.submit(reply.text)
  await voice.submit()
  expect(voice.error.value).toBe('voice.expired')
  await voice.submit(reply.text)
  expect(voice.error.value).toBe('logs.rateLimited')
})
