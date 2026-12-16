import { randomUUID } from 'node:crypto'

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json }
export type JsonObject = { [key: string]: Json }

export interface Entity {
  key: string
  kind: string
  name: string
  unit?: string
  modes?: string[]
  sources?: string[]
  risky?: boolean
}

export interface Device {
  key: string
  name: string
  entities: Entity[]
  model?: string
  manufacturer?: string
  secrets?: JsonObject
}

export type SetupResult =
  | { type: 'form'; schema: JsonObject; context?: Json }
  | { type: 'redirect'; url: string; context?: Json }
  | { type: 'done'; title: string; data: JsonObject }

export type LogLevel = 'info' | 'warning' | 'error'

export type Reason =
  | 'normal_stop'
  | 'crash'
  | 'connection_lost'
  | 'wrong_credentials'
  | 'rate_limited'
  | 'unsupported'
  | 'timeout'
  | 'other'

export interface Failure {
  reason?: Reason
  code?: string
  details?: JsonObject
}

export class PluginError extends Error {
  readonly failure: Failure

  constructor(message: string, failure: Failure = {}) {
    super(message)
    this.failure = failure
  }
}

export class PublishError extends Error {}

export interface PublishOptions {
  retain?: boolean
  responseTopic?: string
  correlation?: Buffer
  expiry?: number
}

export type Publish = (topic: string, payload: Buffer, options?: PublishOptions) => Promise<void>

export interface Plugin {
  readonly manifest: JsonObject
  setup?(data: JsonObject, context: Json, callback: string): Promise<SetupResult>
  start(entry: string, data: JsonObject, request: string): Promise<void>
  stop(entry: string): Promise<void>
  command?(entry: string, device: string, entity: string, name: string, data: JsonObject, request: string): Promise<void>
}

type Reply = { type: string; [key: string]: unknown }

const REQUESTS = ['setup', 'start', 'stop', 'command'] as const
type RequestKind = (typeof REQUESTS)[number]
const REQUEST_ID = /^[A-Za-z0-9_-]{1,64}$/
const LOG_LEVELS: readonly string[] = ['info', 'warning', 'error']
const LOG_LENGTH = 256
const SECRET_KEYS = [
  'password',
  'passwd',
  'pwd',
  'token',
  'secret',
  'key',
  'authorization',
  'cookie',
  'refresh',
  'credential',
  'rtsp',
  'session',
]
const MAX_LIFETIME_MS = 3_600_000
export const CACHE_SIZE = 1024

export const nowMs = (): number => Date.now()

export function encode(message: unknown): Buffer {
  return Buffer.from(JSON.stringify(message))
}

function finite(value: unknown): unknown {
  return typeof value === 'number' && !Number.isFinite(value) ? null : value
}

