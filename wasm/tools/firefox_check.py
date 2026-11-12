#!/usr/bin/env python3
"""Run the JS glue check and a demo smoke test in headless Firefox.

Usage (from wasm/, after the release wasm32 build):

    python3 tools/firefox_check.py [--firefox PATH] [--timeout SECONDS]

Serves this directory on 127.0.0.1 (the built module at
/weaver_genui_wasm.wasm), opens tools/js_check.html and then demo.html (with
a probe script injected) in a throwaway Firefox profile, and collects the
results the pages report to /report. Exits non-zero on any failure or
timeout. Needs only python3 and Firefox: no node, no driver.
"""

import argparse
import http.server
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WASM = os.path.join(ROOT, "target", "wasm32-unknown-unknown", "release", "weaver_genui_wasm.wasm")

# Injected into demo.html: drives the page and reports what it sees.
PROBE = r"""
<script>
(() => {
  const rep = (name, ok, msg = "") => fetch(`/report?suite=demo&name=${encodeURIComponent(name)}&ok=${ok ? 1 : 0}&msg=${encodeURIComponent(msg)}`);
  const errors = [];
  addEventListener("error", (e) => errors.push(`${e.message} @${e.lineno}`));
  addEventListener("unhandledrejection", (e) => errors.push(String(e.reason)));
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const nodeEl = (tile, id) => document.querySelectorAll(".tile")[tile].querySelector(`.paint > [data-node="${id}"]`);
  // Press widens the pressed control's box (--px > 0, --py < 0); the node
  // itself is never scaled, so text does not stretch.
  const squish = (el) => {
    const b = el.querySelector(".layer:last-child [data-act]");
    const px = parseFloat(b.style.getPropertyValue("--px")) || 0;
    const py = parseFloat(b.style.getPropertyValue("--py")) || 0;
    return [px, py, `--px ${px} --py ${py}; ${el.style.transform}`];
  };
  (async () => {
    await wait(9000);
    const status = document.getElementById("status").textContent;
    await rep("status is running", status === "running", status);
    await rep("four tiles", document.querySelectorAll(".tile").length === 4);
    const visible = [...document.querySelectorAll(".paint > .node")].filter((n) => n.style.visibility === "visible");
    await rep("nodes are drawn", visible.length >= 25, `${visible.length} visible`);
    await rep("patches applied", !!nodeEl(0, "reset-db") && !!nodeEl(1, "ready") && !!nodeEl(2, "upgrade") && !nodeEl(0, "stop"));
    // Desktop progress completes at 1.0: the bundle's wave has faded out.
    const wave = nodeEl(1, "progress").querySelector(".layer:last-child .wave");
    await rep("completed progress stops its wave", Number(wave.style.opacity) < 0.05, wave.style.opacity);
    // The swap cross-fade's previous layer shows the bar, not 0%.
    const prev = nodeEl(0, "progress").querySelector(".layer:first-child");
    const fill = prev.querySelector(".fill");
    await rep("previous layer bar is filled", !!fill && fill.style.width !== "" && fill.style.width !== "0%",
      fill ? fill.style.width : "no fill");
    await rep("previous layer percentage", prev.querySelector(".pct")?.textContent !== "", prev.querySelector(".pct")?.textContent);
    // Press: a pointerleave inside the tile (not on the button) keeps it.
    const rescan = nodeEl(2, "rescan");
    const button = rescan.querySelector(".layer:last-child button");
    button.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    rescan.querySelector(".layer:last-child").dispatchEvent(new PointerEvent("pointerleave"));
    nodeEl(2, "heading").dispatchEvent(new PointerEvent("pointerleave"));
    await wait(300);
    const [sx, sy, sm] = squish(rescan);
    await rep("press holds through unrelated pointerleave", sx > 0.5 && sy < 0, sm);
    await rep("press does not scale the node", /scale\(1\)/.test(rescan.style.transform), rescan.style.transform);
    window.dispatchEvent(new PointerEvent("pointerup"));
    await wait(600);
    const [rx, ry, rm] = squish(rescan);
    await rep("pointerup on window releases", Math.abs(rx) < 0.05 && Math.abs(ry) < 0.05, rm);
    // Leaving the pressed button itself releases.
    button.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    button.dispatchEvent(new PointerEvent("pointerleave"));
    await wait(600);
    const [lx, ly, lm] = squish(rescan);
    await rep("pointerleave on the button releases", Math.abs(lx) < 0.05 && Math.abs(ly) < 0.05, lm);
    window.dispatchEvent(new PointerEvent("pointerup"));
    // Clicks emit events back to the agent.
    button.click();
    nodeEl(0, "reset-db").querySelector('.layer:last-child [data-act="approve"]').click();
    await wait(100);
    const events = document.getElementById("events").textContent;
    await rep("events emitted", events.includes('"event":"rescan"') && events.includes('"event":"approve_reset"'), events);
    await rep("no page errors", errors.length === 0, errors.join("; "));
    await fetch("/done?suite=demo");
  })();
})();
</script>
"""


