import ast
from pathlib import Path


def test_bundled_integrations_use_sdk_for_polling_and_hub_transport():
    root = Path(__file__).resolve().parents[2]
    for path in root.glob("*/casona_*/*.py"):
        if path.parent.name in {"casona_plugin", "casona_discovery"}:
            continue
        tree = ast.parse(path.read_text())
        for node in ast.walk(tree):
            if isinstance(node, ast.Import | ast.ImportFrom):
                names = [node.module or ""] if isinstance(node, ast.ImportFrom) else [item.name for item in node.names]
                assert not any(name.split(".")[0] in {"aiomqtt", "paho"} for name in names), path
            if isinstance(node, ast.AsyncFunctionDef) and not (
                path.parent.name == "casona_tapo" and node.name == "_events"
            ):
                for call in ast.walk(node):
                    if isinstance(call, ast.Call):
                        assert ast.unparse(call.func) not in {"asyncio.sleep", "sleep"}, (path, call.lineno)
