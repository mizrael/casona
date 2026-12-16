import asyncio
import logging
import random
from collections.abc import AsyncIterator
from dataclasses import dataclass

log = logging.getLogger("casona_plugin")


@dataclass
class Tick:
    retry_after: float | None = None

    def failed(self, retry_after: float = 0) -> None:
        self.retry_after = retry_after


async def polls(interval: float, *, retry_max: float, stagger: bool = True) -> AsyncIterator[Tick]:
    delay = interval * random.uniform(0.9, 1) if stagger else interval
    backoff = interval
    count = failures = 0
    loop = asyncio.get_running_loop()
    while True:
        await asyncio.sleep(delay)
        tick = Tick()
        started = loop.time()
        yield tick
        count += 1
        if tick.retry_after is None:
            delay = backoff = interval
        else:
            failures += 1
            backoff = min(retry_max, backoff * 2)
            delay = max(interval, tick.retry_after, backoff * random.uniform(0.9, 1))
        if count % 60 == 0:
            log.info("polls=%d failures=%d last_ms=%.1f", count, failures, (loop.time() - started) * 1000)
