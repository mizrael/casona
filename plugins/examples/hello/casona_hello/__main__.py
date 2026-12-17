import asyncio
import logging

from casona_plugin import run

from casona_hello.plugin import HelloPlugin

if __name__ == "__main__":
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    asyncio.run(run(HelloPlugin(), "hello"))
