import { readFileSync } from 'node:fs'
import {
  PluginError,
  Problem,
  errorName,
  watch,
  type Device,
  type Entity,
  type Failure,
  type Hub,
  type Json,
  type JsonObject,
  type LogLevel,
  type Plugin,
  type SetupResult,
} from 'casona-plugin'
import type { CognitoUserSession } from 'amazon-cognito-identity-js'
import type {
  DeviceState,
  Devices,
  DeviceStates,
  Homes,
  MysaApiClientEventTypes,
  MysaDeviceMode,
  SetPointChange,
  StateChange,
  Status,
} from 'mysa-js-sdk'
import { ChallengeError, classify, failure, reason, Session, signIn } from './auth.js'

const VERSION = (JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')) as { version: string })
  .version

export const SUPPORTED = /^(BB-V1|BB-V2|INF-V1)(-|$)/i
const IN_FLOOR = /^INF-/i
const RAW_MODES: Record<number, MysaDeviceMode> = { 1: 'off', 2: 'auto', 3: 'heat', 4: 'cool', 5: 'fan_only', 6: 'dry' }
const MODES = ['off', 'heat'] as const
type Mode = (typeof MODES)[number]
const UNIT = '°C'
export const THERMOSTAT = 'thermostat'
export const HUMIDITY = 'humidity'
export const FLOOR = 'floor'
export const STALE_MS = 5 * 60_000
export const WATCH_MS = 120_000
export const INVENTORY_MS = 30 * 60_000
export const FAILURES_BEFORE_UNAVAILABLE = 3
export const COMMAND_TIMEOUT_MS = 9_000
export const CONFIRM_MS = 6_000
const START_TIMEOUT_MS = 25_000
const SETUP_TIMEOUT_MS = 10_000

export const SIGN_IN_REFUSED = 'Sign-in refused: set the connection up again'
export const CANNOT_REACH = 'Cannot reach Mysa'
export const RATE_LIMITED = 'Mysa is rate-limiting requests; '
export const LIVE_UNAVAILABLE = 'Live updates from Mysa are unavailable; retrying'

export const MANIFEST: JsonObject = {
  version: VERSION,
  setup: {
    type: 'object',
    properties: {
      email: { type: 'string', title: 'Email', minLength: 3, maxLength: 254 },
      password: { type: 'string', title: 'Password', format: 'password', minLength: 1, maxLength: 256 },
    },
    required: ['email', 'password'],
  },
  events: {},
}

type Handler<K extends keyof MysaApiClientEventTypes> = (...args: MysaApiClientEventTypes[K]) => void

export interface Api {
  readonly emitter: {
    on<K extends keyof MysaApiClientEventTypes>(event: K, handler: Handler<K>): unknown
    off<K extends keyof MysaApiClientEventTypes>(event: K, handler: Handler<K>): unknown
  }
  getDevices(): Promise<Devices>
  getDeviceStates(): Promise<DeviceStates>
  getHomes(): Promise<Homes>
  setDeviceState(deviceId: string, setPoint?: number, mode?: MysaDeviceMode): Promise<void>
  startRealtimeUpdates(deviceId: string): Promise<void>
  stopRealtimeUpdates(deviceId: string): Promise<void>
}

export interface Connection {
  readonly client: Api
  readonly refreshToken: string | undefined
  close(): Promise<void>
}

export interface Cloud {
  signIn(email: string, password: string): Promise<CognitoUserSession>
  open(username: string, start: CognitoUserSession | string): Connection
}

export const mysaCloud: Cloud = {
  signIn,
  open: (username, start) => new Session(username, start),
}

function problem(error: unknown, retry: string): [LogLevel, string, Failure] {
  const trouble = classify(error)
  if (trouble === 'ratelimit') return ['warning', RATE_LIMITED + retry, failure(error)]
  if (trouble === 'signin') return ['error', SIGN_IN_REFUSED, failure(error)]
  return ['warning', CANNOT_REACH, failure(error)]
}

function deadline<T>(promise: Promise<T>, ms: number): Promise<T> {
  let timer: NodeJS.Timeout | undefined
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(Object.assign(new Error('timed out'), { code: 'TimeoutError' })), ms)
  })
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer))
}

function num(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined
}

function round(value: number | undefined, digits: number): number | undefined {
  if (value === undefined) return undefined
  const factor = 10 ** digits
  return Math.round(value * factor) / factor
}

