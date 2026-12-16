export function watch(interval: number, refresh: () => Promise<boolean>): () => void {
  let stopped = false
  let timer: NodeJS.Timeout | undefined
  let delay = interval
  let runs = 0
  let failures = 0

  const tick = async (): Promise<void> => {
    const started = performance.now()
    let ok = false
    try {
      ok = await refresh()
    } catch (error) {
      console.warn(`refresh failed (${error instanceof Error ? error.name : 'unknown'})`)
    }
    if (stopped) return
    runs++
    if (!ok) failures++
    if (runs % 60 === 0) console.info(`polls=${runs} failures=${failures} last_ms=${Math.round(performance.now() - started)}`)
    delay = ok ? interval : Math.min(interval * 8, delay * 2)
    timer = setTimeout(() => void tick(), delay * (0.9 + Math.random() * 0.1))
  }
  void tick()
  return () => {
    stopped = true
    clearTimeout(timer)
  }
}
