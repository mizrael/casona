import { describe, expect, it, vi } from 'vitest'
import { latest, throttled } from './throttle'

describe('throttled', () => {
  it('runs once per window even when scheduled continuously', async () => {
    vi.useFakeTimers()
    const run = vi.fn(async () => {})
    const t = throttled(run, 1000)
    for (let i = 0; i < 10; i++) {
      t.schedule()
      await vi.advanceTimersByTimeAsync(300)
    }
    expect(run).toHaveBeenCalledTimes(2)
    vi.useRealTimers()
  })
})

describe('latest', () => {
  it('drops responses superseded by a newer request', async () => {
    const applied: number[] = []
    const resolvers: ((n: number) => void)[] = []
    const load = latest(() => new Promise<number>((r) => resolvers.push(r)), (n) => applied.push(n))
    const first = load()
    const second = load()
    resolvers[1](2)
    resolvers[0](1)
    await Promise.all([first, second])
    expect(applied).toEqual([2])
  })
})
