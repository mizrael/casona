const RATE = 16000
export const LIMIT = 10

export function wav(samples: Float32Array, rate: number): Blob {
  const count = Math.floor(samples.length * RATE / rate)
  const bytes = new DataView(new ArrayBuffer(44 + count * 2))
  const tag = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) bytes.setUint8(offset + i, text.charCodeAt(i))
  }
  tag(0, 'RIFF')
  bytes.setUint32(4, bytes.byteLength - 8, true)
  tag(8, 'WAVEfmt ')
  bytes.setUint32(16, 16, true)
  bytes.setUint16(20, 1, true)
  bytes.setUint16(22, 1, true)
  bytes.setUint32(24, RATE, true)
  bytes.setUint32(28, RATE * 2, true)
  bytes.setUint16(32, 2, true)
  bytes.setUint16(34, 16, true)
  tag(36, 'data')
  bytes.setUint32(40, count * 2, true)
  for (let i = 0; i < count; i++) {
    const start = Math.floor(i * rate / RATE)
    const end = Math.max(start + 1, Math.floor((i + 1) * rate / RATE))
    let sum = 0
    for (let j = start; j < end; j++) sum += samples[j]
    const pcm = Math.round(sum / (end - start) * 32768)
    bytes.setInt16(44 + i * 2, Math.max(-32768, Math.min(32767, pcm)), true)
  }
  return new Blob([bytes], { type: 'audio/wav' })
}

export async function microphonePermission(): Promise<PermissionState> {
  try {
    return (await navigator.permissions?.query({ name: 'microphone' }))?.state ?? 'granted'
  } catch {
    return 'granted'
  }
}

const request = () => navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } })
const release = (stream: MediaStream) => stream.getTracks().forEach((track) => track.stop())

function failure(error: unknown) {
  return error instanceof DOMException && (error.name === 'NotAllowedError' || error.name === 'SecurityError')
    ? 'voice.blocked' : 'voice.unavailable'
}

export async function allowMicrophone() {
  try {
    release(await request())
  } catch (error) {
    return failure(error)
  }
}

type Failure = 'voice.timeout' | ReturnType<typeof failure>

export function record(ready: () => void, meter: (seconds: number, level: number) => void, done: (result: Blob | Failure | null) => void) {
  let start = 0
  const elapsed = () => (performance.now() - start) / 1000
  let closed = false
  let released = false
  let context: AudioContext | undefined
  let stream: MediaStream | undefined
  let samples: Float32Array
  let used = 0
  let peak = 0
  let timer: ReturnType<typeof setTimeout>
  let ticks: ReturnType<typeof setInterval>

  function stop(reason: Failure | 'send' | null) {
    if (closed) return
    closed = true
    clearTimeout(timer)
    clearInterval(ticks)
    if (stream) release(stream)
    void context?.close()
    if (reason !== 'send') return done(reason)
    if (elapsed() >= LIMIT) return done('voice.timeout')
    done(context && used ? wav(samples.subarray(0, used), context.sampleRate) : null)
  }

  async function open() {
    context = new AudioContext()
    await Promise.all([context.resume(), context.audioWorklet.addModule('/mic.js')])
    if (closed || released) return stop(null)
    stream = await request()
    if (closed) return release(stream)
    if (released) return stop(null)
    ready()
    start = performance.now()
    timer = setTimeout(() => stop('voice.timeout'), LIMIT * 1000)
    ticks = setInterval(() => {
      meter(Math.floor(elapsed()), peak)
      peak = 0
    }, 60)
    const fail = () => stop('voice.unavailable')
    stream.getAudioTracks()[0].onended = fail
    samples = new Float32Array(context.sampleRate * LIMIT)
    const node = new AudioWorkletNode(context, 'microphone', { channelCount: 1, channelCountMode: 'explicit' })
    node.onprocessorerror = fail
    node.port.onmessage = ({ data }: MessageEvent<Float32Array>) => {
      if (closed) return
      if (used + data.length >= samples.length) return stop('voice.timeout')
      samples.set(data, used)
      used += data.length
      for (const value of data) peak = Math.max(peak, Math.abs(value))
    }
    context.createMediaStreamSource(stream).connect(node).connect(context.destination)
  }

  void open().catch((error) => stop(failure(error)))
  return (send: boolean) => {
    if (send && !stream) released = true
    else stop(send ? 'send' : null)
  }
}
