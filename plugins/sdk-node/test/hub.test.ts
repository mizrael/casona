import assert from 'node:assert/strict'
import { describe, it } from 'node:test'
import {
  CACHE_SIZE,
  Hub,
  PluginError,
  Problem,
  PublishError,
  watch,
  type Json,
  type JsonObject,
  type Plugin,
  type PublishOptions,
  type SetupResult,
} from '../src/index.js'

const PREFIX = 'hub/plugins/demo/'

class Recorder {
  messages: { topic: string; payload: unknown; options: PublishOptions }[] = []
  failing = false
  publish = async (topic: string, payload: Buffer, options: PublishOptions = {}): Promise<void> => {
    if (this.failing && !topic.startsWith(PREFIX + 'reply/')) throw new PublishError('not connected')
    const text = payload.toString('utf8')
    this.messages.push({ topic, payload: text.startsWith('{') ? JSON.parse(text) : text, options })
  }
  on(topic: string): { payload: unknown; options: PublishOptions }[] {
    return this.messages.filter((m) => m.topic === PREFIX + topic)
  }
}

class Demo implements Plugin {
  manifest = { version: '1', setup: {}, events: {} }
  calls: string[] = []
  hub!: Hub
  async setup(data: JsonObject, _context: Json, callback: string): Promise<SetupResult> {
    this.calls.push('setup')
    if (data.fail === 'plugin') throw new PluginError('bad host')
    if (data.fail === 'detailed') {
      throw new PluginError('Sign-in refused: wrong email or password', {
        reason: 'wrong_credentials',
        code: 'NotAuthorizedException',
        details: { username: 'a@b.c', Password: 'pw', nested: [{ refreshToken: 't', n: 1 }] },
      })
    }
    if (data.fail === 'crash') throw new Error(String(data.secret))
    if (data.oauth) return { type: 'redirect', url: callback, context: { step: 2 } }
    return { type: 'done', title: 'Demo', data }
  }
  async start(entry: string, data: JsonObject, request: string): Promise<void> {
    this.calls.push('start')
    await this.hub.publishState(entry, 'dev', 'temp', data.temp ?? 21.5, true, request)
  }
  async stop(): Promise<void> {}
  async command(_e: string, _d: string, _en: string, _n: string, _data: JsonObject, request: string): Promise<void> {
    this.calls.push(`command ${request}`)
  }
}

function request(id = 'r1', fields: JsonObject = {}, expiresIn = 10_000): Buffer {
  return Buffer.from(JSON.stringify({ id, expires: Date.now() + expiresIn, ...fields }))
}

function make(options = {}) {
  const recorder = new Recorder()
  const plugin = new Demo()
  const warnings: string[] = []
  const hub = new Hub('demo', plugin, recorder.publish, { warn: (m) => warnings.push(m), ...options })
  plugin.hub = hub
  return { hub, plugin, recorder, warnings }
}

