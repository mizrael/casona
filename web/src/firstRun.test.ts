import { createSSRApp, type Component } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, expect, it } from 'vitest'
import { setLang } from './i18n'
import { live } from './live'
import FirstDevice from './views/FirstDevice.vue'
import FirstRun from './views/FirstRun.vue'
import Restore from './views/Restore.vue'

async function screen(view: Component, path: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/first-run', name: 'first-run', component: FirstRun },
      { path: '/first-run/admin', name: 'first-admin', component: view },
      { path: '/first-run/restore', name: 'first-restore', component: Restore },
      { path: '/first-run/device', name: 'first-device', component: FirstDevice },
      { path: '/integrations', name: 'integrations', component: view },
      { path: '/integrations/found', name: 'found', component: view },
    ],
  })
  await router.push(path)
  return renderToString(createSSRApp(view).use(router))
}

afterEach(() => {
  live.found = 0
  setLang('en')
})

it('offers encrypted import before creating an admin', async () => {
  const welcome = await screen(FirstRun, '/first-run')
  expect(welcome).toContain('href="/first-run/admin"')
  expect(welcome).toContain('href="/first-run/restore"')
  const form = await screen(Restore, '/first-run/restore')
  expect(form).toContain('accept=".casona"')
  expect(form).toContain('autocomplete="one-time-code"')
  expect(form).toContain('type="password"')
})

it('keeps manual setup available as discoveries arrive', async () => {
  const empty = await screen(FirstDevice, '/first-run/device')
  expect(empty).toContain('Nothing found')
  expect(empty).toContain('href="/integrations"')
  expect(empty).not.toContain('href="/integrations/found"')
  setLang('it')
  live.found = 2
  const found = await screen(FirstDevice, '/first-run/device')
  expect(found).toContain('2 nuovi dispositivi trovati')
  expect(found).toContain('href="/integrations/found"')
  expect(found).toContain('Aggiungi manualmente')
})
