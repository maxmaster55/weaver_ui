#!/usr/bin/env python3
"""Opens the example windows through the MCP server and plays a scripted run.

    python3 examples/demo.py            # all four windows
    python3 examples/demo.py --keep     # leave them open afterwards

It speaks MCP over stdio exactly as Claude Code does, so it doubles as an
end-to-end test of the server. Build first: cargo build --release.
"""
import json
import os
import random
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SERVER = os.path.join(os.path.dirname(HERE), "mcp.sh")


class Mcp:
    def __init__(self):
        self.p = subprocess.Popen([SERVER], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.n = 0
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "genui-demo", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, msg):
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        reply = json.loads(self.p.stdout.readline())
        if "error" in reply:
            raise RuntimeError(reply["error"])
        return reply["result"]

    def tool(self, name, **args):
        result = self.rpc("tools/call", {"name": name, "arguments": args})
        text = result["content"][0]["text"]
        if result.get("isError"):
            raise RuntimeError(f"{name}: {text}")
        return json.loads(text)

    def patch(self, window, *ops):
        return self.tool("genui_patch_window", window_id=window, operations=list(ops))

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def doc(name):
    with open(os.path.join(HERE, name)) as f:
        return json.load(f)


def prop(node, name, value):
    return {"op": "set_property", "node_id": node, "path": f"/props/{name}", "value": value}


def steps(*states):
    labels = ["Reproduce the failure", "Find the race", "Fix and run the suite 50 times", "Open a pull request"]
    return [{"label": l, "state": s} for l, s in zip(labels, states)]


def main():
    keep = "--keep" in sys.argv
    m = Mcp()
    for w in m.tool("genui_list_windows")["windows"]:
        if w["window_id"].startswith("demo-"):
            m.tool("genui_close_window", window_id=w["window_id"])
    time.sleep(0.5)
    m.tool("genui_open_window", window_id="demo-task", title="Agent: flaky login test", document=doc("agent-task.json"))
    m.tool("genui_open_window", window_id="demo-pipeline", title="Pipeline: release 0.5.0", document=doc("build-pipeline.json"))
    m.tool("genui_open_window", window_id="demo-dashboard", title="Dashboard: api", width=520, document=doc("service-dashboard.json"))

    rng = random.Random(7)
    series = [160, 170, 165, 180, 175, 190, 185, 170, 168, 182]
    build = test = package = 0.0
    log = ["$ cargo test login -- --nocapture"]
    for tick in range(28):
        time.sleep(0.5)
        # Pipeline: three stages, one after the other.
        if build < 1:
            build = min(1, build + 0.12)
        elif test < 1:
            test = min(1, test + 0.09)
        elif package < 1:
            package = min(1, package + 0.25)
        ops = [prop("build", "value", round(build, 3)), prop("test", "value", round(test, 3)),
               prop("package", "value", round(package, 3))]
        if package >= 1:
            ops += [prop("state", "state", "done"), prop("state", "detail", "published"),
                    prop("artifacts", "rows", [["weaver-0.5.0.tar.gz", "4.1 MB"], ["weaver-0.5.0.sha256", "64 B"]])]
        else:
            stage = "building" if build < 1 else "testing" if test < 1 else "packaging"
            ops.append(prop("state", "detail", stage))
        m.patch("demo-pipeline", *ops)

        # Dashboard: live numbers; an incident appears and clears.
        series = (series + [max(120, series[-1] + rng.randint(-15, 18))])[-24:]
        ops = [prop("rps", "value", 1200 + rng.randint(0, 300)), prop("p95", "value", series[-1]),
               prop("cpu", "value", rng.randint(35, 80)), prop("latency", "series", series)]
        if tick == 10:
            ops += [prop("hosts", "rows", [["api-1", "eu-west", "healthy"], ["api-2", "eu-west", "healthy"], ["api-3", "us-east", "down"]]),
                    prop("errors", "value", 41),
                    {"op": "insert_node", "parent_id": "root", "after": "tops", "node": {
                        "id": "incident", "type": "status", "emphasis": "high",
                        "props": {"label": "Incident", "state": "attention", "detail": "api-3 stopped answering health checks"}}}]
        if tick == 20:
            ops += [prop("hosts", "rows", [["api-1", "eu-west", "healthy"], ["api-2", "eu-west", "healthy"], ["api-3", "us-east", "healthy"]]),
                    prop("errors", "value", 4), {"op": "remove_node", "node_id": "incident"}]
        m.patch("demo-dashboard", *ops)

        # Agent: works through its plan, then asks for a review.
        if tick == 4:
            log.append("$ cargo test login -- --test-threads=1   # passes: a race")
            m.patch("demo-task", prop("progress", "value", 0.3), prop("plan", "steps", steps("done", "running", "pending", "pending")),
                    prop("state", "detail", "reading src/session.rs"), prop("log", "lines", log),
                    prop("files", "rows", [{"label": "Files read", "value": 7}, {"label": "Files changed", "value": 0}]))
        if tick == 10:
            log.append("$ rg 'Local::now' src/")
            m.patch("demo-task", prop("progress", "value", 0.55), prop("plan", "steps", steps("done", "done", "running", "pending")),
                    prop("state", "detail", "running the suite 50 times"), prop("log", "lines", log),
                    prop("files", "rows", [{"label": "Files read", "value": 9}, {"label": "Files changed", "value": 1}]))
        if tick == 16:
            m.tool("genui_open_window", window_id="demo-review", title="Review: session expiry", width=540, document=doc("code-review.json"))
            log.append("$ for i in $(seq 50); do cargo test login -q; done   # 50/50")
            m.patch("demo-task", prop("progress", "value", 0.8), prop("state", "state", "waiting"),
                    prop("state", "detail", "waiting for your review"), prop("log", "lines", log),
                    {"op": "set_property", "node_id": "state", "path": "/emphasis", "value": "high"})

    print("Approve or deny in the review window (60 s)...")
    events = m.tool("genui_get_events", window_id="demo-review", wait_seconds=60)["events"]
    answer = next((e["event"] for e in events if e.get("kind") == "emit"), None)
    print("answer:", answer)
    if answer == "apply":
        m.patch("demo-review", {"op": "remove_node", "node_id": "apply"},
                {"op": "insert_node", "parent_id": "root", "node": {"id": "result", "type": "status",
                 "props": {"label": "Change", "state": "done", "detail": "applied (demo: nothing was written)"}}})
        m.patch("demo-task", prop("progress", "value", 1), prop("state", "state", "done"), prop("state", "detail", "pull request opened"),
                prop("plan", "steps", steps("done", "done", "done", "done")), {"op": "remove_node", "node_id": "stop"},
                {"op": "set_property", "node_id": "state", "path": "/emphasis", "value": "normal"})
    else:
        m.patch("demo-task", prop("state", "state", "attention"), prop("state", "detail", "review declined or timed out"))
    if not keep:
        time.sleep(4)
        for w in ("demo-task", "demo-pipeline", "demo-dashboard", "demo-review"):
            try:
                m.tool("genui_close_window", window_id=w)
            except RuntimeError:
                pass
    m.close()


if __name__ == "__main__":
    main()
