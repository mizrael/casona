import { describe, expect, it } from 'vitest'
import { behind, codecs } from './mse'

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