function label(text: string | undefined, fallback: string): string {
  const clean = (text ?? '').replace(/\p{Cc}/gu, ' ').trim().slice(0, 64)
  return clean || fallback
}

const MODEL = /^[A-Z]{2,3}-V\d{1,2}(-[0-9A-Z]{1,2}){0,2}$/

function model(text: string): string {
  return MODEL.test(text) ? text : 'unknown'
}

interface Thermostat {
  id: string
  name: string
  model: string
  inFloor: boolean
  min: number | undefined
  max: number | undefined
  current?: number | undefined
  humidity?: number | undefined
  floor?: number | undefined
  setPoint?: number | undefined
  mode?: MysaDeviceMode | undefined
  connected: boolean
  seen: number
  live: boolean
}

interface Observation {
  setPoint?: number | undefined
  mode?: MysaDeviceMode | undefined
}

interface Waiter {
  device: string
  check: (seen: Observation) => boolean
  resolve: () => void
}

export interface EntryData {
  username: string
  refresh_token: string
  home: string
}

function entryData(data: JsonObject): EntryData | undefined {
  const { username, refresh_token: token, home } = data
  if (typeof username !== 'string' || typeof token !== 'string' || typeof home !== 'string') return undefined
  if (!username || !token || !home) return undefined
  return { username, refresh_token: token, home }
}

function same(a: EntryData, b: EntryData): boolean {
  return a.username === b.username && a.refresh_token === b.refresh_token && a.home === b.home
}

export class Account {
  readonly entry: string
  data: EntryData
  readonly devices = new Map<string, Thermostat>()
  skipped: string[] = []
  private readonly hub: Hub
  private readonly connection: Connection
  private readonly problem: Problem
  private readonly waiters = new Set<Waiter>()
  private failures = 0
  private commands: Promise<void> = Promise.resolve()
  private pendingCommands = 0
  private cancelWatch?: () => void
  private closed = false
  private listed = 0
  private saving?: Promise<void>
  private readonly onStatus: Handler<'statusChanged'>
  private readonly onState: Handler<'stateChanged'>
  private readonly onSetPoint: Handler<'setPointChanged'>

  constructor(hub: Hub, entry: string, data: EntryData, cloud: Cloud) {
    this.hub = hub
    this.entry = entry
    this.data = data
    this.connection = cloud.open(data.username, data.refresh_token)
    this.problem = new Problem(hub, entry)
    this.onStatus = (status) => this.status(status)
    this.onState = (change) => this.state(change)
    this.onSetPoint = (change) => this.setPoint(change)
    const emitter = this.connection.client.emitter
    emitter.on('statusChanged', this.onStatus)
    emitter.on('stateChanged', this.onState)
    emitter.on('setPointChanged', this.onSetPoint)
  }

  get client(): Api {
    return this.connection.client
  }

  async load(): Promise<void> {
    const devices = await this.client.getDevices()
    const states = await this.client.getDeviceStates()
    this.listed = Date.now()
    const listed = new Map<string, Thermostat>()
    this.skipped = []
    for (const device of Object.values(devices.DevicesObj ?? {})) {
      if (device.Home !== undefined && device.Home !== this.data.home) continue
      if (!SUPPORTED.test(device.Model ?? '')) {
        this.skipped.push(model(device.Model ?? ''))
        continue
      }
      const known = this.devices.get(device.Id)
      const thermostat: Thermostat = {
        connected: true,
        seen: 0,
        live: false,
        ...known,
        id: device.Id,
        name: label(device.Name, 'Mysa'),
        model: model(device.Model),
        inFloor: IN_FLOOR.test(device.Model),
        min: num(device.MinSetpoint),
        max: num(device.MaxSetpoint),
      }
      listed.set(device.Id, thermostat)
      const state = states.DeviceStatesObj?.[device.Id]
      if (state !== undefined) this.rest(thermostat, state)
    }
    for (const [id, gone] of this.devices) {
      if (gone.live && !listed.has(id)) {
        await this.client.stopRealtimeUpdates(id).catch((error: unknown) => console.warn(`entry ${this.entry}: live updates not stopped (${reason(error)})`))
      }
    }
    this.devices.clear()
    for (const [id, thermostat] of listed) this.devices.set(id, thermostat)
  }

  async logSkipped(): Promise<void> {
    if (this.skipped.length === 0) return
    const noun = this.skipped.length === 1 ? 'thermostat' : 'thermostats'
    const models = [...new Set(this.skipped)].join(', ')
    await this.hub.log('info', `Skipped ${this.skipped.length} ${noun} Casona does not support (${models})`, this.entry).catch(
      () => undefined,
    )
  }

