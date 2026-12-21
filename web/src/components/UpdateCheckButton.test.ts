import { afterEach, expect, it } from 'vitest'
import { h } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { setLang } from '../i18n'
import { ICONS } from '../icons'
import UpdateCheckButton from './UpdateCheckButton.vue'

const render = (checking: boolean) => renderToString(h(UpdateCheckButton, { checking }))
const refresh = ICONS.refresh[0][1].d

afterEach(() => setLang('en'))

it('labels the idle button and its tooltip with the refresh icon', async () => {
  const html = await render(false)
  expect(html).toContain('aria-label="Check for updates"')
  expect(html).toContain('aria-busy="false"')
  expect(html).toMatch(/class="tip" aria-hidden="true"[^>]*>Check for updates</)
  expect(html).toContain(refresh)
  expect(html).not.toContain('disabled')
  expect(html).not.toContain('spin')
})

it('spins and disables the button while checking', async () => {
  const html = await render(true)
  expect(html).toContain('disabled')
  expect(html).toContain('aria-busy="true"')
  expect(html).toMatch(/class="i spin"/)
})

it('speaks Italian', async () => {
  setLang('it')
  const html = await render(false)
  expect(html).toContain('aria-label="Cerca aggiornamenti"')
  expect(html).toMatch(/class="tip" aria-hidden="true"[^>]*>Cerca aggiornamenti</)
})
