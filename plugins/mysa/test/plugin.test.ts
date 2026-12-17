import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import { describe, it, type TestContext } from 'node:test'
import { Hub, type JsonObject, type PluginError } from 'casona-plugin'
import { CognitoUserSession } from 'amazon-cognito-identity-js'
import { MysaApiError, UnauthenticatedError, type DeviceStates, type Devices, type Homes, type MysaDeviceMode } from 'mysa-js-sdk'
import { classify, internals, reason, Session } from '../src/auth.js'
import {
  CONFIRM_MS,
  FLOOR,
  HUMIDITY,
  MysaPlugin,
  SIGN_IN_REFUSED,
  THERMOSTAT,
  WATCH_MS,
  type Api,
  type Cloud,
  type Connection,
} from '../src/plugin.js'

const PREFIX = 'hub/plugins/mysa/'

function cognitoError(code: string): Error {
  return Object.assign(new Error('Incorrect username or password.'), { code })
}

class FakeApi implements Api {
  readonly emitter = new EventEmitter()
  devices: Devices = {
    DevicesObj: {
      inf: { Id: 'inf', Model: 'INF-V1-0', Name: 'Bathroom', Home: 'h1', MinSetpoint: 5, MaxSetpoint: 30 },
      bb: { Id: 'bb', Model: 'BB-V2-0-L', Name: 'Office', Home: 'h1', MinSetpoint: 5, MaxSetpoint: 30 },
      ac: { Id: 'ac', Model: 'AC-V1-1', Name: 'AC', Home: 'h1' },
      other: { Id: 'other', Model: 'BB-V1-1', Name: 'Cottage', Home: 'h2' },
    },
  }
  states: DeviceStates = {
    DeviceStatesObj: {
      inf: {
        Device: 'inf',
        Timestamp: 1,
        CorrectedTemp: { t: 1, v: 21.34 },
        Humidity: { t: 1, v: 40.4 },
        SetPoint: { t: 1, v: 22 },
        TstatMode: { t: 1, v: 3 },
        Connected: { t: 1, v: true },
      },
      bb: { Device: 'bb', Timestamp: 1, CorrectedTemp: { t: 1, v: 19 }, TstatMode: { t: 1, v: 1 } },
    },
  }
  homes: Homes = { Homes: [{ Id: 'h1', Name: 'Demo Home' }] }
  failWith: unknown
  sent: [string, number | undefined, MysaDeviceMode | undefined][] = []
  echo = true
  live: string[] = []

  async getDevices(): Promise<Devices> {
    if (this.failWith !== undefined) throw this.failWith
    return this.devices
  }
  async getDeviceStates(): Promise<DeviceStates> {
    if (this.failWith !== undefined) throw this.failWith
    return this.states
  }
  async getHomes(): Promise<Homes> {
    return this.homes
  }
  async setDeviceState(deviceId: string, setPoint?: number, mode?: MysaDeviceMode): Promise<void> {
    this.sent.push([deviceId, setPoint, mode])
    if (this.echo) {
      setImmediate(() =>
        this.emitter.emit('stateChanged', { deviceId, setPoint: setPoint ?? 22, mode: mode ?? 'heat' }),
      )
    }
  }
  async startRealtimeUpdates(deviceId: string): Promise<void> {
    this.live.push(deviceId)
  }
  async stopRealtimeUpdates(deviceId: string): Promise<void> {
    this.live = this.live.filter((id) => id !== deviceId)
  }
}

class FakeCloud implements Cloud {
  api = new FakeApi()
  token = 'refresh-1'
  opened: string[] = []
  closed = 0
  signInError: unknown
  async signIn(): Promise<CognitoUserSession> {
    if (this.signInError !== undefined) throw this.signInError
    return {} as CognitoUserSession
  }
  open(username: string, start: CognitoUserSession | string): Connection {
    this.opened.push(typeof start === 'string' ? `${username}:${start}` : `${username}:session`)
    const token = () => this.token
    const close = async () => {
      this.closed += 1
    }
    return {
      client: this.api,
      get refreshToken() {
        return token()
      },
      close,
    }
  }
}

class Recorder {
  messages: { topic: string; payload: Record<string, unknown> }[] = []
  publish = async (topic: string, payload: Buffer): Promise<void> => {
    const text = payload.toString()
    this.messages.push({ topic, payload: text.startsWith('{') ? JSON.parse(text) : { text } })
  }
  on(topic: string): Record<string, unknown>[] {
    return this.messages.filter((m) => m.topic === PREFIX + topic).map((m) => m.payload)
  }
  state(device: string, entity: string): Record<string, unknown> | undefined {
    return this.on('state').filter((m) => m.device === device && m.entity === entity).at(-1)
  }
}

