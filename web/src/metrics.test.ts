import { effectScope, nextTick, ref } from 'vue'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { api } from './api/client'
import { setLang } from './i18n'
import { metricValue, reading, sampleStatus, useMetrics, type Metrics } from './metrics'
import { me } from './session'

const data: Metrics = {
  core: { interval_ms: 30000, cpu_cores: 0 },
  services: [{ plugin: 'tapo', online: true, sample: { interval_ms: 30000, cpu_cores: 0.12, cpu_limit: 0.5, memory_bytes: 96 * 1024 ** 2, memory_limit: 384 * 1024 ** 2 } }],
  devices: [],
  truncated: false,
}

describe('resource readings', () => {
  afterEach(() => {
    me.value = null
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    setLang('en')
    vi.useRealTimers()
  })

  it('uses container limits, not host totals, and localizes both surfaces', () => {
    const sample = reading(data, 'tapo')?.sample
    expect(metricValue(sample, 'cpu_cores')).toMatchObject({ value: '0.12', limit: '0.50', percent: 24 })
    setLang('it')
    expect(metricValue(sample, 'cpu_cores').value).toBe('0,12')
    expect(metricValue(sample, 'memory_bytes')).toMatchObject({ label: 'Memoria', value: '96', percent: 25 })
  })

  it('distinguishes zero, missing, stale and offline sources', () => {
    expect(metricValue(reading(data, 'core')?.sample, 'cpu_cores')).toMatchObject({ value: '0.00', percent: null })
    expect(metricValue(reading(data, 'absent')?.sample, 'cpu_cores').value).toBe('—')
    expect(sampleStatus({ online: true, age_ms: 61000 })).toBe('Stale')
    expect(sampleStatus({ online: false })).toBe('Offline')
  })

  it('pauses a shared visible-view fetch on hide and clears it on logout', async () => {
    vi.useFakeTimers()
    const page = Object.assign(new EventTarget(), { hidden: false })
    vi.stubGlobal('document', page)
    const fetch = vi.spyOn(api, 'GET').mockResolvedValue({ data, response: Response.json(data) })
    const scope = effectScope()
    const metrics = scope.run(() => useMetrics())!
    try {
      expect(fetch).not.toHaveBeenCalled()
      me.value = { id: 1, name: 'Admin', role: 'admin' }
      await vi.advanceTimersByTimeAsync(1)
      expect(metrics.snapshot.value).toEqual(data)
      expect(fetch).toHaveBeenCalledWith('/system/metrics', expect.objectContaining({ params: { query: {} } }))
      await vi.advanceTimersByTimeAsync(30000)
      expect(fetch).toHaveBeenCalledTimes(2)
      page.hidden = true
      page.dispatchEvent(new Event('visibilitychange'))
      await vi.advanceTimersByTimeAsync(60000)
      expect(fetch).toHaveBeenCalledTimes(2)
      page.hidden = false
      page.dispatchEvent(new Event('visibilitychange'))
      await vi.advanceTimersByTimeAsync(1)
      expect(fetch).toHaveBeenCalledTimes(3)
      me.value = null
      await nextTick()
      expect(metrics.snapshot.value).toBeUndefined()
    } finally {
      scope.stop()
    }
  })

  it('requests one combined snapshot on selection change and keeps live readings without history', async () => {
    vi.useFakeTimers()
    vi.stubGlobal('document', Object.assign(new EventTarget(), { hidden: false }))
    me.value = { id: 1, name: 'Admin', role: 'admin' }
    const fetch = vi.spyOn(api, 'GET').mockResolvedValue({ data: { ...data, history: null }, response: Response.json(data) })
    const detail = ref(false)
    const scope = effectScope()
    const query = { since: 1000, until: 90000, plugin: 'tapo', devices: 'a,b' }
    const metrics = scope.run(() => useMetrics(() => true, () => detail.value ? query : { range: 600 }))!
    try {
      await vi.advanceTimersByTimeAsync(1)
      expect(fetch).toHaveBeenCalledWith('/system/metrics', expect.objectContaining({ params: { query: { range: 600 } } }))
      detail.value = true
      await vi.advanceTimersByTimeAsync(1)
      expect(fetch).toHaveBeenCalledTimes(2)
      expect(fetch).toHaveBeenLastCalledWith('/system/metrics', expect.objectContaining({ params: { query } }))
      expect(metrics.snapshot.value?.core.cpu_cores).toBe(0)
      await vi.advanceTimersByTimeAsync(30_000)
      expect(fetch).toHaveBeenCalledTimes(3)
    } finally {
      scope.stop()
    }
  })
})
