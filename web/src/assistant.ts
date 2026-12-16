import { computed, ref } from 'vue'
import { api, type Schemas } from './api/client'
import { inLanguage, type Key, type Lang } from './i18n'
import { entityIcon } from './kinds'
import { layout } from './layout'
import { live } from './live'
import { roomOf } from './rooms'

type Reply = Schemas['VoiceReply']

export function describeAction(action: Schemas['VoiceAction'], lang?: Lang | null) {
  const entity = live.entities.get(action.entity)
  const device = entity && live.devices.get(entity.device)
  const room = roomOf(layout.rooms, device)
  const data = action.data as Record<string, unknown>
  const label = (key: Key) => inLanguage(key, lang)
  function command() {
    switch (action.command) {
      case 'turn_on': return label('common.on')
      case 'turn_off': return label('common.off')
      case 'play': return [label('radio.play'), data.source].filter(Boolean).join(' · ')
      case 'stop': return label('radio.stop')
      case 'press': return label('voice.press')
      case 'set_volume': return `${label('radio.volume')} ${data.volume}%`
      case 'set_brightness': return `${label('dimmer.brightness')} ${data.brightness}%`
      case 'set_setpoints': return data.cool != null ? `${label('thermostat.coolTo')} ${data.cool}°` : `${label('thermostat.heatTo')} ${data.heat}°`
      default: return `${action.command} ${JSON.stringify(data)}`
    }
  }
  return {
    icon: entity ? entityIcon(entity) : 'dots' as const,
    name: device?.name ?? entity?.name ?? action.entity,
    detail: [entity?.name !== device?.name && entity?.name, room?.name].filter(Boolean).join(' · '),
    command: command(),
  }
}

async function discard(id: string) {
  const cancelled = await api.DELETE('/assistant/confirmations/{id}', { params: { path: { id } } })
    .then(({ response }) => response.ok || response.status === 404, () => false)
  if (!cancelled) console.warn('Voice cancellation unavailable; awaiting expiry')
}

function send(input: string | Blob) {
  return typeof input === 'string'
    ? api.POST('/assistant/utterances', { body: { text: input } })
    : api.POST('/assistant/utterances', {
        headers: { 'Content-Type': 'audio/wav' },
        redirect: 'error',
        mode: 'same-origin',
        body: [],
        bodySerializer: () => input,
      })
}

export function useAssistant() {
  const online = ref(false)
  const busy = ref<Key>()
  const reply = ref<Reply>()
  const error = ref<Key>()
  const remaining = ref(0)
  const pending = computed(() => remaining.value > 0 ? reply.value?.id : null)
  let timer: ReturnType<typeof setInterval> | undefined
  let deadline = 0
  let dismissed = false

  async function refresh() {
    online.value = await api.GET('/assistant/status').then(({ data }) => !!data?.online, () => false)
  }

  function reset() {
    dismissed = true
    if (pending.value) void discard(pending.value)
    clearInterval(timer)
    remaining.value = 0
    reply.value = undefined
    error.value = undefined
  }

  function countdown() {
    remaining.value = Math.max(0, Math.ceil((deadline - performance.now()) / 1000))
    if (!remaining.value) {
      clearInterval(timer)
      error.value = 'voice.expired'
    }
  }

  async function submit(input?: string | Blob) {
    if (busy.value) return
    const id = pending.value
    if (input === undefined) {
      if (!id) return
      countdown()
      if (!remaining.value) return
      clearInterval(timer)
      remaining.value = 0
    } else {
      if (id) return
      reset()
      if (typeof input === 'string') {
        input = input.trim()
        if (!input) return
        if (new TextEncoder().encode(input).length > 1024) {
          error.value = 'voice.tooLong'
          return
        }
      }
    }
    dismissed = false
    busy.value = input instanceof Blob ? 'voice.transcribing' : 'common.working'
    try {
      const { data, response } = input !== undefined
        ? await send(input)
        : await api.POST('/assistant/confirmations/{id}', { params: { path: { id: id! } } })
      if (dismissed) {
        if (data?.outcome === 'confirm' && data.id) void discard(data.id)
        return
      }
      if (!data) {
        if (response.status === 404 && id) error.value = 'voice.expired'
        else if (response.status === 429) error.value = 'logs.rateLimited'
        else if (response.status === 503) {
          online.value = false
          error.value = 'voice.offline'
        } else error.value = response.status === 400 || response.status === 403 ? 'voice.error' : 'voice.unknown'
        return
      }
      reply.value = data
      if (data.outcome === 'confirm' && data.id && data.actions.length) {
        deadline = performance.now() + (data.expires_in ?? 0) * 1000
        timer = setInterval(countdown, 250)
        countdown()
      } else if (data.outcome === 'unrecognized') error.value = 'voice.unrecognized'
      else if (data.outcome === 'unknown') error.value = 'voice.unknown'
      else if (data.outcome !== 'ok' || !data.actions.length) error.value = 'voice.error'
    } catch {
      if (!dismissed) error.value = 'voice.unknown'
    } finally {
      busy.value = undefined
    }
  }

  return { online, busy, reply, error, pending, remaining, refresh, submit, reset }
}
