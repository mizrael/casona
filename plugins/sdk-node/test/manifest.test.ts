import assert from 'node:assert/strict'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { describe, it } from 'node:test'
import { about } from '../src/index.js'

function pkg(fields: Record<string, unknown>): URL {
  const file = join(mkdtempSync(join(tmpdir(), 'about-')), 'package.json')
  writeFileSync(file, JSON.stringify(fields))
  return pathToFileURL(file)
}

describe('about', () => {
  it('reads package.json', () => {
    assert.deepEqual(
      about(pkg({ version: '1.4.2', author: 'Ada Rivers <ada@example.com> (https://example.com)', license: 'MIT', homepage: 'https://example.com/casona' })),
      { version: '1.4.2', author: 'Ada Rivers', license: 'MIT', homepage: 'https://example.com/casona' },
    )
    assert.deepEqual(about(pkg({ version: '0.1.0', author: { name: 'Casona', email: 'x@example.com' } })), { version: '0.1.0', author: 'Casona' })
  })

  it('leaves out missing fields and bare emails', () => {
    assert.deepEqual(about(pkg({ version: '0.1.0', author: '<ada@example.com>' })), { version: '0.1.0' })
  })

  it('refuses what core would drop', () => {
    for (const fields of [
      { version: '1', author: 'Ada\u202eRivers' },
      { version: '1', author: 'a'.repeat(65) },
      { version: '1', license: 'MIT<script>' },
      { version: '1', homepage: 'http://example.com' },
      { version: '1', homepage: 'https://u:p@example.com' },
      { version: '1', homepage: 'https://example.com/?' },
      { version: '9'.repeat(33) },
      {},
    ]) {
      assert.throws(() => about(pkg(fields)), JSON.stringify(fields))
    }
  })
})

function png(width = 64, height = 64, extra = 0): URL {
  const header = Buffer.alloc(24)
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(header)
  header.writeUInt32BE(13, 8)
  header.write('IHDR', 12, 'latin1')
  header.writeUInt32BE(width, 16)
  header.writeUInt32BE(height, 20)
  const file = join(mkdtempSync(join(tmpdir(), 'logo-')), 'logo.png')
  writeFileSync(file, Buffer.concat([header, Buffer.alloc(5 + extra)]))
  return pathToFileURL(file)
}

describe('about logo', () => {
  it('embeds a small PNG', () => {
    assert.match(about(pkg({ version: '1.0.0' }), png()).logo ?? '', /^data:image\/png;base64,iVBORw0KGgo/)
  })

  it('refuses a logo core would drop', () => {
    assert.throws(() => about(pkg({ version: '1.0.0' }), png(1024, 64)))
    assert.throws(() => about(pkg({ version: '1.0.0' }), png(64, 64, 16 * 1024)))
    assert.throws(() => about(pkg({ version: '1.0.0' }), pkg({ not: 'a png' })))
  })
})
