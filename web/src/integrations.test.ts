import { describe, expect, it } from 'vitest'
import type { Device, EntryInfo, PluginInfo } from './api/client'
import { entryHealth, logTime, pluginHealth } from './integrations'

const entry = (status: EntryInfo['status']): EntryInfo => ({ id: 'e', plugin: 'mysa', title: 'Home', created_at: 0, status })
const device = (available: boolean) => ({ id: 'd', entry: 'e', available }) as Device
const plugin = (online: boolean) => ({ id: 'mysa', online }) as PluginInfo

describe('health', () => {
  it('is idle while the plugin is offline or the entry starts', () => {
    expect(entryHealth(entry('down'), false, [])).toBe('idle')
    expect(entryHealth(entry('starting'), true, [])).toBe('idle')
  })

  it('is bad when the entry is down or every device is unavailable', () => {
    expect(entryHealth(entry('down'), true, [device(true)])).toBe('bad')
    expect(entryHealth(entry('ready'), true, [device(false)])).toBe('bad')
    expect(entryHealth(entry('ready'), true, [device(false), device(true)])).toBe('ok')
  })

  it('marks a plugin bad when one of its entries is', () => {
    expect(pluginHealth(plugin(true), ['ok', 'bad'])).toBe('bad')
    expect(pluginHealth(plugin(true), ['ok'])).toBe('ok')
    expect(pluginHealth(plugin(false), ['bad'])).toBe('idle')
  })
})

describe('logTime', () => {
  const now = new Date(2026, 11, 11, 15, 30)
  it('shows the time today, Yesterday, then the date', () => {
    expect(logTime(new Date(2026, 11, 11, 15, 12).getTime(), now)).toMatch(/15.12|3.12/)
    expect(logTime(new Date(2026, 11, 10, 23, 0).getTime(), now)).toBe('Yesterday')
    expect(logTime(new Date(2026, 11, 1, 9, 0).getTime(), now)).not.toBe('Yesterday')
  })
})
