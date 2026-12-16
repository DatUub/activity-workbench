"""Build the local performance report and chart from recorded measurements."""
import json
import statistics
from pathlib import Path

HERE = Path(__file__).resolve().parent
base = json.loads((HERE / "scroll-performance.json").read_text())
tables = json.loads((HERE / "scroll-tables-final.json").read_text())
app = json.loads((HERE / "scroll-app.json").read_text())
soak = json.loads((HERE / "scroll-soak.json").read_text(encoding="utf-8-sig"))
results = [r for r in base["results"] if r["scenario"] != "tree30"] + tables["results"] + app["results"]
labels = {"idle": "Idle scroll controller", "canvas30": "180-row page, normal wheel",
          "canvas120": "180-row page, rapid input (120 requested/sec)",
          "canvas240": "180-row page, rapid input (240 requested/sec)",
          "tree30": "10,000-row table", "text30": "20,000-line editor", "edge": "Wheel at page boundary",
          "app-lunar-idle": "Lunar Studio: idle", "app-lunar-scroll": "Lunar Studio: scrolling",
          "app-vice-idle": "Vice City Nights: idle", "app-vice-scroll": "Vice City Nights: scrolling"}

def median(scenario, mode, key):
    return statistics.median(r[key] for r in results if r["scenario"] == scenario and r["mode"] == mode)

lines = ["# Smooth scrolling performance report", "",
         "Measured locally on Windows, AMD Ryzen 7 7800X3D (8 cores / 16 logical CPUs), Python 3.13.14, Tk 8.6.", "",
         "Baseline: upstream v0.1.8 (`eeccd80a58debceb334d0fadc7e6c3403303c839`). "
         "Each result below is the median of three fresh-process runs with 4 seconds of input plus 0.6 seconds to settle. "
         "Baseline/smooth order alternates between repetitions. CPU is process CPU time divided by elapsed time.", "",
         "## CPU measurements", "",
         "Percentages below are **of one logical CPU**. Divide by 16 for the fraction of this machine's total CPU capacity. "
         "They include Tk rendering and measurement callbacks, not just animation math.", "",
         "| Scenario | v0.1.8 | Smooth | Added percentage points |",
         "|---|---:|---:|---:|"]
for scenario, label in labels.items():
    before = median(scenario, "baseline", "cpu_one_core_pct")
    after = median(scenario, "smooth", "cpu_one_core_pct")
    lines.append(f"| {label} | {before:.2f}% | {after:.2f}% | {after-before:+.2f} |")

smooth = [r for r in results if r["mode"] == "smooth"]
before_table = statistics.median(r["cpu_one_core_pct"] for r in base["results"] if r["scenario"] == "tree30" and r["mode"] == "smooth")
after_table = median("tree30", "smooth", "cpu_one_core_pct")
lines += ["", "## Findings and fixes", "",
          "- Rapid input originally cancelled and rescheduled every frame, preventing movement during sustained trackpad events. "
          "Input now updates the target while preserving the scheduled frame. There is at most one pending frame per scrolling widget.",
          "- Outward input at an already-reached boundary no longer schedules a redundant frame.",
          f"- Native tables now use a 32ms animation interval; pages and text retain 16ms. The large-table median fell from "
          f"{before_table:.2f}% to {after_table:.2f}% of one CPU ({(1-after_table/before_table)*100:.0f}% reduction). "
          "The easing time remains the same. Tables still move in whole rows.",
          "- Idle controller runs produced zero animation ticks. All synthetic runs settled with no animation timers remaining. "
          "The full application retains its pre-existing housekeeping timers.",
          "- 64 regression tests pass, including 100 page replacements with weak-reference checks for released widgets, "
          "1,000 input events with one pending frame, cancellation when hidden/destroyed, and fast-input responsiveness.",
          f"- Across the repeated smooth runs, maximum observed positive end-minus-start process RSS was "
          f"{max(0, max(r['rss_end_mb']-r['rss_start_mb'] for r in smooth)):.2f} MiB. "
          "RSS includes Python/Tk caches and OS working-set changes; this is not proof of zero memory allocation.",
          "", "## Sustained run", "",
          f"A 30-second rapid-input run with the normal Windows timer configuration delivered {soak['events']} wheel events, "
          f"recorded {soak['moves_during_input']} position changes during input and {soak['ticks']} animation ticks. "
          f"CPU: {soak['cpu_one_core_pct']:.2f}% of one CPU. End-minus-start RSS: "
          f"{soak['rss_end_mb']-soak['rss_start_mb']:+.2f} MiB. Remaining animations: {soak['remaining_animations']}. "
          f"Remaining timers: {soak['pending_timers']}. Callback errors: {len(soak['errors'])}.",
          "", "## Responsiveness and limits", "",
          "| Scenario | Smooth median event-handler p95 | Smooth median heartbeat interval p95 |",
          "|---|---:|---:|"]
