import asyncio
import logging

from casona_plugin import run

from casona_esphome.plugin import EsphomePlugin


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    logging.getLogger("aioesphomeapi").setLevel(logging.WARNING)
    asyncio.run(run(EsphomePlugin(), "esphome"))


if __name__ == "__main__":
    main()
