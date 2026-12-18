import { reactive } from 'vue'
import { api, type Dashboard, type Room } from './api/client'

export const MAX_DASHBOARDS = 5

export const layout = reactive({ rooms: [] as Room[], dashboards: [] as Dashboard[], loaded: false })

export function homeId(): number | null {
  return layout.dashboards.find((d) => d.home)?.id ?? null
}

export function others(): Dashboard[] {
  return layout.dashboards.filter((d) => !d.home)
}

let pending: Promise<void> | null = null
let again = false
let retry: ReturnType<typeof setTimeout> | undefined
let delay = 2000

export function loadLayout(): Promise<void> {
  if (pending) {
    again = true
    return pending
  }
  pending = (async () => {
    do {
      again = false
      const [rooms, dashboards] = await Promise.all([api.GET('/rooms'), api.GET('/dashboards')])
      if (rooms.data) layout.rooms = rooms.data
      if (dashboards.data) layout.dashboards = dashboards.data
      const ok = !!(rooms.data && dashboards.data)
      layout.loaded ||= ok
      clearTimeout(retry)
      if (ok) delay = 2000
      else if (rooms.response.status !== 401 && dashboards.response.status !== 401) {
        retry = setTimeout(() => void loadLayout(), delay)
        delay = Math.min(delay * 2, 30000)
      }
    } while (again)
  })()
    .catch(() => {
      retry = setTimeout(() => void loadLayout(), delay)
      delay = Math.min(delay * 2, 30000)
    })
    .finally(() => (pending = null))
  return pending
}

export function resetLayout(): void {
  clearTimeout(retry)
  delay = 2000
  Object.assign(layout, { rooms: [], dashboards: [], loaded: false })
}