for scenario in ("canvas30", "canvas120", "canvas240", "tree30", "text30", "app-lunar-scroll", "app-vice-scroll"):
    lines.append(f"| {labels[scenario]} | {median(scenario,'smooth','event_p95_ms'):.3f} ms | "
                 f"{median(scenario,'smooth','heartbeat_p95_ms'):.2f} ms |")
lines += ["", "Heartbeat intervals measure event-loop responsiveness, not displayed FPS or input-to-photon latency.", "",
          "- Windows were mapped offscreen. These tests exercise Tk layout/redrawing, but do not measure desktop compositor/GPU "
          "cost, power consumption, or effects on a running game benchmark. No game or benchmark workload was launched.",
          "- Repeated runs request 1ms Windows timer resolution to stress frequent input and drawing consistently. "
          "The sustained run uses the normal timer configuration. Requested input rates are not guaranteed delivery rates; "
          "raw files contain delivered event counts.",
          "- Rapid-input baseline canvases truncate small deltas and often do not move, whereas smooth scrolling does. "
          "Those stress comparisons include the cost of newly supported motion and are not equivalent rendered workloads.",
          "- Full-app runs use temporary custom-kit profiles, disabled launcher animation/auto-update, and stubbed worker-thread "
          "startup to isolate UI cost and avoid networking or hardware scans. They do not use or change the user's saved profile.",
          "- CPU scheduling and background machine load vary. These are local measurements, not cross-hardware guarantees.",
          "", "## Reproduction", "", "```powershell",
          "python -m unittest discover -s tests",
          "python tests/scroll_performance.py --seconds 4 --repeats 3",
          "python tests/scroll_performance.py --suite app --seconds 4 --repeats 3 --output artifacts/scroll-app.json",
          "python tests/scroll_performance.py --worker smooth --scenario canvas120 --seconds 30 --native-timers",
          "```", "", "Raw data: scroll-performance.json (before table rate adjustment), scroll-tables-final.json, "
          "scroll-app.json, scroll-soak.json. scroll-before.json is the exploratory pre-fix run, whose observer/timer settings "
          "differ; its CPU values are not directly comparable to the repeated runs."]
(HERE / "SCROLL-PERFORMANCE.md").write_text("\n".join(lines) + "\n", encoding="utf-8")

html = ['<!doctype html><html><head><meta charset="utf-8"><style>body{font-family:var(--font-sans);color:var(--foreground)} .row{margin:16px 0} '
        '.bar{height:14px;min-width:1px;border-radius:3px} .line{display:flex;align-items:center;gap:8px;margin:5px 0} '
        '.track{width:72%;flex-shrink:0} small{color:var(--muted-foreground)} </style></head><body>',
        '<p><strong>CPU while scrolling</strong> <small>Median of 3 runs · % of one logical CPU</small></p>',
        '<p><small>Upper bar: v0.1.8 · Lower bar: optimized smooth scrolling. This PC has 16 logical CPUs.</small></p>']
for scenario in ("app-lunar-scroll", "app-vice-scroll", "canvas30", "tree30", "text30"):
    html.append(f'<div class="row">{labels[scenario]}')
    for mode, color in (("baseline", "var(--chart-1)"), ("smooth", "var(--chart-2)")):
        value = median(scenario, mode, "cpu_one_core_pct")
        html.append(f'<div class="line"><div class="track"><div class="bar" style="width:{value/25*100:.1f}%;'
                    f'background:{color}"></div></div><span>{value:.2f}%</span></div>')
    html.append('</div>')
html.append('<small>Offscreen Tk rendering; excludes GPU/compositor and game FPS. Idle scrolling controller: zero animation callbacks.</small>')
(HERE / "scroll-performance.html").write_text("".join(html) + "</body></html>", encoding="utf-8")
print(HERE / "SCROLL-PERFORMANCE.md")
