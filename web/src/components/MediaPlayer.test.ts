import { afterEach, expect, it } from 'vitest'
import { h } from 'vue'
import { renderToString } from 'vue/server-renderer'
import type { Entity } from '../api/client'
import { formatState } from '../kinds'
import { live } from '../live'
import MediaPlayer from './MediaPlayer.vue'

const radio: Entity = {
  id: 'd.radio', device: 'd', key: 'radio', kind: 'media_player', name: 'Radio', unit: null,
  available: true, sources: ['News', 'Jazz'], state: { status: 'playing', source: 'Jazz', volume: 40 },
}

afterEach(() => { live.ready = false })

it('distinguishes an unknown radio state from idle playback', () => {
  expect(formatState({ ...radio, state: null })).toBe('–')
  expect(formatState({ ...radio, state: { status: 'idle', volume: 40 } })).toBe('Idle')
})

it('shows the active station, Stop and the reported volume', async () => {
  live.ready = true
  const html = await renderToString(h(MediaPlayer, { entity: radio }))
  expect(html).toContain('aria-label="Stop"')
  expect(html).toMatch(/aria-pressed="true"[^>]*>.*?Jazz<\/button>/)
  expect(html).toContain('<output>40%</output>')
  expect(html).not.toContain('disabled')
})

it('disables play without stations but keeps volume available until disconnected', async () => {
  const entity = { ...radio, sources: [], state: { status: 'idle', volume: 20 } }
  live.ready = true
  const html = await renderToString(h(MediaPlayer, { entity }))
  expect(html).toMatch(/aria-label="Play" disabled/)
  expect(html).not.toMatch(/type="range"[^>]*disabled/)
  live.ready = false
  expect(await renderToString(h(MediaPlayer, { entity }))).toMatch(/type="range"[^>]*disabled/)
})
