import { afterEach, describe, expect, it, vi } from 'vitest'
import { BACKUP_FRESH_MS, CHECK_MIN_MS, atLeast, finished, marks, needsBackup, notesUrl, phase, reason, retryable, step, type Run, type UpdateStatus } from './update'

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

  it('picks the card state from the status', () => {
    const status = (over: Partial<UpdateStatus>): UpdateStatus => ({ current: '0.1.0', latest: null, checked: null, check_failed: false, auto: false, supported: true, run: null, ...over })
    expect(phase(status({}))).toBe('latest')
    expect(phase(status({ latest: '0.2.0' }))).toBe('available')
    expect(phase(status({ latest: '0.2.0', run: run('download') }))).toBe('running')
    expect(phase(status({ latest: '0.2.0', run: { ...run('done'), result: 'failed', code: 'download_failed' } }))).toBe('failed')
    expect(phase(status({ run: { ...run('done'), result: 'updated' } }))).toBe('latest')
  })

  it('reloads only when a run it watched finishes', () => {
    const watching: UpdateStatus = { current: '0.1.0', latest: '0.2.0', checked: null, check_failed: false, auto: false, supported: true, run: run('restart') }
    const done: UpdateStatus = { ...watching, current: '0.2.0', latest: null, run: { ...run('done'), result: 'updated' } }
    expect(finished(watching, done)).toBe(true)
    expect(finished(undefined, done)).toBe(false)
    expect(finished(done, done)).toBe(false)
  })

  it('marks done, current and pending steps, and a rollback as bad', () => {
    expect(marks(run('backup'))).toEqual(['ok', 'ok', 'run', 'wait', 'wait'])
    expect(marks(run('rollback'))).toEqual(['ok', 'ok', 'ok', 'ok', 'bad'])
  })

  it('links release notes by tag', () => {
    expect(notesUrl('0.2.0')).toBe('https://github.com/mizrael/casona/releases/tag/v0.2.0')
  })

  describe('atLeast', () => {
    afterEach(() => { vi.useRealTimers() })

    const settle = async <T>(task: Promise<T>) => {
      let done = false
      task.then(() => { done = true }, () => { done = true })
      await vi.advanceTimersByTimeAsync(CHECK_MIN_MS - 1)
      const early = done
      await vi.advanceTimersByTimeAsync(1)
      return { early, late: done }
    }

    it('keeps a fast result back until the minimum time has passed', async () => {
      vi.useFakeTimers()
      const task = atLeast(Promise.resolve('ok'), CHECK_MIN_MS)
      expect(await settle(task)).toEqual({ early: false, late: true })
      await expect(task).resolves.toBe('ok')
    })

    it('keeps a fast failure back too, then rethrows it', async () => {
      vi.useFakeTimers()
      const task = atLeast(Promise.reject(new Error('offline')), CHECK_MIN_MS)
      task.catch(() => {})
      expect(await settle(task)).toEqual({ early: false, late: true })
      await expect(task).rejects.toThrow('offline')
    })
  })
})
