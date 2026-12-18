import { randomUUID } from 'node:crypto'
import { isDeepStrictEqual } from 'node:util'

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
  parent?: string
  secrets?: JsonObject
}

export type SetupResult =
  | { type: 'form'; schema: JsonObject; context?: Json }
  | { type: 'redirect'; url: string; context?: Json }
  | { type: 'done'; title: string; data: JsonObject }

export type LogLevel = 'info' | 'warning' | 'error'

export type Audience = 'admin' | 'all'

export type Title = string | { en: string; it?: string }

export interface NotifyOptions {
  level?: LogLevel
  audience?: Audience
  entry?: string
  device?: string
}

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
const TITLE_LENGTH = 100
const MAX_NOTICES = 64
const NOTICE_KEY = /^[A-Za-z0-9_.-]{1,64}$/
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
const MAX_PUBLICATIONS = 256
const MAX_QUEUED_BYTES = 4 * 1024 * 1024
const MAX_STATES = 4096
const MAX_HANDLERS = 64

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

function cleanTitle(text: string): string {
  const cleaned = text.replace(/[\p{Cc}\p{Cf}]/gu, ' ').split(/\s+/).filter(Boolean).join(' ')
  if (!cleaned) throw new Error('empty notification title')
  return Array.from(cleaned).slice(0, TITLE_LENGTH).join('')
}

interface Pending {
  resolve: (reply: Reply) => void
}

