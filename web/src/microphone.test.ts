import { afterEach, expect, it, vi } from 'vitest'
import { allowMicrophone, microphonePermission, record, wav } from './microphone'

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('averages native samples into mono signed 16 kHz WAV and clamps both extremes', async () => {
  const clip = wav(Float32Array.of(-2, -1, -1, 1, 0, -1, 1, 1, 2), 48000)
  const data = new DataView(await clip.arrayBuffer())
  expect(clip.type).toBe('audio/wav')
  expect(await clip.slice(8, 16).text()).toBe('WAVEfmt ')
  expect(data.getUint16(20, true)).toBe(1)
  expect(data.getUint16(22, true)).toBe(1)
  expect(data.getUint32(24, true)).toBe(16000)
  expect(data.getUint32(40, true)).toBe(6)
  expect([44, 46, 48].map((index) => data.getInt16(index, true))).toEqual([-32768, 0, 32767])
  expect(wav(new Float32Array(44100), 44100).size).toBe(32044)
})

it('checks permission without capturing and falls back to holding when the API is unsupported', async () => {
  vi.stubGlobal('navigator', {})
  expect(await microphonePermission()).toBe('granted')
  const query = vi.fn().mockResolvedValueOnce({ state: 'prompt' }).mockResolvedValueOnce({ state: 'denied' }).mockRejectedValueOnce(new TypeError())
  vi.stubGlobal('navigator', { permissions: { query } })
  expect(await microphonePermission()).toBe('prompt')
  expect(query).toHaveBeenCalledWith({ name: 'microphone' })
  expect(await microphonePermission()).toBe('denied')
  expect(await microphonePermission()).toBe('granted')
})

it('distinguishes a blocked mic from missing hardware and stops the permission probe immediately', async () => {
  const stop = vi.fn()
  const getUserMedia = vi.fn()
    .mockRejectedValueOnce(new DOMException('Blocked', 'NotAllowedError'))
    .mockRejectedValueOnce(new DOMException('No input', 'NotFoundError'))
    .mockResolvedValueOnce({ getTracks: () => [{ stop }] })
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
  expect(await allowMicrophone()).toBe('voice.blocked')
  expect(await allowMicrophone()).toBe('voice.unavailable')
  expect(await allowMicrophone()).toBeUndefined()
  expect(getUserMedia).toHaveBeenCalledWith({ audio: { channelCount: 1 } })
  expect(stop).toHaveBeenCalledOnce()
})

async function microphone(permission = async () => {}, quickTap = false) {
  vi.useFakeTimers()
  const track = { stop: vi.fn() }
  const stream = { getTracks: () => [track], getAudioTracks: () => [track] }
  const port = { onmessage: vi.fn() }
  const close = vi.fn()
  vi.stubGlobal('AudioContext', class {
    sampleRate = 48000
    audioWorklet = { addModule: async () => {} }
    resume = async () => {}
    close = close
    createMediaStreamSource = () => ({ connect: () => ({ connect: vi.fn() }) })
  })
  vi.stubGlobal('AudioWorkletNode', class { port = port })
  const getUserMedia = vi.fn(async () => {
    await permission()
    return stream
  })
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
  const done = vi.fn()
  const meter = vi.fn()
  const ready = vi.fn()
  const finish = record(ready, meter, done)
  if (quickTap) finish(true)
  await vi.advanceTimersByTimeAsync(0)
  if (ready.mock.calls.length) port.onmessage({ data: new Float32Array(128).fill(0.5) })
  return { finish, done, meter, close, track, ready, getUserMedia }
}

it('never requests the mic if the press ended while the worklet was loading', async () => {
  const { getUserMedia, done, close } = await microphone(undefined, true)
  expect(getUserMedia).not.toHaveBeenCalled()
  expect(done).toHaveBeenCalledExactlyOnceWith(null)
  expect(close).toHaveBeenCalledOnce()
})

const delayedGrant = () => new Promise<void>((resolve) => setTimeout(resolve, 12000))

it('shows blocked recovery when an unexpected permission prompt is denied after release', async () => {
  const { finish, done, close } = await microphone(async () => {
    await delayedGrant()
    throw new DOMException('Denied', 'NotAllowedError')
  })
  finish(true)
  await vi.advanceTimersByTimeAsync(12000)
  expect(done).toHaveBeenCalledExactlyOnceWith('voice.blocked')
  expect(close).toHaveBeenCalledOnce()
})

it.each([true, false])('does not record or send when permission arrives after release or cancellation (send: %s)', async (send) => {
  const { finish, done, ready, track } = await microphone(delayedGrant)
  finish(send)
  await vi.advanceTimersByTimeAsync(12000)
  expect(ready).not.toHaveBeenCalled()
  expect(track.stop).toHaveBeenCalledOnce()
  expect(done).toHaveBeenCalledExactlyOnceWith(null)
})

it('meters live input and stops the tracks before returning a single clip', async () => {
  const { finish, done, meter, close, track } = await microphone()
  vi.advanceTimersByTime(60)
  expect(meter).toHaveBeenCalledWith(0, 0.5)
  finish(true)
  finish(true)
  expect(done).toHaveBeenCalledExactlyOnceWith(expect.any(Blob))
  expect(track.stop).toHaveBeenCalledOnce()
  expect(close).toHaveBeenCalledOnce()
})

it.each([false, true])('discards samples on cancellation or timeout (timeout: %s)', async (timeout) => {
  const { finish, done, track } = await microphone()
  if (timeout) vi.advanceTimersByTime(10000)
  else finish(false)
  finish(true)
  expect(done).toHaveBeenCalledExactlyOnceWith(timeout ? 'voice.timeout' : null)
  expect(track.stop).toHaveBeenCalledOnce()
})