function make() {
  const cloud = new FakeCloud()
  const plugin = new MysaPlugin(cloud)
  const recorder = new Recorder()
  plugin.hub = new Hub('mysa', plugin, recorder.publish, { warn: () => {}, requestTimeoutMs: 20, updateDeadlineMs: 60 })
  return { cloud, plugin, recorder }
}

const DATA: JsonObject = { username: 'me@example.com', refresh_token: 'refresh-1', home: 'h1' }

function request(id: string, fields: JsonObject): Buffer {
  return Buffer.from(JSON.stringify({ id, expires: Date.now() + 10_000, ...fields }))
}

const tick = () => new Promise((r) => setImmediate(r))

describe('setup', () => {
  it('stores only the username, refresh token and home', async () => {
    const { plugin, cloud } = make()
    const result = await plugin.setup({ email: ' me@example.com ', password: 'pw' }, null)
    assert.deepEqual(result, { type: 'done', title: 'Demo Home', data: DATA })
    assert.equal(cloud.closed, 1)
  })

  it('asks for the home when there are several, then validates the pick', async () => {
    const { plugin, cloud } = make()
    cloud.api.homes = { Homes: [{ Id: 'h1', Name: 'Home' }, { Id: 'h2', Name: 'Home' }] }
    const form = await plugin.setup({ email: 'me@example.com', password: 'pw' }, null)
    assert.equal(form.type, 'form')
    assert.ok(form.type === 'form' && form.context !== null && typeof form.context === 'object')
    const context = (form as { context: JsonObject }).context
    assert.equal(JSON.stringify(context).includes('pw'), false)
    assert.deepEqual(await plugin.setup({ home: 'Home (2)' }, context), {
      type: 'done',
      title: 'Home (2)',
      data: { ...DATA, home: 'h2' },
    })
    await assert.rejects(plugin.setup({ home: 'Nope' }, context), /Pick one/)
  })

  it('maps sign-in failures to fixed messages', async () => {
    const { plugin, cloud } = make()
    cloud.signInError = cognitoError('NotAuthorizedException')
    await assert.rejects(plugin.setup({ email: 'a@b.c', password: 'pw' }, null), (error: PluginError) => {
      assert.match(error.message, /wrong email or password/)
      assert.deepEqual(error.failure, {
        reason: 'wrong_credentials',
        code: 'NotAuthorizedException',
        details: { error: 'Error', username: 'a@b.c' },
      })
      assert.ok(!JSON.stringify(error.failure).includes('pw'))
      return true
    })
    cloud.signInError = cognitoError('TooManyRequestsException')
    await assert.rejects(plugin.setup({ email: 'a@b.c', password: 'pw' }, null), /rate-limiting/)
    cloud.signInError = Object.assign(new Error('fetch failed'), { code: 'NetworkError' })
    await assert.rejects(plugin.setup({ email: 'a@b.c', password: 'pw' }, null), /^Error: Cannot reach Mysa$/)
    await assert.rejects(plugin.setup({ email: 'a@b.c' }, null), /required/)
  })
})

