import assert from 'node:assert/strict'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { createServer, type AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, before, describe, it } from 'node:test'
import { Aedes } from 'aedes'
import mqtt from 'mqtt'
import { connect, type JsonObject, type Plugin, type Runner } from '../src/index.js'

const PREFIX = 'hub/plugins/demo/'

class Demo implements Plugin {
  manifest = { version: '1', setup: {}, events: {} }
  stopped = false
  async start(): Promise<void> {}
  async stop(): Promise<void> {}
  async setup(data: JsonObject): Promise<{ type: 'done'; title: string; data: JsonObject }> {
    return { type: 'done', title: 'x', data }
  }
}

function waitFor<T>(check: () => T | undefined, ms = 3000): Promise<T> {
  const until = Date.now() + ms
  return new Promise((resolve, reject) => {
    const tick = () => {
      const value = check()
      if (value !== undefined) return resolve(value)
      if (Date.now() > until) return reject(new Error('timed out'))
      setTimeout(tick, 10)
    }
    tick()
  })
}

describe('mqtt glue', () => {
  let broker: Aedes
  let server: ReturnType<typeof createServer>
  let port: number
  let runner: Runner
  let core: mqtt.MqttClient
  const seen: { topic: string; payload: string; packet: mqtt.IPublishPacket }[] = []

  before(async () => {
    broker = await Aedes.createBroker({
      authenticate: (_client, username, password, done) =>
        done(null, username === 'demo' ? password?.toString() === 'secret' : username === 'core'),
    })
    server = createServer(broker.handle)
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve))
    port = (server.address() as AddressInfo).port
    const dir = mkdtempSync(join(tmpdir(), 'casona-'))
    writeFileSync(join(dir, 'password'), 'secret\n')
    process.env.CASONA_MQTT_HOST = '127.0.0.1'
    process.env.CASONA_MQTT_PORT = String(port)
    process.env.CASONA_MQTT_PASSWORD_FILE = join(dir, 'password')
    core = await mqtt.connectAsync({ host: '127.0.0.1', port, protocolVersion: 5, username: 'core', clientId: 'core' })
    core.on('message', (topic, payload, packet) => seen.push({ topic, payload: payload.toString(), packet }))
    await core.subscribeAsync(PREFIX + '#', { qos: 1, nl: true })
    runner = connect(new Demo(), 'demo')
  })

  after(async () => {
    await core.endAsync()
    await new Promise<void>((resolve) => broker.close(() => resolve()))
    server.close()
  })

  it('announces the retained manifest and online status', async () => {
    const status = await waitFor(() => seen.find((m) => m.topic === PREFIX + 'status'))
    assert.equal(status.payload, 'online')
    const manifest = seen.find((m) => m.topic === PREFIX + 'manifest')!
    assert.equal(JSON.parse(manifest.payload).version, '1')
  })

  it('answers a request on its response topic with correlation data', async () => {
    await waitFor(() => seen.find((m) => m.topic === PREFIX + 'status'))
    const body = JSON.stringify({ id: 'r1', expires: Date.now() + 5000, data: { a: 1 } })
    await core.publishAsync(PREFIX + 'setup', body, {
      qos: 1,
      properties: { responseTopic: PREFIX + 'reply/r1', correlationData: Buffer.from('r1'), messageExpiryInterval: 5 },
    })
    const reply = await waitFor(() => seen.find((m) => m.topic === PREFIX + 'reply/r1'))
    assert.deepEqual(JSON.parse(reply.payload), { type: 'done', title: 'x', data: { a: 1 } })
    assert.equal(reply.packet.properties?.correlationData?.toString(), 'r1')
  })

  it('publishes retained offline when stopped', async () => {
    await waitFor(() => seen.find((m) => m.topic === PREFIX + 'status'))
    await runner.stop()
    const offline = await waitFor(() => seen.find((m) => m.topic === PREFIX + 'status' && m.payload === 'offline'))
    assert.equal(offline.payload, 'offline')
  })
})
