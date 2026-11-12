#!/usr/bin/env python3
"""List a wasm module's imports and exports, and check the WUI ABI is there.

Usage: python3 tools/wasm_exports.py [path/to/weaver_genui_wasm.wasm]

Exits non-zero if an expected export is missing or the module imports
anything (the browser glue provides no imports).
"""

import sys

EXPECTED = {
    "memory": "memory",
    "wui_alloc": "func",
    "wui_free": "func",
    "wui_out_ptr": "func",
    "wui_out_len": "func",
    "wui_last_error_ptr": "func",
    "wui_last_error_len": "func",
    "wui_motion_new": "func",
    "wui_motion_free": "func",
    "wui_motion_update": "func",
    "wui_motion_patch": "func",
    "wui_motion_layout": "func",
    "wui_motion_press": "func",
    "wui_motion_select": "func",
    "wui_motion_set_policy": "func",
    "wui_motion_set_paused": "func",
    "wui_motion_set_scheme": "func",
    "wui_motion_follow_document": "func",
    "wui_motion_set_corners": "func",
    "wui_motion_tick": "func",
    "wui_motion_document": "func",
    "wui_motion_node": "func",
    "wui_interact": "func",
}

KINDS = {0: "func", 1: "table", 2: "memory", 3: "global", 4: "tag"}
VALTYPES = {0x7F: "i32", 0x7E: "i64", 0x7D: "f32", 0x7C: "f64"}


class Reader:
    def __init__(self, data, pos=0, end=None):
        self.data = data
        self.pos = pos
        self.end = len(data) if end is None else end

    def byte(self):
        if self.pos >= self.end:
            raise ValueError("unexpected end of section")
        b = self.data[self.pos]
        self.pos += 1
        return b

    def uleb(self):
        result = shift = 0
        while True:
            b = self.byte()
            result |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                return result

    def name(self):
        n = self.uleb()
        s = self.data[self.pos : self.pos + n].decode("utf-8")
        self.pos += n
        return s

    def limits(self):
        flags = self.byte()
        self.uleb()
        if flags & 1:
            self.uleb()


def parse(data):
    if data[:4] != b"\0asm":
        raise ValueError("not a wasm module")
    pos = 8
    types, func_types, imports, exports = [], [], [], []
    while pos < len(data):
        section = data[pos]
        r = Reader(data, pos + 1)
        size = r.uleb()
        body = Reader(data, r.pos, r.pos + size)
        if section == 1:  # type
            for _ in range(body.uleb()):
                if body.byte() != 0x60:
                    raise ValueError("unsupported type form")
                params = [VALTYPES.get(body.byte(), "?") for _ in range(body.uleb())]
                results = [VALTYPES.get(body.byte(), "?") for _ in range(body.uleb())]
                types.append((params, results))
        elif section == 2:  # import
            for _ in range(body.uleb()):
                module, field, kind = body.name(), body.name(), body.byte()
                imports.append((module, field, KINDS.get(kind, "?")))
                if kind == 0:
                    func_types.append(body.uleb())
                elif kind == 1:
                    body.byte()
                    body.limits()
                elif kind == 2:
                    body.limits()
                elif kind == 3:
                    body.byte()
                    body.byte()
        elif section == 3:  # function
            for _ in range(body.uleb()):
                func_types.append(body.uleb())
        elif section == 7:  # export
            for _ in range(body.uleb()):
                name, kind, index = body.name(), body.byte(), body.uleb()
                exports.append((name, KINDS.get(kind, "?"), index))
        pos = r.pos + size
    return types, func_types, imports, exports


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else (
        "target/wasm32-unknown-unknown/release/weaver_genui_wasm.wasm"
    )
    with open(path, "rb") as f:
        data = f.read()
    types, func_types, imports, exports = parse(data)
    print(f"{path}: {len(data)} bytes")
    for module, field, kind in imports:
        print(f"  import {module}.{field} ({kind})")
    for name, kind, index in sorted(exports):
        sig = ""
        if kind == "func" and index < len(func_types):
            params, results = types[func_types[index]]
            sig = f"({', '.join(params)}) -> {', '.join(results) or '()'}"
        print(f"  export {name}: {kind} {sig}")
    found = {name: kind for name, kind, _ in exports}
    missing = [n for n, k in EXPECTED.items() if found.get(n) != k]
    if missing:
        print("missing exports: " + ", ".join(missing))
    if imports:
        print("unexpected imports")
    sys.exit(1 if missing or imports else 0)


if __name__ == "__main__":
    main()
