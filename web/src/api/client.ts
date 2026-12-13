import createClient, { type Middleware } from 'openapi-fetch'
import type { components, paths } from './schema'
import { t } from '../i18n'

export type Schemas = components['schemas']
export type Device = Schemas['Device']
export type Entity = Schemas['Entity']
export type Kind = Schemas['Kind']
export type Event = Schemas['Event']
export type User = Schemas['User']
export type Token = Schemas['Token']
export type AutomationBody = Schemas['AutomationBody']
export type StoredAutomation = Schemas['StoredAutomation']
export type PluginInfo = Schemas['PluginInfo']
export type Entry = Schemas['Entry']
export type EntryInfo = Schemas['EntryInfo']
export type LogEntry = Schemas['LogEntry']
export type LogLevel = Schemas['LogLevel']
export type LogDetail = Schemas['LogDetail']
export type Reason = Schemas['Reason']
export type SetupStep = Schemas['SetupStep']
export type FoundItem = Schemas['FoundItem']
export type Room = Schemas['Room']
export type RoomIcon = Schemas['RoomIcon']
export type Dashboard = Schemas['Dashboard']
export type Widget = Schemas['Widget']
export type WidgetType = Schemas['WidgetType']
export type AddressStatus = Schemas['AddressStatus']
export type AddressJob = Schemas['AddressJob']
export type AddressFailure = Schemas['AddressFailure']

export const api = createClient<paths>({ baseUrl: '/api/v1', credentials: 'same-origin' })

let onUnauthorized = () => {}

export function whenUnauthorized(handler: () => void) {
  onUnauthorized = handler
}

const unauthorized: Middleware = {
  onResponse({ response, request }) {
    if (response.status === 401 && !request.url.endsWith('/auth/login')) onUnauthorized()
  },
}

api.use(unauthorized)

export function errorText(error: unknown): string {
  if (error && typeof error === 'object' && 'error' in error && typeof error.error === 'string') return error.error
  return t('common.error')
}
