import asyncio
import logging

from casona_plugin import run

from casona_resideo.plugin import ResideoPlugin


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    logging.getLogger("httpx").setLevel(logging.WARNING)
    asyncio.run(run(ResideoPlugin(), "resideo"))


if __name__ == "__main__":
    main()
