import { ref } from 'vue'
import { en } from './locales/en'
import { it } from './locales/it'

export type Lang = 'en' | 'it'
export type Key = keyof typeof en

const dictionaries: Record<Lang, Record<Key, string>> = { en, it }

export function browserLang(languages: readonly string[]): Lang {
  for (const tag of languages) {
    const base = tag.slice(0, 2).toLowerCase()
    if (base === 'en' || base === 'it') return base
  }
  return 'en'
}

const fromBrowser = () => browserLang(typeof navigator === 'undefined' ? [] : navigator.languages)

export const locale = ref<Lang>(fromBrowser())

export function setLang(lang: Lang | null | undefined): void {
  locale.value = lang ?? fromBrowser()
  if (typeof document !== 'undefined') document.documentElement.lang = locale.value
}

setLang(null)

export function inLanguage(key: Key, lang?: Lang | null): string {
  return dictionaries[lang ?? locale.value][key]
}

export function t(key: Key, params?: Record<string, string | number>): string {
  const text = inLanguage(key)
  return params ? text.replace(/\{(\w+)\}/g, (match, name: string) => (name in params ? String(params[name]) : match)) : text
}
