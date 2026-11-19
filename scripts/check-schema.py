"""Validate the example documents against the exported JSON Schema.

    cargo run -q --example schema -- --json > /tmp/schema.json
    python3 scripts/check-schema.py /tmp/schema.json examples/*.wui.json

Needs `pip install jsonschema`. Exits non-zero on the first invalid file.
"""

import json
import sys

from jsonschema import Draft202012Validator

schema = json.load(open(sys.argv[1]))
Draft202012Validator.check_schema(schema)
validator = Draft202012Validator(schema)
failed = False
for path in sys.argv[2:]:
    doc = json.load(open(path))
    # Agent-tile documents (examples/agent-tile.wui.json) use the tiles
    # catalog, which this schema doesn't describe; Catalog::tiles() checks them.
    if doc.get("profile") == "desktop":
        print(f"{path}: skipped (agent tiles)")
        continue
    errors = list(validator.iter_errors(doc))
    for error in errors[:5]:
        print(f"{path}: {list(error.absolute_path)}: {error.message[:200]}")
    print(f"{path}: {'ok' if not errors else f'{len(errors)} errors'}")
    failed |= bool(errors)
sys.exit(1 if failed else 0)
