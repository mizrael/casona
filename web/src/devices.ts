import type { Device, Entity, Kind, Schemas } from './api/client'
import { t, type Key } from './i18n'
import type { IconName } from './icons'
import { entityIcon } from './kinds'

export const DISPLAY_TYPES: Record<Schemas['DisplayType'], Key> = { lamp: 'device.lamp', plug: 'device.plug' }
export const DEVICE_ICONS: Record<Schemas['DeviceIcon'], Key> = {
  bulb: 'device.bulb',
  plug: 'device.plug',
  moon: 'device.moon',
  sun: 'device.sun',
  desk: 'device.desk',
  star: 'device.star',
  leaf: 'device.leaf',
}

const KIND_LABELS: Record<Kind, Key> = {
  sensor: 'device.sensor',
  binary: 'device.binary',
  switch: 'automation.switch',
  dimmer: 'device.dimmer',
  thermostat: 'thermostat.title',
  camera: 'widgets.camera',
  button: 'automation.button',
  media_player: 'device.player',
}

type Appearance = Partial<Pick<Device, 'display_type' | 'icon' | 'plugin' | 'model'>>

export function deviceType(device: Appearance, first?: Entity): Key | undefined {
  if (device.display_type) return DISPLAY_TYPES[device.display_type]
  if (device.plugin === 'tapo') {
    const model = device.model?.split('(')[0].trim().toUpperCase().replace(/^TAPO /, '')
    if (model === 'H100' || model === 'H200') return 'device.hub'
    if (model === 'D230' || model === 'D230S1') return 'device.doorbell'
  }
  return first && KIND_LABELS[first.kind]
}

export function displayType(device: Appearance, first?: Entity): string {
  const label = deviceType(device, first)
  return label ? t(label) : ''
}

export function deviceIcon(device: Appearance, first?: Entity): IconName {
  if (device.icon) return device.icon
  if (device.display_type) return device.display_type === 'lamp' ? 'bulb' : 'plug'
  const type = deviceType(device, first)
  if (type === 'device.hub') return 'router'
  if (type === 'device.doorbell') return 'bell'
  return first ? entityIcon(first) : 'cpu'
}

export function deviceDraft(device: Device) {
  return {
    name: device.name,
    room: device.room ?? null,
    display_type: device.display_type ?? null,
    icon: device.icon ?? null,
  }
}

export function devicePatch(initial: Device, draft: ReturnType<typeof deviceDraft>): Schemas['DevicePatch'] {
  const name = draft.name.trim()
  return {
    ...(name !== initial.name.trim() ? { name } : {}),
    ...(draft.room !== (initial.room ?? null) ? { room: draft.room } : {}),
    ...(draft.display_type !== (initial.display_type ?? null) ? { display_type: draft.display_type } : {}),
    ...(draft.icon !== (initial.icon ?? null) ? { icon: draft.icon } : {}),
  }
}