class State:
    def __init__(self):
        self.lock = threading.Lock()
        self.results = []
        self.done = set()
        self.flaky_hits = 0


STATE = State()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, status, body=b"", content_type="text/plain"):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def file(self, path, content_type):
        with open(path, "rb") as f:
            self.send(200, f.read(), content_type)

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        query = urllib.parse.parse_qs(url.query)
        if url.path == "/report":
            with STATE.lock:
                STATE.results.append(
                    (
                        query.get("suite", ["?"])[0],
                        query.get("name", ["?"])[0],
                        query.get("ok", ["0"])[0] == "1",
                        query.get("msg", [""])[0],
                    )
                )
            return self.send(204)
        if url.path == "/done":
            with STATE.lock:
                STATE.done.add(query.get("suite", ["?"])[0])
            return self.send(204)
        if url.path == "/flaky.wasm":
            with STATE.lock:
                STATE.flaky_hits += 1
                first = STATE.flaky_hits == 1
            if first:
                return self.send(503, b"try again")
            return self.file(WASM, "application/wasm")
        if url.path == "/weaver_genui_wasm.wasm":
            return self.file(WASM, "application/wasm")
        if url.path == "/weaver-genui.js":
            return self.file(os.path.join(ROOT, "weaver-genui.js"), "text/javascript")
        if url.path == "/tools/js_check.html":
            return self.file(os.path.join(ROOT, "tools", "js_check.html"), "text/html")
        if url.path == "/demo.html":
            with open(os.path.join(ROOT, "demo.html"), encoding="utf-8") as f:
                page = f.read().replace("</body>", PROBE + "</body>", 1)
            return self.send(200, page.encode("utf-8"), "text/html")
        return self.send(404, b"not found")


def run_page(firefox, port, path, suite, timeout):
    profile = tempfile.mkdtemp(prefix="wui-ff-")
    proc = subprocess.Popen(
        [firefox, "--headless", "--no-remote", "--profile", profile, f"http://127.0.0.1:{port}{path}"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    deadline = time.monotonic() + timeout
    try:
        while time.monotonic() < deadline:
            with STATE.lock:
                if suite in STATE.done:
                    return True
            time.sleep(0.2)
        return False
    finally:
        proc.terminate()
        try:
            proc.wait(10)
        except subprocess.TimeoutExpired:
            proc.kill()
        shutil.rmtree(profile, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--firefox", default=shutil.which("firefox") or "firefox")
    parser.add_argument("--timeout", type=float, default=60.0)
    args = parser.parse_args()
    if not os.path.exists(WASM):
        sys.exit(f"build first: {WASM} is missing")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()

    failed = False
    for path, suite in [("/tools/js_check.html", "js"), ("/demo.html", "demo")]:
        if not run_page(args.firefox, port, path, suite, args.timeout):
            print(f"TIMEOUT {suite}: the page never reported done")
            failed = True
    server.shutdown()

    for suite, name, ok, msg in STATE.results:
        failed |= not ok
        detail = f": {msg}" if msg and not ok else ""
        print(f"{'ok  ' if ok else 'FAIL'} [{suite}] {name}{detail}")
    print(f"{sum(r[2] for r in STATE.results)}/{len(STATE.results)} passed")
    sys.exit(1 if failed or not STATE.results else 0)


if __name__ == "__main__":
    main()
