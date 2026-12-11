export function throttled(run: () => Promise<void>, wait: number) {
  let timer: ReturnType<typeof setTimeout> | undefined
  return {
    schedule() {
      if (timer === undefined) {
        timer = setTimeout(async () => {
          timer = undefined
          await run()
        }, wait)
      }
    },
    cancel() {
      clearTimeout(timer)
      timer = undefined
    },
  }
}

export function latest<T>(fetch: () => Promise<T>, apply: (value: T) => void) {
  let seq = 0
  return async () => {
    const mine = ++seq
    const value = await fetch()
    if (mine === seq) apply(value)
  }
}
