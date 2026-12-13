import { ref } from 'vue'
import { api, type User } from './api/client'
import { setLang } from './i18n'
import { connect, disconnect } from './live'

export const me = ref<User | null>(null)
let checked = false

export async function loadMe(): Promise<User | null> {
  if (checked) return me.value
  const { data } = await api.GET('/auth/me')
  checked = true
  setUser(data ?? null)
  return me.value
}

export function setUser(user: User | null): void {
  me.value = user
  checked = true
  setLang(user?.lang)
  if (user) connect()
  else disconnect()
}

export async function logout(): Promise<void> {
  await api.POST('/auth/logout')
  setUser(null)
}

export const isAdmin = () => me.value?.role === 'admin'
