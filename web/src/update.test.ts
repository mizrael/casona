import { describe, expect, it } from 'vitest'
import { BACKUP_FRESH_MS, needsBackup, notesUrl, reason, retryable, step, type Run } from './update'

const run = (stage: Run['stage']): Run => ({ from: '0.1.0', to: '0.2.0', stage, percent: null, result: null, code: null })

describe('update', () => {
  it('suggests a backup unless settings were exported in the last day', () => {
    const now = Date.now()
    expect(needsBackup(null, now)).toBe(true)
    expect(needsBackup(now - BACKUP_FRESH_MS - 1, now)).toBe(true)
    expect(needsBackup(now - 60_000, now)).toBe(false)
  })

  it('maps installer stages onto the five steps', () => {
    expect(step(run('verify'))).toBe(0)
    expect(step(run('backup'))).toBe(2)
    expect(step(run('rollback'))).toBe(4)
    expect(step(run('done'))).toBe(5)
  })

  it('offers retry only when trying again can help', () => {
    expect(retryable('download_failed')).toBe(true)
    expect(retryable('bad_signature')).toBe(false)
    expect(retryable('start_failed')).toBe(false)
    expect(reason('weird').key).toBe('common.error')
  })

  it('links release notes by tag', () => {
    expect(notesUrl('0.2.0')).toBe('https://github.com/mizrael/casona/releases/tag/v0.2.0')
  })
})
