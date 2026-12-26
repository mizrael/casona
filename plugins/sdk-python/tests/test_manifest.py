from email.message import Message

import pytest

from casona_plugin import manifest as manifest_module
from casona_plugin.manifest import about


def fake(monkeypatch, fields):
    meta = Message()
    for key, value in fields:
        meta[key] = value
    monkeypatch.setattr(manifest_module, "metadata", lambda dist: meta)


def test_about_reads_package_metadata(monkeypatch):
    fake(
        monkeypatch,
        [
            ("Version", "1.4.2"),
            ("Author-email", "Ada Rivers <ada@example.com>"),
            ("License-Expression", "MIT OR Apache-2.0"),
            ("Project-URL", "Source, https://example.com/src"),
            ("Project-URL", "Homepage, https://example.com/casona"),
        ],
    )
    assert about("casona-demo") == {
        "version": "1.4.2",
        "author": "Ada Rivers",
        "license": "MIT OR Apache-2.0",
        "homepage": "https://example.com/casona",
    }


def test_about_leaves_out_missing_fields_and_bare_emails(monkeypatch):
    fake(monkeypatch, [("Version", "0.1.0"), ("Author-email", "ada@example.com")])
    assert about("casona-demo") == {"version": "0.1.0"}


@pytest.mark.parametrize(
    "fields",
    [
        [("Version", "1"), ("Author", "Ada\u202eRivers")],
        [("Version", "1"), ("Author", "a" * 65)],
        [("Version", "1"), ("License", "MIT<script>")],
        [("Version", "1"), ("Project-URL", "Homepage, http://example.com")],
        [("Version", "1"), ("Project-URL", "Homepage, https://u:p@example.com")],
        [("Version", "1"), ("Project-URL", "Homepage, https://example.com/?t=1")],
        [("Version", "1"), ("Project-URL", "Homepage, https://example.com/?")],
        [("Version", "9" * 33)],
        [],
    ],
)
def test_about_refuses_what_core_would_drop(monkeypatch, fields):
    fake(monkeypatch, fields)
    with pytest.raises(ValueError):
        about("casona-demo")


def _png(width=64, height=64, extra=0):
    return (
        b"\x89PNG\r\n\x1a\n"
        + b"\x00\x00\x00\rIHDR"
        + width.to_bytes(4, "big")
        + height.to_bytes(4, "big")
        + bytes(5 + extra)
    )


def test_about_embeds_a_png_logo(monkeypatch, tmp_path):
    fake(monkeypatch, [("Version", "1.0.0")])
    path = tmp_path / "logo.png"
    path.write_bytes(_png())
    assert about("casona-demo", logo=path)["logo"].startswith("data:image/png;base64,iVBORw0KGgo")


@pytest.mark.parametrize("data", [b"<svg/>", _png(1024, 64), _png(extra=16 * 1024)])
def test_about_refuses_a_logo_core_would_drop(monkeypatch, tmp_path, data):
    fake(monkeypatch, [("Version", "1.0.0")])
    path = tmp_path / "logo.png"
    path.write_bytes(data)
    with pytest.raises(ValueError):
        about("casona-demo", logo=path)
