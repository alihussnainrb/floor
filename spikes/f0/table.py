"""Prints the F0 results (results/*.json) as one markdown table."""
import json
import pathlib

ORDER = ["native", "bun", "wasm", "wasm-pooling", "wasm-precompiled"]
here = pathlib.Path(__file__).parent / "results"
runs = {p.stem: json.loads(p.read_text()) for p in here.glob("*.json")}
cols = [n for n in ORDER if n in runs]


def g(r, *path):
    for k in path:
        if r is None:
            return None
        r = r.get(k)
    return r


def mb(r, phase, k="pss_mb"):
    v = g(r, phase, k)
    if v is None:
        return "–"
    # A wasm backend lives in the host: count what loading it added.
    if r["backend"].startswith("wasm"):
        base = g(r, "host_before_load", k) or 0
        return f"{v - base:.1f}"
    return f"{v:.1f}"


rows = [
    ("Ready after start (ms)", lambda r: g(r, "cold_start_ms") or g(r, "compile_ms")),
    ("First request (ms)", lambda r: g(r, "first_request_ms")),
    ("Idle memory, PSS (MB)", lambda r: mb(r, "idle")),
    ("After history load, PSS (MB)", lambda r: mb(r, "after_list")),
    ("After events, PSS (MB)", lambda r: mb(r, "after_events")),
    ("Peak RSS (MB)", lambda r: mb(r, "after_events", "peak_rss_mb")),
    ("History: requests/s", lambda r: g(r, "list", "rps")),
    ("History: p50 / p99 (ms)", lambda r: f'{g(r, "list", "p50_ms")} / {g(r, "list", "p99_ms")}'),
    ("History: errors", lambda r: g(r, "list", "errors")),
    ("History: backend CPU per request (µs)", lambda r: g(r, "list", "backend_cpu_us") if g(r, "list", "backend_cpu_us") is not None else "–"),
    ("History: total CPU per request (µs)", lambda r: g(r, "list", "total_cpu_us")),
    ("Events/s", lambda r: g(r, "events", "per_s")),
    ("Event → open_gate p50 / p99 (ms)", lambda r: f'{g(r, "events", "open_gate_p50_ms")} / {g(r, "events", "open_gate_p99_ms")}'),
    ("Events: errors", lambda r: g(r, "events", "errors")),
    ("Events: backend CPU per event (µs)", lambda r: g(r, "events", "backend_cpu_us") if g(r, "events", "backend_cpu_us") is not None else "–"),
    ("Events: total CPU per event (µs)", lambda r: g(r, "events", "total_cpu_us")),
    ("Swap: new version ready (ms)", lambda r: g(r, "swap", "new_ready_ms")),
    ("Swap: requests lost / retried", lambda r: f'{g(r, "swap", "request_errors")} / {g(r, "swap", "request_retries")}'),
    ("Swap: events lost", lambda r: g(r, "swap", "events_lost")),
]

print("| | " + " | ".join(cols) + " |")
print("|---|" + "---|" * len(cols))
for name, f in rows:
    print(f"| {name} | " + " | ".join(str(f(runs[c])) for c in cols) + " |")