function isObject(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function withoutUndefined<T extends object>(value: T): T {
  return Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as T
}

function cleanLog(message: string): string {
  return Array.from(message.replace(/\p{Cc}/gu, ' ')).slice(0, LOG_LENGTH).join('')
}

interface Pending {
  resolve: (reply: Reply) => void
}

export interface HubOptions {
  requestTimeoutMs?: number
  updateDeadlineMs?: number
  warn?: (message: string) => void
}

export class Hub {
  readonly pluginId: string
  readonly plugin: Plugin
  readonly requestTimeoutMs: number
  readonly updateDeadlineMs: number
  private readonly publishRaw: Publish
  private readonly prefix: string
  private readonly warn: (message: string) => void
  private readonly replies = new Map<string, { expires: number; reply: Promise<Reply> }>()
  private readonly pending = new Map<string, Pending>()

  constructor(pluginId: string, plugin: Plugin, publish: Publish, options: HubOptions = {}) {
    this.pluginId = pluginId
    this.plugin = plugin
    this.publishRaw = publish
    this.prefix = `hub/plugins/${pluginId}/`
    this.requestTimeoutMs = options.requestTimeoutMs ?? 10_000
    this.updateDeadlineMs = options.updateDeadlineMs ?? 600_000
    this.warn = options.warn ?? ((message) => console.warn(message))
  }

  get subscriptions(): string[] {
    return [...REQUESTS, 'reply/#'].map((name) => this.prefix + name)
  }

  get statusTopic(): string {
    return this.prefix + 'status'
  }

  async announce(): Promise<void> {
    await this.publishRaw(this.prefix + 'manifest', encode(this.plugin.manifest), { retain: true })
    await this.publishRaw(this.statusTopic, Buffer.from('online'), { retain: true })
  }

  async dispatch(topic: string, payload: Buffer, responseTopic?: string, correlation?: Buffer): Promise<void> {
    if (!topic.startsWith(this.prefix)) return
    const suffix = topic.slice(this.prefix.length)
    if (suffix.startsWith('reply/')) {
      this.onReply(suffix.slice('reply/'.length), payload)
      return
    }
    if (!(REQUESTS as readonly string[]).includes(suffix)) return
    const kind = suffix as RequestKind
    let request: JsonObject
    let id: string
    let expires: number
    try {
      const parsed: unknown = JSON.parse(payload.toString('utf8'))
      if (!isObject(parsed) || typeof parsed.id !== 'string' || typeof parsed.expires !== 'number') throw new Error()
      if (!REQUEST_ID.test(parsed.id)) throw new Error()
      request = parsed
      id = parsed.id
      expires = parsed.expires
    } catch {
      this.warn(`dropping malformed ${kind} request`)
      return
    }
    const now = nowMs()
    if (expires <= now) return
    if (!Number.isSafeInteger(expires) || expires > now + MAX_LIFETIME_MS) {
      this.warn(`dropping ${kind} request with an invalid expiry`)
      return
    }
    const reply = await this.reply(kind, request, id, expires)
    try {
      await this.publishRaw(responseTopic ?? `${this.prefix}reply/${id}`, encode(reply), {
        correlation: correlation ?? Buffer.from(id),
      })
    } catch (error) {
      this.warn(`reply to ${kind} request ${id} not sent: ${errorName(error)}`)
    }
  }

  async publishDevices(entry: string, devices: Device[], request?: string): Promise<void> {
    const list = devices.map((d) => withoutUndefined({ ...d, entities: d.entities.map((e) => withoutUndefined(e)) }))
    await this.publish('devices', withoutUndefined({ entry, devices: list, request }))
  }

  async publishState(
    entry: string,
    device: string,
    entity: string,
    state: unknown,
    available: boolean,
    request?: string,
  ): Promise<void> {
    await this.publish('state', withoutUndefined({ entry, device, entity, state: finite(state), available, request }))
  }

  async fire(entry: string, name: string, data: JsonObject, device?: string, entity?: string): Promise<void> {
    await this.publish('event', withoutUndefined({ entry, device, entity, name, data }))
  }

  async log(level: LogLevel, message: string, entry?: string, failure: Failure & { device?: string } = {}): Promise<void> {
    if (!LOG_LEVELS.includes(level)) throw new Error(`unknown log level ${String(level)}`)
    await this.publish(
      'log',
      withoutUndefined({ level, entry, device: failure.device, message: cleanLog(message), ...safeFailure(failure) }),
    )
  }

  async updateEntry(entry: string, data: JsonObject): Promise<void> {
    const id = randomUUID().replaceAll('-', '')
    const deadline = nowMs() + this.updateDeadlineMs
    let resolve!: (reply: Reply) => void
    const answered = new Promise<Reply>((r) => (resolve = r))
    this.pending.set(id, { resolve })
    try {
      let remaining: number
      while ((remaining = deadline - nowMs()) > 0) {
        const expires = nowMs() + Math.min(this.requestTimeoutMs, remaining)
        try {
          await this.publishRaw(this.prefix + 'entry/update', encode({ id, expires, entry, data }), {
            responseTopic: `${this.prefix}reply/${id}`,
            correlation: Buffer.from(id),
            expiry: Math.ceil((expires - nowMs()) / 1000),
          })
        } catch (error) {
          this.warn(`entry/update ${id} not sent: ${errorName(error)}`)
        }
        let timer: NodeJS.Timeout | undefined
        const timeout = new Promise<undefined>((r) => (timer = setTimeout(() => r(undefined), Math.max(expires - nowMs(), 0))))
        const reply = await Promise.race([answered, timeout])
        clearTimeout(timer)
        if (reply === undefined) {
          this.warn(`entry/update ${id} got no reply, retrying`)
          continue
        }
        if (reply.type === 'ok') return
        throw new PluginError(typeof reply.message === 'string' ? reply.message : 'Entry update failed')
      }
      throw new PluginError('Entry update timed out')
    } finally {
      this.pending.delete(id)
    }
  }

  private async publish(name: string, message: unknown): Promise<void> {
    await this.publishRaw(this.prefix + name, encode(message))
  }

  private onReply(id: string, payload: Buffer): void {
    const pending = this.pending.get(id)
    if (pending === undefined) return
    let reply: unknown
    try {
      reply = JSON.parse(payload.toString('utf8'))
    } catch {
      this.warn(`dropping malformed reply to ${id}`)
      return
    }
    if (isObject(reply) && typeof reply.type === 'string') pending.resolve(reply as Reply)
  }

  private async reply(kind: RequestKind, request: JsonObject, id: string, expires: number): Promise<Reply> {
    const now = nowMs()
    for (const [key, value] of this.replies) {
      if (value.expires <= now) this.replies.delete(key)
    }
    const cached = this.replies.get(id)
    if (cached !== undefined) return cached.reply
    if (this.replies.size >= CACHE_SIZE) {
      this.warn(`reply cache full, rejecting ${kind} request ${id}`)
      return { type: 'error', message: 'Busy' }
    }
    const reply = this.handle(kind, request, id)
    this.replies.set(id, { expires, reply })
    return reply
  }

  private async handle(kind: RequestKind, request: JsonObject, id: string): Promise<Reply> {
    const data = isObject(request.data) ? request.data : {}
    try {
      switch (kind) {
        case 'setup': {
          if (this.plugin.setup === undefined) throw new PluginError('Setup is not supported')
          const callback = typeof request.callback === 'string' ? request.callback : ''
          return await this.plugin.setup(data, request.context ?? null, callback)
        }
        case 'start':
          await this.plugin.start(str(request.entry), data, id)
          break
        case 'stop':
          await this.plugin.stop(str(request.entry))
          break
        case 'command':
          if (this.plugin.command === undefined) throw new PluginError('Unknown command')
          await this.plugin.command(
            str(request.entry),
            str(request.device),
            str(request.entity),
            str(request.name),
            data,
            id,
          )
          break
      }
      return { type: 'ok' }
    } catch (error) {
      if (error instanceof PluginError) return { type: 'error', message: error.message, ...safeFailure(error.failure) }
      if (error instanceof PublishError) {
        this.warn(`${kind} request ${id} failed to publish: ${error.message}`)
        return { type: 'error', message: 'Publish failed' }
      }
      this.warn(`${kind} request failed: ${errorName(error)}`)
      return { type: 'error', message: 'Internal error' }
    }
  }
}

export function safeDetails(value: Json): Json {
  if (Array.isArray(value)) return value.map(safeDetails)
  if (isObject(value)) {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([k]) => !SECRET_KEYS.some((s) => k.toLowerCase().includes(s)))
        .map(([k, v]) => [k, safeDetails(v)]),
    )
  }
  return value
}

function safeFailure(failure: Failure): Failure {
  const details = failure.details === undefined ? undefined : (safeDetails(failure.details) as JsonObject)
  return withoutUndefined({
    reason: failure.reason,
    code: failure.code,
    details: details !== undefined && Object.keys(details).length > 0 ? details : undefined,
  }) as Failure
}

function str(value: Json | undefined): string {
  if (typeof value !== 'string') throw new PluginError('Malformed request')
  return value
}

export function errorName(error: unknown): string {
  return error instanceof Error ? error.constructor.name : typeof error
}

export class Problem {
  private message: string | undefined
  private readonly hub: Hub
  private readonly entry: string

  constructor(hub: Hub, entry: string) {
    this.hub = hub
    this.entry = entry
  }

  async report(level: LogLevel, message: string, failure: Failure = {}): Promise<void> {
    if (message !== this.message && (await this.send(level, message, failure))) this.message = message
  }

  async clear(message = 'Connected again'): Promise<void> {
    if (this.message !== undefined && (await this.send('info', message))) this.message = undefined
  }

  private async send(level: LogLevel, message: string, failure: Failure = {}): Promise<boolean> {
    try {
      await this.hub.log(level, message, this.entry, failure)
      return true
    } catch {
      return false
    }
  }
}