class Publications {
  tail = Promise.resolve()
  readonly sent = new Map<string, unknown>()
  ready?: PromiseWithResolvers<void>
  start?: string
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
  private readonly entries = new Map<string, Publications>()
  private queued = 0
  private queuedBytes = 0
  private suppressed = 0
  private handlers = 0
  private peak = 0
  private sentBytes = 0
  private commandMs = 0
  private readonly notices = new Map<string, string>()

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
    return [...REQUESTS, 'reply/+'].map((name) => this.prefix + name)
  }

  get statusTopic(): string {
    return this.prefix + 'status'
  }

  async announce(): Promise<void> {
    for (const stream of this.entries.values()) stream.ready?.resolve()
    this.entries.clear()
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
    const started = performance.now()
    const reply = await this.reply(kind, request, id, expires)
    if (kind === 'command') this.commandMs = Math.round(performance.now() - started)
    let sent = false
    try {
      await this.publishRaw(responseTopic ?? `${this.prefix}reply/${id}`, encode(reply), {
        correlation: correlation ?? Buffer.from(id),
      })
      sent = true
    } catch (error) {
      this.warn(`reply to ${kind} request ${id} not sent: ${errorName(error)}`)
    } finally {
      if (kind === 'start' && typeof request.entry === 'string') {
        const stream = this.entries.get(request.entry)
        if (stream?.start === id) {
          if (!sent || reply.type !== 'ok') this.entries.delete(request.entry)
          stream.start = undefined
          stream.ready?.resolve()
        }
      }
    }
  }

  async publishDevices(entry: string, devices: Device[], request?: string): Promise<void> {
    const list = devices.map((d) => withoutUndefined({ ...d, entities: d.entities.map((e) => withoutUndefined(e)) }))
    await this.send(entry, 'devices', encode({ entry, devices: list, request }), undefined, request)
  }

  async publishState(
    entry: string,
    device: string,
    entity: string,
    state: unknown,
    available: boolean,
    request?: string,
  ): Promise<void> {
    const payload = encode({ entry, device, entity, state: finite(state), available, request })
    await this.send(entry, 'state', payload, JSON.stringify([device, entity]), request)
  }

  async fire(entry: string, name: string, data: JsonObject, device?: string, entity?: string): Promise<void> {
    await this.send(entry, 'event', encode({ entry, device, entity, name, data }))
  }

  private async send(entry: string, topic: string, payload: Buffer, key?: string, request?: string): Promise<void> {
    if (this.queued >= MAX_PUBLICATIONS || this.queuedBytes + payload.length > MAX_QUEUED_BYTES) {
      throw new PublishError('Publication queue full')
    }
    const stream = this.entries.get(entry) ?? new Publications()
    this.entries.set(entry, stream)
    this.queued++
    this.peak = Math.max(this.peak, this.queued)
    this.queuedBytes += payload.length
    if (stream.start !== undefined) {
      if (request === stream.start) stream.ready ??= Promise.withResolvers<void>()
      else if (stream.ready) await stream.ready.promise
    }
    const next = stream.tail.then(async () => {
      if (this.entries.get(entry) !== stream) throw new PublishError('Entry restarted')
      if (topic === 'devices') stream.sent.clear()
      let value: unknown
      if (key !== undefined) {
        const { state, available } = JSON.parse(payload.toString('utf8'))
        value = [state, available]
        if (request === undefined && isDeepStrictEqual(stream.sent.get(key), value)) {
          this.suppressed++
          return
        }
        stream.sent.delete(key)
      }
      await this.publishRaw(this.prefix + topic, payload)
      this.sentBytes += payload.length
      if (key !== undefined && stream.sent.size < MAX_STATES) stream.sent.set(key, value)
    })
    stream.tail = next.catch(() => undefined)
    try {
      await next
    } finally {
      this.queued--
      this.queuedBytes -= payload.length
    }
  }

  takeCounters() {
    const counters = { sent_bytes: this.sentBytes, suppressed: this.suppressed, peak: this.peak }
    if (this.peak) console.info(`plugin=${this.pluginId} suppressed=${this.suppressed} bytes=${this.sentBytes} peak=${this.peak} last_command_ms=${this.commandMs}`)
    this.suppressed = this.sentBytes = 0
    this.peak = this.queued
    return counters
  }

  async log(level: LogLevel, message: string, entry?: string, failure: Failure & { device?: string } = {}): Promise<void> {
    if (!LOG_LEVELS.includes(level)) throw new Error(`unknown log level ${String(level)}`)
    await this.publish(
      'log',
      withoutUndefined({ level, entry, device: failure.device, message: cleanLog(message), ...safeFailure(failure) }),
    )
  }

  async notify(key: string, title: Title, options: NotifyOptions = {}): Promise<void> {
    const { level = 'warning', audience = 'admin', entry, device } = options
    if (!NOTICE_KEY.test(key)) throw new Error(`invalid notification key ${key}`)
    if (!LOG_LEVELS.includes(level) || !['admin', 'all'].includes(audience)) throw new Error('unknown notification level or audience')
    if (device !== undefined && entry === undefined) throw new Error('a device needs its entry')
    const texts = typeof title === 'string' ? { en: title } : title
    if (typeof texts.en !== 'string' || Object.keys(texts).some((k) => k !== 'en' && k !== 'it')) throw new Error('title needs en and may add it')
    const cleaned = Object.fromEntries(Object.entries(texts).map(([lang, text]) => [lang, cleanTitle(String(text))]))
    const payload = JSON.stringify(withoutUndefined({ key, level, title: cleaned, audience, entry, device }))
    if (this.notices.get(key) === payload) return
    if ((await this.sendNotice(key, payload)) && (this.notices.has(key) || this.notices.size < MAX_NOTICES)) this.notices.set(key, payload)
  }

  async notifyClear(key: string): Promise<void> {
    if (this.notices.has(key) && (await this.sendNotice(key, JSON.stringify({ key, clear: true })))) this.notices.delete(key)
  }

  private async sendNotice(key: string, payload: string): Promise<boolean> {
    try {
      await this.publishRaw(this.prefix + 'notify', Buffer.from(payload))
      return true
    } catch (error) {
      this.warn(`notification ${key} not sent (${errorName(error)})`)
      return false
    }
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
    if (this.replies.size >= CACHE_SIZE || this.handlers >= MAX_HANDLERS) {
      this.warn(`busy, rejecting ${kind} request`)
      return { type: 'error', message: 'Busy' }
    }
    this.handlers++
    const reply = this.handle(kind, request, id).finally(() => {
      this.handlers--
    })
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
        case 'start': {
          const entry = str(request.entry)
          this.entries.get(entry)?.ready?.resolve()
          const stream = new Publications()
          stream.start = id
          this.entries.set(entry, stream)
          await this.plugin.start(entry, data, id)
          break
        }
        case 'stop':
          await this.plugin.stop(str(request.entry))
          this.entries.get(str(request.entry))?.ready?.resolve()
          this.entries.delete(str(request.entry))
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
