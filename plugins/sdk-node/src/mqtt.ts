import { readFileSync } from 'node:fs'
import mqtt from 'mqtt'
import { Hub, PublishError, type Plugin, type PublishOptions } from './hub.js'
import { report } from './metrics.js'

const PUBLISH_TIMEOUT_MS = 10_000

export interface Runner {
  hub: Hub
  stop(): Promise<void>
  crashed(): Promise<void>
}

export function connect(plugin: Plugin, defaultId: string, onStop?: () => Promise<void>): Runner {
  const pluginId = process.env.CASONA_PLUGIN_ID ?? defaultId
  const host = process.env.CASONA_MQTT_HOST ?? 'mosquitto'
  const port = Number(process.env.CASONA_MQTT_PORT ?? '1883')
  const password = readFileSync(process.env.CASONA_MQTT_PASSWORD_FILE ?? '/run/secrets/mqtt_password', 'utf8').trim()
  let inflight = 0
  const publish = async (topic: string, payload: Buffer, options: PublishOptions = {}): Promise<void> => {
    const current = client
    if (!current.connected) throw new PublishError('not connected')
    if (inflight >= 384) throw new PublishError('Publication queue full')
    const properties: mqtt.IClientPublishOptions['properties'] = {}
    if (options.responseTopic !== undefined) properties.responseTopic = options.responseTopic
    if (options.correlation !== undefined) properties.correlationData = options.correlation
    if (options.expiry !== undefined) properties.messageExpiryInterval = options.expiry
    let timer: NodeJS.Timeout | undefined
    try {
      const publication = current.publishAsync(topic, payload, { qos: 1, retain: options.retain ?? false, properties })
      inflight++
      await Promise.race([
        publication.finally(() => {
          inflight--
        }),
        new Promise((_, reject) => (timer = setTimeout(() => reject(new PublishError('timed out')), PUBLISH_TIMEOUT_MS))),
      ])
    } catch (error) {
      if (error instanceof PublishError) throw error
      throw new PublishError(error instanceof Error ? error.message : 'publish failed')
    } finally {
      clearTimeout(timer)
    }
  }

  const hub = new Hub(pluginId, plugin, publish)
  const client: mqtt.MqttClient = mqtt.connect({
    host,
    port,
    protocol: 'mqtt',
    protocolVersion: 5,
    username: pluginId,
    password,
    clientId: `casona-plugin-${pluginId}`,
    clean: true,
    queueQoSZero: false,
    resubscribe: false,
    reconnectPeriod: 3000,
    connectTimeout: 10_000,
    will: { topic: hub.statusTopic, payload: Buffer.from('lost'), qos: 1, retain: true },
  })

  let stopMetrics: (() => void) | undefined
  client.on('close', () => stopMetrics?.())
  client.on('connect', () => {
    void (async () => {
      try {
        await client.subscribeAsync(hub.subscriptions, { qos: 1, nl: true })
        await hub.announce()
        stopMetrics?.()
        stopMetrics = report(client, hub)
        console.info(`connected as ${pluginId}`)
      } catch (error) {
        console.warn(`session setup failed (${error instanceof Error ? error.message : 'unknown'}), reconnecting`)
        client.reconnect()
      }
    })()
  })
  let dispatches = 0
  client.on('message', (topic, payload, packet) => {
    const properties = packet.properties
    if (dispatches >= 128 && !topic.startsWith(`hub/plugins/${pluginId}/reply/`)) {
      console.warn('request queue full')
      return
    }
    dispatches++
    void hub.dispatch(topic, payload, properties?.responseTopic, properties?.correlationData).finally(() => {
      dispatches--
    })
  })
  client.on('error', (error) => console.warn(`mqtt error: ${error.message}`))
  client.on('offline', () => console.warn('mqtt connection lost, reconnecting'))

  let stopping: Promise<void> | undefined
  const stop = (): Promise<void> =>
    (stopping ??= (async () => {
      stopMetrics?.()
      await onStop?.().catch(() => undefined)
      await publish(hub.statusTopic, Buffer.from('offline'), { retain: true }).catch(() => undefined)
      let timer: NodeJS.Timeout | undefined
      const ended = await Promise.race([
        client.endAsync().then(() => true, () => true),
        new Promise<boolean>((resolve) => (timer = setTimeout(resolve, PUBLISH_TIMEOUT_MS, false))),
      ])
      clearTimeout(timer)
      if (!ended) client.end(true)
      console.info('stopped')
    })())

  const crashed = async (): Promise<void> => {
    const sent = await publish(hub.statusTopic, Buffer.from('crashed'), { retain: true }).then(
      () => true,
      () => false,
    )
    if (!sent) return
    let timer: NodeJS.Timeout | undefined
    await Promise.race([
      client.endAsync().catch(() => undefined),
      new Promise((resolve) => (timer = setTimeout(resolve, PUBLISH_TIMEOUT_MS))),
    ])
    clearTimeout(timer)
  }

  return { hub, stop, crashed }
}

export function run(plugin: Plugin, defaultId: string, onStop?: () => Promise<void>): Runner {
  const runner = connect(plugin, defaultId, onStop)
  for (const signal of ['SIGTERM', 'SIGINT'] as const) {
    process.once(signal, () => {
      void runner.stop().finally(() => process.exit(0))
    })
  }
  process.once('uncaughtException', (error) => {
    console.error(`crashed: ${error instanceof Error ? error.constructor.name : typeof error}`)
    void runner.crashed().finally(() => process.exit(1))
  })
  return runner
}