  deviceList(): Device[] {
    return [...this.devices.values()].map((t) => {
      const entities: Entity[] = [
        { key: THERMOSTAT, kind: 'thermostat', name: 'Thermostat', modes: [...MODES] },
        { key: HUMIDITY, kind: 'sensor', name: 'Humidity', unit: '%' },
      ]
      if (t.inFloor) entities.push({ key: FLOOR, kind: 'sensor', name: 'Floor temperature', unit: UNIT })
      return { key: t.id, name: t.name, model: t.model, manufacturer: 'Mysa', entities }
    })
  }

  async announce(request?: string): Promise<void> {
    await this.hub.publishDevices(this.entry, this.deviceList(), request)
    await this.publish(request)
  }

  begin(): void {
    if (!this.closed) this.cancelWatch ??= watch(WATCH_MS, () => this.tick())
  }

  private async tick(): Promise<boolean> {
    if (Date.now() - this.listed > INVENTORY_MS) await this.relist()
    await this.goLive()
    if (this.closed) return false
    const now = Date.now()
    if ([...this.devices.values()].some((t) => now - t.seen > STALE_MS)) await this.refresh()
    await this.persistToken()
    return this.failures < FAILURES_BEFORE_UNAVAILABLE
  }

  private async goLive(): Promise<void> {
    let failed = false
    for (const t of this.devices.values()) {
      if (t.live || this.closed) continue
      try {
        await this.client.startRealtimeUpdates(t.id)
        t.live = true
      } catch (error) {
        failed = true
        console.warn(`entry ${this.entry}: live updates failed (${reason(error)})`)
        if (classify(error) !== 'unreachable') {
          await this.problem.report(...problem(error, 'retrying later'))
          return
        }
      }
    }
    if (failed) await this.problem.report('warning', LIVE_UNAVAILABLE, { reason: 'connection_lost', code: 'live_updates' })
  }

  async refresh(): Promise<void> {
    try {
      const states = await this.client.getDeviceStates()
      if (this.closed) return
      this.failures = 0
      for (const t of this.devices.values()) {
        const state = states.DeviceStatesObj?.[t.id]
        if (state !== undefined) this.rest(t, state)
      }
      if ([...this.devices.values()].every((t) => t.live)) await this.problem.clear()
    } catch (error) {
      if (this.closed) return
      this.failures += 1
      if (classify(error) === 'signin') this.failures = Math.max(this.failures, FAILURES_BEFORE_UNAVAILABLE)
      console.warn(`entry ${this.entry}: refresh failed (${reason(error)})`)
      if (this.failures >= FAILURES_BEFORE_UNAVAILABLE) {
        await this.problem.report(...problem(error, 'retrying later'))
      }
    }
    await this.publish().catch((error) => console.warn(`entry ${this.entry}: state not published (${errorName(error)})`))
  }

  async relist(): Promise<void> {
    this.listed = Date.now()
    try {
      await this.load()
      if (!this.closed) await this.announce()
    } catch (error) {
      console.warn(`entry ${this.entry}: device list not refreshed (${reason(error)})`)
    }
  }

  persistToken(): Promise<void> {
    this.saving ??= this.save().finally(() => (this.saving = undefined))
    return this.saving
  }

  private async save(): Promise<void> {
    const token = this.connection.refreshToken
    if (token === undefined || token === this.data.refresh_token || this.closed) return
    const data = { ...this.data, refresh_token: token }
    try {
      await this.hub.updateEntry(this.entry, { ...data })
      this.data = data
      console.info(`entry ${this.entry}: refreshed token saved`)
    } catch (error) {
      console.warn(`entry ${this.entry}: refreshed token not saved (${errorName(error)})`)
    }
  }

  private rest(t: Thermostat, state: DeviceState): void {
    t.current = round(num(state.CorrectedTemp?.v) ?? num(state.SensorTemp?.v), 1) ?? t.current
    t.humidity = round(num(state.Humidity?.v), 0) ?? t.humidity
    t.setPoint = num(state.SetPoint?.v) ?? t.setPoint
    const raw = num(state.TstatMode?.v) ?? num(state.Mode?.v)
    if (raw !== undefined) t.mode = RAW_MODES[raw] ?? t.mode
    if (typeof state.Connected?.v === 'boolean') t.connected = state.Connected.v
    t.seen = Date.now()
  }

