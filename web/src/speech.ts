import { api } from './api/client'

export function wavRequest(clip: Blob) {
  return {
    headers: { 'Content-Type': 'audio/wav' },
    redirect: 'error' as const,
    mode: 'same-origin' as const,
    body: [],
    bodySerializer: () => clip,
  }
}

export function statusError(status: number) {
  if (status === 429) return 'logs.rateLimited'
  if (status === 503) return 'voice.offline'
}

export function transcribe(clip: Blob, signal: AbortSignal) {
  return api.POST('/assistant/transcribe', { ...wavRequest(clip), signal })
}
