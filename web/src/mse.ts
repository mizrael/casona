const CODECS = ['avc1.640029', 'avc1.64002A', 'avc1.640033', 'hvc1.1.6.L153.B0', 'mp4a.40.2', 'mp4a.40.5', 'flac', 'opus']
const MAX_QUEUE = 64
const KEEP = 10
const MAX_LAG = 3
const RETRY_MAX = 30000

type Source = typeof MediaSource

export function codecs(supported: (type: string) => boolean): string {
  return CODECS.filter((c) => supported(`video/mp4; codecs="${c}"`)).join(',')
}

export function behind(buffered: TimeRanges, current: number): number | null {
  if (buffered.length === 0) return null
  const end = buffered.end(buffered.length - 1)
  return end - current > MAX_LAG ? end - 0.3 : null
}

function source(): Source | undefined {
  const w = window as unknown as { ManagedMediaSource?: Source; MediaSource?: Source }
  return w.ManagedMediaSource ?? w.MediaSource
}

export function play(
  video: HTMLVideoElement,
  entity: string,
  onLive: (live: boolean) => void,
  onEnd?: () => void,
): () => void {
  const Media = source()
  let stopped = false
  let ws: WebSocket | null = null
  let url = ''
  let retry: ReturnType<typeof setTimeout> | undefined
  let delay = 1000

  function connect() {
    if (stopped || !Media) return
    const media = new Media()
    url = URL.createObjectURL(media)
    video.disableRemotePlayback = true
    video.src = url
    media.addEventListener('sourceopen', () => open(media), { once: true })
  }

  function open(media: MediaSource) {
    if (stopped) return
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws'
    const socket = new WebSocket(`${scheme}://${location.host}/api/v1/cameras/${encodeURIComponent(entity)}/stream`)
    socket.binaryType = 'arraybuffer'
    ws = socket
    const shown = new AbortController()
    video.addEventListener('playing', () => onLive(true), { once: true, signal: shown.signal })
    const queue: ArrayBuffer[] = []
    let buffer: SourceBuffer | null = null
    let overflow = false

    const pump = () => {
      if (!buffer || buffer.updating) return
      const b = buffer.buffered
      if (b.length && b.end(b.length - 1) - b.start(0) > KEEP * 2) {
        buffer.remove(b.start(0), b.end(b.length - 1) - KEEP)
        return
      }
      const next = queue.shift()
      if (next) buffer.appendBuffer(next)
      const seek = behind(video.buffered, video.currentTime)
      if (seek !== null) video.currentTime = seek
    }

    socket.onopen = () => socket.send(JSON.stringify({ type: 'mse', value: codecs((t) => Media!.isTypeSupported(t)) }))
    socket.onmessage = (e) => {
      if (stopped) return
      if (typeof e.data === 'string') {
        const msg = JSON.parse(e.data) as { type: string; value: string }
        if (msg.type !== 'mse' || buffer || !Media!.isTypeSupported(msg.value)) return
        buffer = media.addSourceBuffer(msg.value)
        buffer.mode = 'segments'
        buffer.addEventListener('updateend', pump)
        delay = 1000
        pump()
        void video.play().catch(() => {})
        return
      }
      if (queue.length >= MAX_QUEUE) {
        overflow = true
        socket.close()
        return
      }
      queue.push(e.data as ArrayBuffer)
      pump()
    }
    socket.onclose = () => {
      shown.abort()
      if (stopped) return
      onLive(false)
      cleanup()
      if (onEnd && !overflow) {
        stopped = true
        onEnd()
        return
      }
      retry = setTimeout(connect, delay * (0.5 + Math.random() / 2))
      delay = Math.min(delay * 2, RETRY_MAX)
    }
  }

  function cleanup() {
    ws = null
    if (url) URL.revokeObjectURL(url)
    url = ''
    video.removeAttribute('src')
    video.load()
  }

  connect()
  return () => {
    stopped = true
    clearTimeout(retry)
    ws?.close()
    cleanup()
  }
}
