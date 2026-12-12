import { describe, expect, it } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { pageTitle, syncTitle, usePageTitle } from './title'

describe('pageTitle', () => {
  it('suffixes the page name', () => {
    expect(pageTitle('Logs')).toBe('Logs · Casona')
  })

  it('falls back to the app name', () => {
    expect(pageTitle()).toBe('Casona')
    expect(pageTitle('')).toBe('Casona')
  })
})

describe('syncTitle', () => {
  it('follows the route meta, then a live name while its view lives', async () => {
    const meta = ref<string | undefined>('Device')
    const titles: string[] = []
    const stop = syncTitle(() => meta.value, (t) => titles.push(t))
    expect(titles.at(-1)).toBe('Device · Casona')

    const view = effectScope()
    const name = ref<string>()
    view.run(() => usePageTitle(() => name.value))
    await nextTick()
    expect(titles.at(-1)).toBe('Device · Casona')

    name.value = 'Basement bathroom'
    await nextTick()
    expect(titles.at(-1)).toBe('Basement bathroom · Casona')

    meta.value = 'Logs'
    view.stop()
    await nextTick()
    expect(titles.at(-1)).toBe('Logs · Casona')
    stop()
  })

  it('keeps the newer view when an older one is disposed', async () => {
    const titles: string[] = []
    const stop = syncTitle(() => undefined, (t) => titles.push(t))
    const older = effectScope()
    const newer = effectScope()
    older.run(() => usePageTitle(() => 'Kitchen'))
    newer.run(() => usePageTitle(() => 'Garage'))
    older.stop()
    await nextTick()
    expect(titles.at(-1)).toBe('Garage · Casona')
    newer.stop()
    stop()
  })
})