describe('entry', () => {
  it('lists supported devices of the home and publishes tagged state', async () => {
    const { plugin, recorder, cloud } = make()
    await plugin.hub.dispatch(PREFIX + 'start', request('s1', { entry: 'e1', data: DATA }))
    assert.deepEqual(recorder.on('reply/s1')[0], { type: 'ok' })
    assert.deepEqual(cloud.opened, ['me@example.com:refresh-1'])
    const devices = recorder.on('devices')[0]!
    assert.equal(devices.request, 's1')
    const list = devices.devices as { key: string; model: string; entities: { key: string; modes?: string[] }[] }[]
    assert.deepEqual(list[0]!.entities[0]!.modes, ['off', 'heat'])
    assert.deepEqual(
      list.map((d) => [d.key, d.model, d.entities.map((e) => e.key)]),
      [
        ['inf', 'INF-V1-0', [THERMOSTAT, HUMIDITY, FLOOR]],
        ['bb', 'BB-V2-0-L', [THERMOSTAT, HUMIDITY]],
      ],
    )
    assert.deepEqual(recorder.state('inf', THERMOSTAT), {
      entry: 'e1',
      device: 'inf',
      entity: THERMOSTAT,
      state: { current: 21.3, mode: 'heat', unit: '°C', heat_setpoint: 22 },
      available: true,
      request: 's1',
    })
    assert.deepEqual(recorder.state('bb', THERMOSTAT)!.state, { current: 19, mode: 'off', unit: '°C' })
    assert.equal(recorder.state('inf', HUMIDITY)!.state, 40)
    assert.equal(recorder.state('inf', FLOOR)!.available, false)
    assert.deepEqual(
      recorder.on('log').map((m) => m.message),
      ['Skipped 1 thermostat Casona does not support (AC-V1-1)'],
    )
    const replyIndex = recorder.messages.findIndex((m) => m.topic === PREFIX + 'reply/s1')
    assert.ok(recorder.messages.slice(replyIndex).every((m) => m.topic !== PREFIX + 'devices'))
    await tick()
    assert.deepEqual(cloud.api.live, ['inf', 'bb'])
    await plugin.stop('e1')
    assert.equal(cloud.closed, 1)
  })

  it('applies live status and publishes only changes', async () => {
    const { plugin, recorder, cloud } = make()
    await plugin.start('e1', DATA, 's1')
    const before = recorder.on('state').length
    cloud.api.emitter.emit('statusChanged', { deviceId: 'inf', temperature: 21.31, humidity: 40, setPoint: 22, floorTemperature: 25.04 })
    await tick()
    assert.deepEqual(recorder.state('inf', FLOOR), { entry: 'e1', device: 'inf', entity: FLOOR, state: 25, available: true })
    assert.equal(recorder.on('state').length, before + 1)
    cloud.api.emitter.emit('stateChanged', { deviceId: 'inf', mode: 'off', setPoint: 22 })
    await tick()
    assert.deepEqual(recorder.state('inf', THERMOSTAT)!.state, { current: 21.3, mode: 'off', unit: '°C' })
    await plugin.stop('e1')
  })

  it('uses no fallback reads or state publishes for 50 devices reporting unchanged values', async (t) => {
    const { plugin, recorder, cloud } = make()
    const api = cloud.api
    const ids = Array.from({ length: 50 }, (_, i) => `bb${i}`)
    api.devices.DevicesObj = Object.fromEntries(ids.map((Id) => [Id, { ...api.devices.DevicesObj.bb!, Id }]))
    api.states.DeviceStatesObj = Object.fromEntries(ids.map((Device) => [Device, { ...api.states.DeviceStatesObj.bb!, Device }]))
    const reads = t.mock.method(api, 'getDeviceStates')
    t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1_000_000 })
    await plugin.start('e', DATA, 's1')
    try {
      await tick()
      assert.equal(api.live.length, 50)
      const snapshot = recorder.on('state').length
      for (let i = 0; i < 15; i++) {
        for (const deviceId of ids) api.emitter.emit('stateChanged', { deviceId, mode: 'off' })
        t.mock.timers.tick(WATCH_MS)
        await tick()
      }
      assert.equal(reads.mock.callCount(), 1)
      assert.equal(recorder.on('state').length, snapshot)
      for (let i = 0; i < 3; i++) {
        t.mock.timers.tick(WATCH_MS)
        await tick()
      }
      assert.equal(reads.mock.callCount(), 2)
    } finally {
      await plugin.stop('e')
    }
  })

  it('reports a sign-in error when the refresh token is refused', async () => {
    const { plugin, recorder, cloud } = make()
    cloud.api.failWith = new UnauthenticatedError('x', cognitoError('NotAuthorizedException'))
    await plugin.hub.dispatch(PREFIX + 'start', request('s1', { entry: 'e1', data: DATA }))
    assert.deepEqual(recorder.on('reply/s1')[0], {
      type: 'error',
      message: SIGN_IN_REFUSED,
      reason: 'wrong_credentials',
      code: 'NotAuthorizedException',
      details: { error: 'UnauthenticatedError' },
    })
    assert.equal(cloud.closed, 1)
    assert.equal(plugin.accounts.size, 0)
  })

  it('reports rate limiting and unreachable cloud on start', async () => {
    const { plugin, cloud } = make()
    cloud.api.failWith = new MysaApiError(new Response(null, { status: 429, statusText: 'Too Many' }))
    await assert.rejects(plugin.start('e1', DATA, 's1'), /rate-limiting requests; retrying later/)
    cloud.api.failWith = new TypeError('fetch failed')
    await assert.rejects(plugin.start('e1', DATA, 's2'), /^Error: Cannot reach Mysa$/)
  })

  it('logs unexpected model strings as unknown', async () => {
    const { plugin, recorder, cloud } = make()
    cloud.api.devices.DevicesObj.ac!.Model = 'me@example.com'
    await plugin.start('e1', DATA, 's1')
    assert.deepEqual(
      recorder.on('log').map((m) => m.message),
      ['Skipped 1 thermostat Casona does not support (unknown)'],
    )
    await plugin.stop('e1')
  })

  it('rejects incomplete entry data', async () => {
    const { plugin } = make()
    await assert.rejects(plugin.start('e1', { username: 'x' }, 's1'), /set the connection up again/)
  })

  it('restarts idempotently and reopens when the data changes', async () => {
    const { plugin, cloud } = make()
    await plugin.start('e1', DATA, 's1')
    await plugin.start('e1', DATA, 's2')
    assert.equal(cloud.opened.length, 1)
    await plugin.start('e1', { ...DATA, home: 'h2' }, 's3')
    assert.equal(cloud.opened.length, 2)
    assert.equal(cloud.closed, 1)
    await plugin.stop('e1')
  })

  it('saves a rotated refresh token with entry/update', async () => {
    const { plugin, recorder, cloud } = make()
    await plugin.start('e1', DATA, 's1')
    await tick()
    cloud.token = 'refresh-2'
    const account = plugin.accounts.get('e1')!
    const saving = account.persistToken()
    await tick()
    const update = recorder.on('entry/update')[0]!
    assert.deepEqual(update.data, { ...DATA, refresh_token: 'refresh-2' })
    await plugin.hub.dispatch(`${PREFIX}reply/${update.id}`, Buffer.from('{"type":"ok"}'))
    await saving
    assert.equal(account.data.refresh_token, 'refresh-2')
    await plugin.stop('e1')
  })

  it('stops only after a pending token save settles', async () => {
    const { plugin, recorder, cloud } = make()
    await plugin.start('e1', DATA, 's1')
    cloud.token = 'refresh-2'
    void plugin.accounts.get('e1')!.persistToken()
    await tick()
    const stopping = plugin.stop('e1')
    await tick()
    assert.equal(cloud.closed, 0)
    const update = recorder.on('entry/update')[0]!
    await plugin.hub.dispatch(`${PREFIX}reply/${update.id}`, Buffer.from('{"type":"ok"}'))
    await stopping
    assert.equal(cloud.closed, 1)
  })

  it('republishes the device list when thermostats come and go', async () => {
    const { plugin, recorder, cloud } = make()
    await plugin.start('e1', DATA, 's1')
    await tick()
    const objects = cloud.api.devices.DevicesObj!
    delete objects.bb
    objects.new = { Id: 'new', Model: 'BB-V1-1', Name: 'Hall', Home: 'h1' }
    await plugin.accounts.get('e1')!.relist()
    const latest = recorder.on('devices').at(-1)!
    assert.equal(latest.request, undefined)
    assert.deepEqual((latest.devices as { key: string }[]).map((d) => d.key), ['inf', 'new'])
    assert.equal(recorder.state('inf', THERMOSTAT)!.available, true)
    assert.deepEqual(cloud.api.live, ['inf'])
    await plugin.stop('e1')
  })
})

