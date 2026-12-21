import { afterEach, describe, expect, it, vi } from 'vitest'
import { behind, codecs, play } from './mse'

const ranges = (...r: [number, number][]) =>
  ({ length: r.length, start: (i: number) => r[i][0], end: (i: number) => r[i][1] }) as unknown as TimeRanges

describe('mse', () => {
  it('offers only the codecs the browser plays', () => {
    expect(codecs((t) => t.includes('avc1') || t.includes('opus'))).toBe('avc1.640029,avc1.64002A,avc1.640033,opus')
    expect(codecs(() => false)).toBe('')
  })

  it('jumps to the live edge only when playback lags', () => {
    expect(behind(ranges(), 0)).toBeNull()
    expect(behind(ranges([0, 10]), 8)).toBeNull()
    expect(behind(ranges([0, 10]), 2)).toBeCloseTo(9.7)
  })
})

describe('play', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.useRealTimers()
  })

  type Socket = { send: () => void; close: () => void; onopen?: () => void; onmessage?: (e: { data: unknown }) => void; onclose?: () => void }

  function setup() {
    const sockets: Socket[] = []
    const medias: EventTarget[] = []
    class Media extends EventTarget {
      static isTypeSupported = () => true
      addSourceBuffer() {
        return Object.assign(new EventTarget(), { updating: true, buffered: { length: 0 }, mode: '', appendBuffer: () => {} })
      }
    }
    vi.stubGlobal('window', { MediaSource: Media })
    vi.stubGlobal('location', { protocol: 'https:', host: 'casona.test' })
    vi.stubGlobal('URL', { createObjectURL: (m: EventTarget) => (medias.push(m), 'blob:x'), revokeObjectURL: () => {} })
    vi.stubGlobal(
      'WebSocket',
      class {
        constructor() {
          sockets.push(this as never)
        }
        send() {}
        close() {
          ;(this as Socket).onclose?.()
        }
      },
    )
    const video = Object.assign(new EventTarget(), {
      buffered: { length: 0 },
      currentTime: 0,
      play: () => Promise.resolve(),
      removeAttribute: () => {},
      load: () => {},
    }) as unknown as HTMLVideoElement
    const open = () => medias[medias.length - 1].dispatchEvent(new Event('sourceopen'))
    const answer = (i: number) => sockets[i].onmessage!({ data: JSON.stringify({ type: 'mse', value: 'video/mp4; codecs="avc1.640029"' }) })
    return { sockets, medias, video, open, answer }
  }

  it('reports live only once a frame plays, not when the stream answers', () => {
    const { video, open, answer } = setup()
    const live: boolean[] = []
    const stop = play(video, 'd.camera', (l) => live.push(l))
    open()
    answer(0)
    expect(live).toEqual([])
    video.dispatchEvent(new Event('playing'))
    expect(live).toEqual([true])
    stop()
  })

  it('reconnects a dropped stream by itself only without an end handler', () => {
    vi.useFakeTimers()
    const { sockets, video, open } = setup()
    const stop = play(video, 'd.camera', () => {})
    open()
    sockets[0].onclose!()
    vi.advanceTimersByTime(60000)
    open()
    expect(sockets).toHaveLength(2)
    stop()
  })

  it('ends an on demand stream when it drops instead of dialing the camera again', () => {
    vi.useFakeTimers()
    const { sockets, medias, video, open } = setup()
    const ended = vi.fn()
    play(video, 'd.camera', () => {}, ended)
    open()
    sockets[0].onclose!()
    vi.advanceTimersByTime(60000)
    expect(ended).toHaveBeenCalledOnce()
    expect(medias).toHaveLength(1)
    expect(sockets).toHaveLength(1)
  })

  it('still reconnects an on demand stream after its own queue overflow', () => {
    vi.useFakeTimers()
    const { sockets, video, open, answer } = setup()
    const ended = vi.fn()
    const stop = play(video, 'd.camera', () => {}, ended)
    open()
    answer(0)
    for (let i = 0; i <= 64; i++) sockets[0].onmessage!({ data: new ArrayBuffer(1) })
    vi.advanceTimersByTime(60000)
    open()
    expect(ended).not.toHaveBeenCalled()
    expect(sockets).toHaveLength(2)
    stop()
  })
})
