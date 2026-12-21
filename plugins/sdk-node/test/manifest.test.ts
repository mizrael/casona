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
