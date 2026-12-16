import { readFile } from 'node:fs/promises'
import type { MqttClient } from 'mqtt'
import type { Hub } from './hub.js'

async function read(path: string): Promise<string> {
  try {
    return (await readFile(path, 'utf8')).trim()
  } catch (error) {
    if (error instanceof Error && 'code' in error) return ''
    throw error
  }
}

export async function sample(root = '/sys/fs/cgroup', membership = '/proc/self/cgroup') {
  if (await read(membership) !== '0::/') return {}
  const [stat, max, current, limit] = await Promise.all(
    ['cpu.stat', 'cpu.max', 'memory.current', 'memory.max'].map((name) => read(`${root}/${name}`)),
  )
  if (!max && !limit) return {}
  const [, usage] = stat?.match(/^usage_usec (\d+)$/m) ?? []
  const [, quota, period] = max?.match(/^(\d+) (\d+)$/) ?? []
  return {
    usage: usage ? Number(usage) : undefined,
    cpu_limit: quota && Number(period) > 0 ? Number(quota) / Number(period) : undefined,
    memory_bytes: current && /^\d+$/.test(current) ? Number(current) : undefined,
    memory_limit: limit && /^\d+$/.test(limit) ? Number(limit) : undefined,
  }
}

export function report(client: MqttClient, hub: Hub): () => void {
  let timer: NodeJS.Timeout | undefined
  let stopped = false
  let previous: number | undefined
  let started: number | undefined
  const tick = async () => {
    const { usage, ...data } = await sample()
    if (stopped || !client.connected) return
    const now = performance.now()
    const counters = hub.takeCounters()
    if (started !== undefined) {
      const elapsed = now - started
      const cpu_cores = usage !== undefined && previous !== undefined && usage >= previous
        ? (usage - previous) / (elapsed * 1000) : undefined
      const payload = JSON.stringify({ ...data, ...counters, cpu_cores, interval_ms: Math.round(elapsed) })
      client.publish(`hub/plugins/${hub.pluginId}/metrics`, payload, {
        qos: 0, properties: { messageExpiryInterval: 30 },
      }, (error) => {
        if (error) console.warn('metrics publication skipped')
      })
    }
    previous = usage
    started = now
    timer = setTimeout(run, 30_000)
  }
  const run = () => void tick().catch(() => console.warn('metrics sampler stopped'))
  run()
  return () => {
    stopped = true
    clearTimeout(timer)
  }
}
