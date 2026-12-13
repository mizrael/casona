import { describe, expect, it as test } from 'vitest'
import { browserLang, locale, setLang, t } from './i18n'
import { en } from './locales/en'
import { it } from './locales/it'

describe('i18n', () => {
  test('follows the first supported browser language', () => {
    expect(browserLang(['it-IT', 'en-US'])).toBe('it')
    expect(browserLang(['de-DE', 'EN-gb'])).toBe('en')
    expect(browserLang(['fr'])).toBe('en')
    expect(browserLang([])).toBe('en')
  })

  test('a chosen language wins and interpolates params', () => {
    setLang('it')
    expect(locale.value).toBe('it')
    expect(t('nav.found', { label: 'Integrazioni', n: 2 })).toBe('Integrazioni, 2 trovati')
    setLang('en')
    expect(t('nav.devices')).toBe('Devices')
  })

  test('both dictionaries keep the same placeholders', () => {
    const names = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort()
    for (const key of Object.keys(en) as (keyof typeof en)[]) expect(names(it[key]), key).toEqual(names(en[key]))
  })
})