describe('commands', () => {
  async function started() {
    const env = make()
    await env.plugin.start('e1', DATA, 's1')
    return env
  }

  it('sets the heat setpoint once the thermostat confirms it', async () => {
    const { plugin, recorder, cloud } = await started()
    await plugin.hub.dispatch(
      PREFIX + 'command',
      request('c1', { entry: 'e1', device: 'inf', entity: THERMOSTAT, name: 'set_setpoints', data: { heat: 22 } }),
    )
    assert.deepEqual(recorder.on('reply/c1')[0], { type: 'ok' })
    assert.deepEqual(cloud.api.sent, [['inf', 22, undefined]])
    const states = recorder.on('state').filter((m) => m.device === 'inf' && m.entity === THERMOSTAT)
    assert.deepEqual(
      states.map((m) => m.request),
      ['s1', 'c1'],
    )
    await plugin.stop('e1')
  })

  it('sets the mode', async () => {
    const { plugin, cloud } = await started()
    await plugin.command('e1', 'bb', THERMOSTAT, 'set_mode', { mode: 'heat' }, 'c1')
    assert.deepEqual(cloud.api.sent, [['bb', undefined, 'heat']])
    await plugin.stop('e1')
  })

  it('rejects what the thermostat cannot do', async () => {
    const { plugin, cloud } = await started()
    await assert.rejects(plugin.command('e1', 'inf', THERMOSTAT, 'set_setpoints', { heat: 40 }, 'x'), /between 5 and 30/)
    await assert.rejects(plugin.command('e1', 'inf', THERMOSTAT, 'set_setpoints', { cool: 24 }, 'x'), /only heats/)
    await assert.rejects(plugin.command('e1', 'inf', THERMOSTAT, 'set_mode', { mode: 'cool' }, 'x'), (error: PluginError) => {
      assert.match(error.message, /only off and heat/)
      assert.deepEqual(error.failure, { reason: 'unsupported', code: 'mode_not_supported', details: { supported: ['off', 'heat'] } })
      return true
    })
    await assert.rejects(plugin.command('e1', 'inf', HUMIDITY, 'set_mode', { mode: 'off' }, 'x'), /Unknown entity/)
    await assert.rejects(plugin.command('e1', 'ac', THERMOSTAT, 'set_mode', { mode: 'off' }, 'x'), /Unknown entity/)
    await assert.rejects(plugin.command('e2', 'inf', THERMOSTAT, 'set_mode', { mode: 'off' }, 'x'), /not started/)
    assert.deepEqual(cloud.api.sent, [])
    await plugin.stop('e1')
  })

  it('checks the cloud state when no confirmation arrives', async (t: TestContext) => {
    const { plugin, cloud } = await started()
    cloud.api.echo = false
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const pending = plugin.command('e1', 'inf', THERMOSTAT, 'set_setpoints', { heat: 23 }, 'c1')
    for (let i = 0; i < 20; i++) await Promise.resolve()
    t.mock.timers.tick(CONFIRM_MS)
    await assert.rejects(pending, /did not apply/)
    t.mock.timers.reset()
    await plugin.stop('e1')
  })

  it('does not trust cached state when the cloud read lacks the device', async (t: TestContext) => {
    const { plugin, cloud } = await started()
    cloud.api.echo = false
    cloud.api.states = { DeviceStatesObj: {} }
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const pending = plugin.command('e1', 'inf', THERMOSTAT, 'set_setpoints', { heat: 22 }, 'c1')
    for (let i = 0; i < 20; i++) await Promise.resolve()
    t.mock.timers.tick(CONFIRM_MS)
    await assert.rejects(pending, /did not apply/)
    t.mock.timers.reset()
    await plugin.stop('e1')
  })

  it('hides cloud errors behind fixed text', async () => {
    const { plugin, cloud } = await started()
    cloud.api.setDeviceState = async () => {
      throw new MysaApiError(new Response('secret body', { status: 500 }))
    }
    await assert.rejects(plugin.command('e1', 'inf', THERMOSTAT, 'set_mode', { mode: 'off' }, 'x'), /^Error: Mysa did not accept the command$/)
    await plugin.stop('e1')
  })
})