  private status(status: Status): void {
    const t = this.devices.get(status.deviceId)
    if (t === undefined) return
    t.current = round(num(status.temperature), 1) ?? t.current
    t.humidity = round(num(status.humidity), 0) ?? t.humidity
    t.setPoint = num(status.setPoint) ?? t.setPoint
    if (t.inFloor) t.floor = round(num(status.floorTemperature), 1) ?? t.floor
    this.heard(t, { setPoint: num(status.setPoint) })
  }

  private state(change: StateChange): void {
    const t = this.devices.get(change.deviceId)
    if (t === undefined) return
    if (change.mode !== undefined) t.mode = change.mode
    t.setPoint = num(change.setPoint) ?? t.setPoint
    this.heard(t, { setPoint: num(change.setPoint), mode: change.mode })
  }

  private setPoint(change: SetPointChange): void {
    const t = this.devices.get(change.deviceId)
    if (t === undefined) return
    t.setPoint = num(change.newSetPoint) ?? t.setPoint
    this.heard(t, { setPoint: num(change.newSetPoint) })
  }

  private heard(t: Thermostat, seen: Observation): void {
    t.connected = true
    t.seen = Date.now()
    if (this.failures >= FAILURES_BEFORE_UNAVAILABLE) this.failures = 0
    let confirmed = false
    for (const waiter of this.waiters) {
      if (waiter.device === t.id && waiter.check(seen)) {
        this.waiters.delete(waiter)
        waiter.resolve()
        confirmed = true
      }
    }
    if (confirmed) return
    void this.publish(undefined, t.id).catch((error) =>
      console.warn(`entry ${this.entry}: state not published (${errorName(error)})`),
    )
  }

  private states(t: Thermostat): [string, unknown, boolean][] {
    const online = !this.closed && t.connected && this.failures < FAILURES_BEFORE_UNAVAILABLE
    const mode = t.mode === 'off' || t.mode === 'heat' ? t.mode : undefined
    let thermostat: JsonObject | null = null
    if (online && mode !== undefined && t.current !== undefined && (mode === 'off' || t.setPoint !== undefined)) {
      thermostat = { current: t.current, mode, unit: UNIT }
      if (mode === 'heat') thermostat.heat_setpoint = t.setPoint as number
    }
    const result: [string, unknown, boolean][] = [
      [THERMOSTAT, thermostat, thermostat !== null],
      [HUMIDITY, online ? (t.humidity ?? null) : null, online && t.humidity !== undefined],
    ]
    if (t.inFloor) result.push([FLOOR, online ? (t.floor ?? null) : null, online && t.floor !== undefined])
    return result
  }

  async publish(request?: string, only?: string): Promise<void> {
    for (const t of this.devices.values()) {
      if (only !== undefined && t.id !== only) continue
      for (const [key, state, available] of this.states(t)) {
        if (this.closed) return
        await this.hub.publishState(this.entry, t.id, key, state, available, request)
      }
    }
  }

  async command(device: string, entity: string, name: string, data: JsonObject, request: string): Promise<void> {
    const t = this.devices.get(device)
    if (t === undefined || entity !== THERMOSTAT) throw new PluginError('Unknown entity', { reason: 'unsupported', code: 'unknown_entity' })
    let setPoint: number | undefined
    let mode: Mode | undefined
    if (name === 'set_setpoints') {
      if (data.cool !== undefined && data.cool !== null) {
        throw new PluginError('This thermostat only heats', { reason: 'unsupported', code: 'cool_not_supported' })
      }
      const heat = data.heat
      if (typeof heat !== 'number' || !Number.isFinite(heat)) {
        throw new PluginError('Heat setpoint required', { reason: 'unsupported', code: 'heat_required' })
      }
      if ((t.min !== undefined && heat < t.min) || (t.max !== undefined && heat > t.max)) {
        throw new PluginError(`Heat setpoint must be between ${t.min} and ${t.max}`, {
          reason: 'unsupported',
          code: 'setpoint_out_of_range',
          details: { min: t.min ?? null, max: t.max ?? null },
        })
      }
      setPoint = heat
    } else if (name === 'set_mode') {
      if (!(MODES as readonly Json[]).includes(data.mode ?? null)) {
        throw new PluginError('This thermostat supports only off and heat', {
          reason: 'unsupported',
          code: 'mode_not_supported',
          details: { supported: [...MODES] },
        })
      }
      mode = data.mode as Mode
    } else {
      throw new PluginError('Unknown command', { reason: 'unsupported', code: 'unknown_command' })
    }
    const received = Date.now()
    if (this.pendingCommands >= 64) throw new PluginError('Mysa is busy; try again', { reason: 'timeout', code: 'busy' })
    this.pendingCommands++
    const operation = this.commands.then(() => this.send(t, setPoint, mode, received)).finally(() => {
      this.pendingCommands--
    })
    this.commands = operation.then(
      () => undefined,
      () => undefined,
    )
    try {
      await deadline(operation, COMMAND_TIMEOUT_MS)
    } catch (error) {
      if (error instanceof PluginError) throw error
      console.warn(`entry ${this.entry}: command failed (${reason(error)})`)
      if (classify(error) === 'ratelimit') throw new PluginError(RATE_LIMITED + 'try again later', failure(error))
      if (classify(error) === 'signin') throw new PluginError(SIGN_IN_REFUSED, failure(error))
      throw new PluginError('Mysa did not accept the command', failure(error))
    }
    await this.publish(request, t.id)
  }