describe('hub', () => {
  it('rotates publication counters without losing state suppression', async () => {
    const { hub } = make()
    await hub.publishState('e', 'd', 'x', true, true)
    assert.ok(hub.takeCounters().sent_bytes > 0)
    await hub.publishState('e', 'd', 'x', true, true)
    assert.deepEqual(hub.takeCounters(), { sent_bytes: 0, suppressed: 1, peak: 1 })
    assert.deepEqual(hub.takeCounters(), { sent_bytes: 0, suppressed: 0, peak: 0 })
  })

  it('waits for refresh completion, backs off on failure and cancels the next tick', async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    let calls = 0
    const first = Promise.withResolvers<boolean>()
    const stop = watch(100, async () => (++calls === 1 ? first.promise : true))
    t.mock.timers.tick(1000)
    assert.equal(calls, 1)
    first.resolve(false)
    await new Promise((resolve) => setImmediate(resolve))
    t.mock.timers.tick(170)
    assert.equal(calls, 1)
    t.mock.timers.tick(30)
    assert.equal(calls, 2)
    await new Promise((resolve) => setImmediate(resolve))
    t.mock.timers.tick(100)
    assert.equal(calls, 3)
    stop()
    await new Promise((resolve) => setImmediate(resolve))
    t.mock.timers.tick(1000)
    assert.equal(calls, 3)
  })

  it('filters only consecutive equal background states, never events, commands or snapshots', async () => {
    const { hub, recorder } = make()
    const value = { mode: 'heat', current: 20 }
    await hub.publishState('e', 'd', 'x', value, true)
    await hub.publishState('e', 'd', 'x', { current: 20, mode: 'heat' }, true)
    value.current = 21
    await hub.publishState('e', 'd', 'x', value, true)
    value.current = 20
    await hub.publishState('e', 'd', 'x', value, true)
    await hub.publishState('e', 'd', 'x', value, false)
    await hub.publishState('e', 'd', 'x', value, false, 'cmd')
    await hub.publishState('other', 'd', 'x', value, false)
    await hub.publishDevices('e', [])
    await hub.publishState('e', 'd', 'x', value, false)
    await hub.fire('e', 'press', {})
    await hub.fire('e', 'press', {})
    const states = recorder.on('state').map((m) => m.payload as { state: { current: number }; request?: string })
    assert.deepEqual(states.map((m) => m.state.current), [20, 21, 20, 20, 20, 20, 20])
    assert.equal(states[4]?.request, 'cmd')
    assert.equal(recorder.on('event').length, 2)
  })

  it('retries after uncertain publication and clears state on reconnect', async () => {
    const { hub, recorder } = make()
    const send = () => hub.publishState('e', 'd', 'x', true, true)
    await send()
    recorder.failing = true
    await assert.rejects(hub.publishState('e', 'd', 'x', false, true), PublishError)
    recorder.failing = false
    await Promise.all([send(), send(), send()])
    await hub.announce()
    await send()
    assert.equal(recorder.on('state').length, 3)
  })

  it('ignores expired and malformed requests', async () => {
    const { hub, plugin, recorder } = make()
    await hub.dispatch(PREFIX + 'start', request('r1', { entry: 'e' }, -1))
    await hub.dispatch(PREFIX + 'start', Buffer.from('{"id":"a/b","expires":9999999999999}'))
    await hub.dispatch(PREFIX + 'start', Buffer.from('nope'))
    await hub.dispatch(PREFIX + 'start', Buffer.from('{"id":"r2","expires":1e999}'))
    await hub.dispatch(PREFIX + 'start', request('r3', { entry: 'e' }, 2 * 3_600_000))
    assert.deepEqual(plugin.calls, [])
    assert.equal(recorder.messages.length, 0)
  })

  it('answers a repeated id with the cached reply', async () => {
    const { hub, plugin, recorder } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: { a: 1 } }))
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: { a: 2 } }))
    assert.deepEqual(plugin.calls, ['setup'])
    const replies = recorder.on('reply/r1')
    assert.equal(replies.length, 2)
    assert.deepEqual(replies[1]!.payload, { type: 'done', title: 'Demo', data: { a: 1 } })
    assert.deepEqual(replies[0]!.options.correlation, Buffer.from('r1'))
  })

  it('replies on the response topic with the correlation data', async () => {
    const { hub, recorder } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: {} }), 'custom/topic', Buffer.from('corr'))
    assert.equal(recorder.messages[0]!.topic, 'custom/topic')
    assert.deepEqual(recorder.messages[0]!.options.correlation, Buffer.from('corr'))
  })

  it('passes the callback and can redirect', async () => {
    const { hub, recorder } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: { oauth: true }, callback: 'https://cb' }))
    assert.deepEqual(recorder.on('reply/r1')[0]!.payload, {
      type: 'redirect',
      url: 'https://cb',
      context: { step: 2 },
    })
  })

  it('turns plugin errors into their message and crashes into a generic one', async () => {
    const { hub, recorder, warnings } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: { fail: 'plugin' } }))
    await hub.dispatch(PREFIX + 'setup', request('r2', { data: { fail: 'crash', secret: 'hunter2' } }))
    assert.deepEqual(recorder.on('reply/r1')[0]!.payload, { type: 'error', message: 'bad host' })
    assert.deepEqual(recorder.on('reply/r2')[0]!.payload, { type: 'error', message: 'Internal error' })
    assert.ok(warnings.every((w) => !w.includes('hunter2')))
  })

  it('tags start state with the request id before replying', async () => {
    const { hub, recorder } = make()
    await hub.dispatch(PREFIX + 'start', request('s1', { entry: 'e1', data: {} }))
    assert.deepEqual(
      recorder.messages.map((m) => m.topic),
      [PREFIX + 'state', PREFIX + 'reply/s1'],
    )
    assert.deepEqual(recorder.messages[0]!.payload, {
      entry: 'e1',
      device: 'dev',
      entity: 'temp',
      state: 21.5,
      available: true,
      request: 's1',
    })

    it('holds live changes and events until after the snapshot reply', async () => {
      const { hub, plugin, recorder } = make()
      const snapshot = Promise.withResolvers<void>()
      const finish = Promise.withResolvers<void>()
      plugin.start = async (entry, _, id) => {
        await hub.publishDevices(entry, [], id)
        snapshot.resolve()
        await finish.promise
        await hub.publishState(entry, 'd', 'x', 1, true, id)
      }
      const start = hub.dispatch(PREFIX + 'start', request('s1', { entry: 'e' }))
      await snapshot.promise
      const live = hub.publishState('e', 'd', 'x', 2, true)
      const press = hub.fire('e', 'press', {})
      finish.resolve()
      await Promise.all([start, live, press])
      assert.deepEqual(recorder.messages.map((m) => m.topic.slice(PREFIX.length)), [
        'devices', 'state', 'reply/s1', 'state', 'event',
      ])
    })
  })

  it('replies error to start when publishing fails', async () => {
    const { hub, recorder } = make()
    recorder.failing = true
    await hub.dispatch(PREFIX + 'start', request('s1', { entry: 'e1', data: {} }))
    assert.deepEqual(recorder.on('reply/s1')[0]!.payload, { type: 'error', message: 'Publish failed' })
  })

  it('publishes non-finite state as null and omits a missing request', async () => {
    const { hub, recorder } = make()
    await hub.publishState('e', 'd', 'x', Number.NaN, false)
    assert.deepEqual(recorder.on('state')[0]!.payload, { entry: 'e', device: 'd', entity: 'x', state: null, available: false })
  })

  it('gives commands their request id', async () => {
    const { hub, plugin } = make()
    await hub.dispatch(PREFIX + 'command', request('c1', { entry: 'e', device: 'd', entity: 'x', name: 'n', data: {} }))
    assert.deepEqual(plugin.calls, ['command c1'])
  })

  it('rejects new ids when the cache is full but still answers duplicates', async () => {
    const { hub, plugin, recorder } = make()
    for (let i = 0; i < CACHE_SIZE; i++) await hub.dispatch(PREFIX + 'setup', request(`r${i}`, { data: {} }))
    await hub.dispatch(PREFIX + 'setup', request('r0', { data: {} }))
    await hub.dispatch(PREFIX + 'setup', request('new', { data: {} }))
    assert.equal(plugin.calls.length, CACHE_SIZE)
    assert.deepEqual(recorder.on('reply/new')[0]!.payload, { type: 'error', message: 'Busy' })
  })

  it('evicts expired replies', async () => {
    const { hub, plugin } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: {} }, 20))
    await new Promise((r) => setTimeout(r, 30))
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: {} }))
    assert.deepEqual(plugin.calls, ['setup', 'setup'])
  })

  it('fires events with optional keys', async () => {
    const { hub, recorder } = make()
    await hub.fire('e', 'pressed', { n: 1 }, 'd')
    assert.deepEqual(recorder.on('event')[0]!.payload, { entry: 'e', device: 'd', name: 'pressed', data: { n: 1 } })
  })

  it('publishes devices without undefined fields', async () => {
    const { hub, recorder } = make()
    await hub.publishDevices('e', [{ key: 'd', name: 'D', secrets: { stream: 'x' }, entities: [{ key: 't', kind: 'sensor', name: 'T' }] }], 'r')
    assert.deepEqual(recorder.on('devices')[0]!.payload, {
      entry: 'e',
      request: 'r',
      devices: [{ key: 'd', name: 'D', secrets: { stream: 'x' }, entities: [{ key: 't', kind: 'sensor', name: 'T' }] }],
    })
  })

  it('retries entry updates until acked', async () => {
    const { hub, recorder } = make({ requestTimeoutMs: 20 })
    const done = hub.updateEntry('e', { token: 'x' })
    await new Promise((r) => setTimeout(r, 50))
    const sent = recorder.on('entry/update')
    assert.ok(sent.length >= 2)
    const first = sent[0]!.payload as { id: string }
    assert.ok(sent.every((m) => (m.payload as { id: string }).id === first.id))
    assert.equal(sent[0]!.options.responseTopic, `${PREFIX}reply/${first.id}`)
    await hub.dispatch(`${PREFIX}reply/${first.id}`, Buffer.from('{"type":"ok"}'))
    await done
  })

  it('stops entry updates at the deadline and surfaces errors', async () => {
    const { hub, recorder } = make({ requestTimeoutMs: 20, updateDeadlineMs: 50 })
    await assert.rejects(hub.updateEntry('e', {}), /timed out/)
    const last = recorder.on('entry/update').at(-1)!.payload as { expires: number }
    assert.ok(last.expires > 0)
    const failing = hub.updateEntry('e', {})
    await new Promise((r) => setTimeout(r, 5))
    const id = (recorder.on('entry/update').at(-1)!.payload as { id: string }).id
    await hub.dispatch(`${PREFIX}reply/${id}`, Buffer.from('{"type":"error","message":"nope"}'))
    await assert.rejects(failing, /nope/)
  })

  it('cleans and truncates log messages and rejects unknown levels', async () => {
    const { hub, recorder } = make()
    await hub.log('info', 'a\nb' + 'x'.repeat(300), 'e')
    const payload = recorder.on('log')[0]!.payload as { message: string; entry: string }
    assert.equal(payload.message.length, 256)
    assert.ok(payload.message.startsWith('a b'))
    await assert.rejects(hub.log('debug' as 'info', 'x'))
  })

  it('sends reason, code and safe details on errors and logs', async () => {
    const { hub, recorder } = make()
    await hub.dispatch(PREFIX + 'setup', request('r1', { data: { fail: 'detailed' } }))
    assert.deepEqual(recorder.on('reply/r1')[0]!.payload, {
      type: 'error',
      message: 'Sign-in refused: wrong email or password',
      reason: 'wrong_credentials',
      code: 'NotAuthorizedException',
      details: { username: 'a@b.c', nested: [{ n: 1 }] },
    })
    await hub.log('warning', 'Cannot reach X', 'e', { device: 'd', reason: 'timeout', details: { secret: 's' } })
    assert.deepEqual(recorder.on('log')[0]!.payload, {
      level: 'warning',
      entry: 'e',
      device: 'd',
      message: 'Cannot reach X',
      reason: 'timeout',
    })
  })

  it('logs problems once per change and only clears reported ones', async () => {
    const { hub, recorder } = make()
    const problem = new Problem(hub, 'e')
    await problem.clear()
    await problem.report('warning', 'Cannot reach X')
    await problem.report('warning', 'Cannot reach X')
    recorder.failing = true
    await problem.report('error', 'Other')
    recorder.failing = false
    await problem.report('error', 'Other')
    await problem.clear()
    await problem.clear()
    assert.deepEqual(
      recorder.on('log').map((m) => (m.payload as { message: string }).message),
      ['Cannot reach X', 'Other', 'Connected again'],
    )
  })

  it('notifies changes once and clears only what it sent', async () => {
    const { hub, recorder, warnings } = make()
    await hub.notifyClear('filter')
    recorder.failing = true
    await hub.notify('filter', 'Filter change due', { level: 'info' })
    recorder.failing = false
    for (let i = 0; i < 2; i++) {
      await hub.notify('filter', { en: 'Filter\nchange due', it: 'Cambiare il filtro' }, { level: 'info', audience: 'all', entry: 'e1', device: 't1' })
    }
    await hub.notify('filter', 'x'.repeat(150), { entry: 'e1' })
    await hub.notifyClear('filter')
    await hub.notifyClear('filter')
    const sent = recorder.on('notify').map((m) => m.payload as JsonObject)
    assert.deepEqual(sent[0], {
      key: 'filter',
      level: 'info',
      title: { en: 'Filter change due', it: 'Cambiare il filtro' },
      audience: 'all',
      entry: 'e1',
      device: 't1',
    })
    assert.equal(((sent[1]?.title as JsonObject).en as string).length, 100)
    assert.deepEqual(sent[2], { key: 'filter', clear: true })
    assert.equal(sent.length, 3)
    assert.deepEqual(warnings, ['notification filter not sent (PublishError)'])
  })

  it('refuses bad notifications', async () => {
    const { hub, recorder } = make()
    await assert.rejects(hub.notify('a b', 'x'))
    await assert.rejects(hub.notify('k', 'x', { level: 'debug' as never }))
    await assert.rejects(hub.notify('k', 'x', { device: 'd' }))
    await assert.rejects(hub.notify('k', { de: 'x' } as never))
    await assert.rejects(hub.notify('k', '\u202e'))
    assert.deepEqual(recorder.on('notify'), [])
  })
})
