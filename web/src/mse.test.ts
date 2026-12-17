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
  afterEach(() => vi.unstubAllGlobals())

  it('reports live only once a frame plays, not when the stream answers', () => {
    const sockets: { send: () => void; close: () => void; onopen?: () => void; onmessage?: (e: { data: unknown }) => void; onclose?: () => void }[] = []
    class Media extends EventTarget {
      static isTypeSupported = () => true
      addSourceBuffer() {
        return Object.assign(new EventTarget(), { updating: false, buffered: { length: 0 }, mode: '', appendBuffer: () => {} })
      }
    }
    vi.stubGlobal('window', { MediaSource: Media })
    vi.stubGlobal('location', { protocol: 'https:', host: 'casona.test' })
    vi.stubGlobal('URL', { createObjectURL: () => 'blob:x', revokeObjectURL: () => {} })
    vi.stubGlobal(
      'WebSocket',
      class {
        constructor() {
          sockets.push(this as never)
        }
        send() {}
        close() {}
      },
    )
    const video = Object.assign(new EventTarget(), {
      buffered: { length: 0 },
      currentTime: 0,
      play: () => Promise.resolve(),
      removeAttribute: () => {},
      load: () => {},
    }) as unknown as HTMLVideoElement
    const live: boolean[] = []
    let media: Media | undefined
    const realCreate = URL.createObjectURL
    URL.createObjectURL = (m: unknown) => ((media = m as Media), realCreate(m as Blob))
    const stop = play(video, 'd.camera', (l) => live.push(l))
    media!.dispatchEvent(new Event('sourceopen'))
    sockets[0].onmessage!({ data: JSON.stringify({ type: 'mse', value: 'video/mp4; codecs="avc1.640029"' }) })
    expect(live).toEqual([])
    video.dispatchEvent(new Event('playing'))
    expect(live).toEqual([true])
    stop()
  })
})
