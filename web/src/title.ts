import { onScopeDispose, shallowRef, watchEffect } from 'vue'
import type { Key } from './i18n'

declare module 'vue-router' {
  interface RouteMeta {
    title?: Key
  }
}

type Slot = { name: () => string | undefined }

const active = shallowRef<Slot>()

export function pageTitle(name?: string) {
  return name ? `${name} · Casona` : 'Casona'
}

export function usePageTitle(name: () => string | undefined) {
  const slot: Slot = { name }
  active.value = slot
  onScopeDispose(() => {
    if (active.value === slot) active.value = undefined
  })
}

export function syncTitle(routeTitle: () => string | undefined, set: (title: string) => void) {
  return watchEffect(() => set(pageTitle(active.value?.name() || routeTitle())))
}
