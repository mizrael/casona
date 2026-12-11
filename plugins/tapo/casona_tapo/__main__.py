import asyncio
import logging

from casona_plugin import run

from casona_tapo.plugin import TapoPlugin


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    for name in ("onvif", "zeep", "httpx", "pytapo", "kasa", "urllib3"):
        logging.getLogger(name).setLevel(logging.WARNING)
    asyncio.run(run(TapoPlugin(), "tapo"))


if __name__ == "__main__":
    main()
