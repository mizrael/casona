import re
import unicodedata
from importlib.metadata import metadata
from urllib.parse import urlsplit

MAX_VERSION = 32
MAX_AUTHOR = 64
MAX_LICENSE = 64
MAX_HOMEPAGE = 256
_LICENSE = re.compile(r"[A-Za-z0-9.+()\- ]{1,64}")
_HIDDEN = {0xAD, 0x61C, 0x180E, 0xFEFF}
_HIDDEN_RANGES = ((0x200B, 0x200F), (0x2028, 0x202E), (0x2060, 0x2069), (0xE0000, 0xE007F))


def _hidden(text: str) -> bool:
    for ch in text:
        code = ord(ch)
        if unicodedata.category(ch) == "Cc" or code in _HIDDEN or any(lo <= code <= hi for lo, hi in _HIDDEN_RANGES):
            return True
    return False


def _author(value: str) -> str:
    value = value.strip()
    if not 1 <= len(value) <= MAX_AUTHOR or _hidden(value):
        raise ValueError("author must be 1-64 visible characters")
    return value


def _license(value: str) -> str:
    value = value.strip()
    if not _LICENSE.fullmatch(value):
        raise ValueError("license must be an SPDX expression of at most 64 characters")
    return value


def _homepage(value: str) -> str:
    parts = urlsplit(value)
    if (
        len(value) > MAX_HOMEPAGE
        or parts.scheme != "https"
        or not parts.hostname
        or "@" in parts.netloc
        or "?" in value
        or "#" in value
    ):
        raise ValueError("homepage must be an https URL of at most 256 bytes, without user info, query or fragment")
    return value


def _version(value: str | None) -> str:
    value = (value or "").strip()
    if not 1 <= len(value) <= MAX_VERSION or _hidden(value):
        raise ValueError("version must be 1-32 visible characters")
    return value


def _name(author_email: str | None) -> str | None:
    if not author_email:
        return None
    first = author_email.split(",")[0]
    name = first.split("<")[0].strip().strip('"')
    return name if "<" in first and name else None


def about(dist: str) -> dict[str, str]:
    meta = metadata(dist)
    out = {"version": _version(meta.get("Version"))}
    author = meta.get("Author") or _name(meta.get("Author-email"))
    if author:
        out["author"] = _author(author)
    license = meta.get("License-Expression") or meta.get("License")
    if license:
        out["license"] = _license(license)
    for url in meta.get_all("Project-URL") or []:
        label, _, link = url.partition(",")
        if label.strip().lower() == "homepage":
            out["homepage"] = _homepage(link.strip())
            break
    return out