describe('auth', () => {
  it('classifies errors without exposing messages', () => {
    assert.equal(classify(new UnauthenticatedError('x', cognitoError('NotAuthorizedException'))), 'signin')
    assert.equal(classify(cognitoError('UserNotFoundException')), 'signin')
    assert.equal(classify(cognitoError('TooManyRequestsException')), 'ratelimit')
    assert.equal(classify(new TypeError('fetch failed')), 'unreachable')
    assert.equal(reason(new UnauthenticatedError('x', cognitoError('NotAuthorizedException'))), 'UnauthenticatedError NotAuthorizedException')
    assert.equal(reason(new MysaApiError(new Response(null, { status: 503 }))), 'MysaApiError 503')
    assert.equal(reason(cognitoError('token=abc')), 'Error other')
  })

  it('resumes the pinned SDK from a refresh token without a password', async () => {
    const session = new Session('me@example.com', 'refresh-1')
    const inner = internals(session.client)
    assert.equal(session.refreshToken, 'refresh-1')
    assert.equal(inner._cognitoUser?.getUsername(), 'me@example.com')
    assert.equal(inner._cognitoUserSession?.isValid(), false)
    await session.close()
    await assert.rejects(session.client.getHomes(), UnauthenticatedError)
    const timer = setInterval(() => {}, 60_000)
    internals(session.client)._realtimeDeviceIds.set('late', timer)
    assert.equal(internals(session.client)._realtimeDeviceIds.size, 0)
    assert.equal((timer as unknown as { _destroyed: boolean })._destroyed, true)
  })

  it('shares one cognito copy with the SDK', () => {
    const ours = createRequire(import.meta.url).resolve('amazon-cognito-identity-js')
    const sdks = createRequire(fileURLToPath(import.meta.resolve('mysa-js-sdk'))).resolve('amazon-cognito-identity-js')
    assert.equal(ours, sdks)
  })
})
