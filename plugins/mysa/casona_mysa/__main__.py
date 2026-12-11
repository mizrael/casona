import asyncio
import logging

from casona_plugin import run

from casona_mysa.plugin import MysaPlugin


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    for name in ("pymysa", "aiohttp", "botocore", "boto3", "pycognito", "urllib3"):
        logging.getLogger(name).setLevel(logging.WARNING)
    asyncio.run(run(MysaPlugin(), "mysa"))


if __name__ == "__main__":
    main()