  private async send(t: Thermostat, setPoint: number | undefined, mode: Mode | undefined, received: number): Promise<void> {
    if (this.closed || Date.now() - received >= COMMAND_TIMEOUT_MS) throw new PluginError('Mysa is busy; try again', { reason: 'timeout', code: 'busy' })
    const matches = (seen: Observation) => (mode !== undefined ? seen.mode === mode : seen.setPoint === setPoint)
    let resolve!: () => void
    const confirmed = new Promise<boolean>((r) => (resolve = () => r(true)))
    const waiter: Waiter = { device: t.id, check: matches, resolve }
    this.waiters.add(waiter)
    let timer: NodeJS.Timeout | undefined
    try {
      await this.client.setDeviceState(t.id, setPoint, mode)
      const ok = await Promise.race([confirmed, new Promise<boolean>((r) => (timer = setTimeout(r, CONFIRM_MS, false)))])
      if (ok) return
      const state = (await this.client.getDeviceStates()).DeviceStatesObj?.[t.id]
      if (state === undefined) throw new PluginError('The thermostat did not apply the change', { reason: 'timeout', code: 'not_applied' })
      this.rest(t, state)
      const raw = num(state.TstatMode?.v) ?? num(state.Mode?.v)
      const seen = { setPoint: num(state.SetPoint?.v), mode: raw === undefined ? undefined : RAW_MODES[raw] }
      if (!matches(seen)) throw new PluginError('The thermostat did not apply the change', { reason: 'timeout', code: 'not_applied' })
    } finally {
      clearTimeout(timer)
      this.waiters.delete(waiter)
      if (Date.now() - received >= COMMAND_TIMEOUT_MS) void this.publish(undefined, t.id).catch(() => undefined)
    }
  }

  async close(): Promise<void> {
    this.closed = true
    this.cancelWatch?.()
    const emitter = this.connection.client.emitter
    emitter.off('statusChanged', this.onStatus)
    emitter.off('stateChanged', this.onState)
    emitter.off('setPointChanged', this.onSetPoint)
    for (const waiter of this.waiters) waiter.resolve()
    this.waiters.clear()
    await this.saving
    await this.connection.close()
  }
}

interface Pick {
  username: string
  refresh_token: string
  homes: Record<string, string>
}

function homeLabels(homes: Homes): Record<string, string> {
  const labels: Record<string, string> = {}
  for (const home of homes.Homes ?? []) {
    if (typeof home.Id !== 'string' || !home.Id) continue
    const base = label(home.Name, 'Home')
    let name = base
    for (let n = 2; name in labels; n++) name = `${base} (${n})`
    labels[name] = home.Id
  }
  return labels
}

function done(username: string, token: string, title: string, home: string): SetupResult {
  return { type: 'done', title, data: { username, refresh_token: token, home } }
}

export class MysaPlugin implements Plugin {
  readonly manifest = MANIFEST
  hub!: Hub
  readonly accounts = new Map<string, Account>()
  private readonly locks = new Map<string, Promise<void>>()
  private readonly cloud: Cloud

  constructor(cloud: Cloud = mysaCloud) {
    this.cloud = cloud
  }

