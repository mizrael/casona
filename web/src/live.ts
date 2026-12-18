import { reactive } from 'vue'
import { api, type Device, type Entity, type Event } from './api/client'

export type ServerMessage =
  | { type: 'snapshot'; revision: number; devices: Device[]; entities: Entity[] }
  | { type: 'event'; revision: number; event: Event }
  | { type: 'gap' }
  | { type: 'found'; count: number; revision: number }
  | { type: 'logs'; revision: number }
  | { type: 'notifications'; count: number; revision: number }
  | { type: 'layout'; revision: number }
  | { type: 'error'; message: string }

export interface LiveState {
  floor: number
  ready: boolean
  connected: boolean
  lost: boolean
  devices: Map<string, Device>
  entities: Map<string, Entity>
  found: number
  foundRevision: number
  logsRevision: number
  notices: number
  noticesRevision: number
  layoutRevision: number
  event: Event | null
}

export function emptyState(): LiveState {
  return { floor: 0, ready: false, connected: false, lost: false, devices: new Map(), entities: new Map(), found: 0, foundRevision: 0, logsRevision: 0, notices: 0, noticesRevision: 0, layoutRevision: 0, event: null }
}

interface Change<T> {
  old: T | null
  new: T | null
}

export function applyMessage(state: LiveState, message: ServerMessage): void {
  switch (message.type) {
    case 'snapshot':
      state.floor = message.revision
      state.devices = new Map(message.devices.map((d) => [d.id, d]))
      state.entities = new Map(message.entities.map((e) => [e.id, e]))
      state.ready = true
      return
    case 'gap':
      state.ready = false
      return
    case 'found':
      state.found = message.count
      state.foundRevision = message.revision
      return
    case 'logs':
      state.logsRevision = message.revision
      return
    case 'notifications':
      state.notices = message.count
      state.noticesRevision = message.revision
      return
    case 'layout':
      state.layoutRevision = message.revision
      return
    case 'event': {
      if (message.revision <= state.floor) return
      const { type, data } = message.event
      if (type === 'state.changed') {
        const change = data as unknown as Change<Entity> & { entity: string }
        if (change.new) state.entities.set(change.entity, change.new)
        else state.entities.delete(change.entity)
      } else if (type === 'device.changed') {
        const change = data as unknown as Change<Device> & { device: string }
        if (change.new) state.devices.set(change.device, change.new)
        else state.devices.delete(change.device)
      } else {
        state.event = message.event
      }
      return
    }
  }
}

export const live = reactive(emptyState())

let socket: WebSocket | null = null
let retry: ReturnType<typeof setTimeout> | undefined
let delay = 1000
let wanted = false

export function connect(): void {
  wanted = true
  if (socket) return
  const scheme = location.protocol === 'https:' ? 'wss' : 'ws'
  const ws = new WebSocket(`${scheme}://${location.host}/api/v1/ws`)
  socket = ws
  ws.onopen = () => {
    live.connected = true
    live.lost = false
    delay = 1000
  }
  ws.onmessage = (e) => {
    if (typeof e.data === 'string') applyMessage(live, JSON.parse(e.data) as ServerMessage)
  }
  ws.onclose = () => {
    socket = null
    live.connected = false
    live.lost = true
    live.ready = false
    reconnect()
  }
}

function reconnect(): void {
  if (!wanted) return
  const wait = delay * (0.5 + Math.random() / 2)
  delay = Math.min(delay * 2, 30000)
  retry = setTimeout(async () => {
    try {
      const { response } = await api.GET('/auth/me')
      if (response.ok) connect()
      else if (response.status !== 401) reconnect()
    } catch {
      reconnect()
    }
  }, wait)
}

export function disconnect(): void {
  wanted = false
  clearTimeout(retry)
  socket?.close()
  socket = null
  Object.assign(live, emptyState())
}