  async setup(data: JsonObject, context: Json): Promise<SetupResult> {
    if (context !== null && typeof context === 'object' && !Array.isArray(context)) return this.pickHome(data, context)
    const email = typeof data.email === 'string' ? data.email.trim() : ''
    const password = typeof data.password === 'string' ? data.password : ''
    if (!email || !password) throw new PluginError('Email and password are required')
    let token: string | undefined
    let homes: Homes
    let connection: Connection | undefined
    try {
      const session = await this.cloud.signIn(email, password)
      connection = this.cloud.open(email, session)
      homes = await deadline(connection.client.getHomes(), SETUP_TIMEOUT_MS)
      token = connection.refreshToken
    } catch (error) {
      if (error instanceof ChallengeError) {
        throw new PluginError('Mysa asked for a sign-in step Casona does not support', {
          reason: 'unsupported',
          code: 'challenge',
          details: { username: email },
        })
      }
      const trouble = classify(error)
      console.info(`setup: sign-in failed (${reason(error)})`)
      const why = failure(error)
      const details = { ...why.details, username: email }
      if (trouble === 'signin') throw new PluginError('Sign-in refused: wrong email or password', { ...why, details })
      if (trouble === 'ratelimit') throw new PluginError(RATE_LIMITED + 'try again later', { ...why, details })
      throw new PluginError(CANNOT_REACH, { ...why, details })
    } finally {
      await connection?.close()
    }
    if (token === undefined) throw new PluginError('Mysa returned no session')
    const labels = homeLabels(homes)
    const names = Object.keys(labels)
    if (names.length === 0) throw new PluginError('This Mysa account has no homes')
    if (names.length === 1) return done(email, token, names[0]!, labels[names[0]!]!)
    const pick: Pick = { username: email, refresh_token: token, homes: labels }
    return {
      type: 'form',
      schema: {
        type: 'object',
        properties: { home: { type: 'string', title: 'Home', enum: names } },
        required: ['home'],
      },
      context: { ...pick },
    }
  }

  private pickHome(data: JsonObject, context: JsonObject): SetupResult {
    const homes = context.homes
    const choice = data.home
    if (
      typeof homes !== 'object' ||
      homes === null ||
      Array.isArray(homes) ||
      typeof choice !== 'string' ||
      typeof homes[choice] !== 'string' ||
      typeof context.username !== 'string' ||
      typeof context.refresh_token !== 'string'
    ) {
      throw new PluginError('Pick one of the listed homes')
    }
    return done(context.username, context.refresh_token, choice, homes[choice] as string)
  }

  private async locked<T>(entry: string, work: () => Promise<T>): Promise<T> {
    const previous = this.locks.get(entry) ?? Promise.resolve()
    const run = previous.then(work)
    const tail = run.then(
      () => undefined,
      () => undefined,
    )
    this.locks.set(entry, tail)
    try {
      return await run
    } finally {
      if (this.locks.get(entry) === tail) this.locks.delete(entry)
    }
  }

  async start(entry: string, raw: JsonObject, request: string): Promise<void> {
    const data = entryData(raw)
    if (data === undefined) throw new PluginError('Entry data is incomplete; set the connection up again')
    await this.locked(entry, async () => {
      let account = this.accounts.get(entry)
      if (account !== undefined && !same(account.data, data)) {
        this.accounts.delete(entry)
        await account.close()
        account = undefined
      }
      if (account === undefined) {
        const fresh = new Account(this.hub, entry, data, this.cloud)
        try {
          await deadline(fresh.load(), START_TIMEOUT_MS)
        } catch (error) {
          void fresh.persistToken()
          await fresh.close()
          console.warn(`entry ${entry}: start failed (${reason(error)})`)
          const [, message, why] = problem(error, 'retrying later')
          throw new PluginError(message, why)
        }
        this.accounts.set(entry, fresh)
        account = fresh
        await account.logSkipped()
      }
      await account.announce(request)
      account.begin()
    })
  }

  async stop(entry: string): Promise<void> {
    await this.locked(entry, async () => {
      const account = this.accounts.get(entry)
      this.accounts.delete(entry)
      await account?.close()
    })
  }

  async command(entry: string, device: string, entity: string, name: string, data: JsonObject, request: string): Promise<void> {
    const account = this.accounts.get(entry)
    if (account === undefined) throw new PluginError('Entry not started')
    await account.command(device, entity, name, data, request)
  }

  async close(): Promise<void> {
    await Promise.all([...this.accounts.values()].map((a) => a.close()))
    this.accounts.clear()
  }
}
