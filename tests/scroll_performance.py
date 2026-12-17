"""Reproducible fresh-process Tk scrolling benchmark; no user profile or network.

Run: python tests/scroll_performance.py --output artifacts/scroll-performance.json
CPU percent is percent of ONE logical CPU, not total machine capacity.
Windows are mapped offscreen: Tk rendering is included, compositor/GPU cost is not.
"""
import argparse
import ast
import ctypes
from contextlib import ExitStack
import gc
import json
import os
import platform
import subprocess
import sys
import tempfile
import threading
import time
import tkinter as tk
from pathlib import Path
from tkinter import ttk
from types import SimpleNamespace, ModuleType
from unittest import mock

import psutil

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from bench_scroll import SmoothScrolling


def percentile(values, fraction):
    return sorted(values)[min(len(values) - 1, int(len(values) * fraction))] if values else 0


def worker(mode, scenario, seconds, native_timers=False):
    if sys.platform == "win32" and not native_timers:
        ctypes.windll.winmm.timeBeginPeriod(1)
    stack = ExitStack()
    is_app = scenario.startswith("app-")
    idle = scenario.endswith("idle")
    if is_app:
        import bench_core as core
        profile = stack.enter_context(tempfile.TemporaryDirectory())
        stack.enter_context(mock.patch.object(core, "DATA", Path(profile)))
        stack.enter_context(mock.patch.object(threading.Thread, "start", lambda self: None))
        state = {"active": 0, "projects": [core.create_custom_kit("Performance fixture")],
                 "theme": "Lunar Studio" if "lunar" in scenario else "Vice City Nights",
                 "animate_launcher": False, "auto_update": False}
        core.write_json(core.DATA / "projects.json", state)
        if mode == "baseline":
            source = subprocess.check_output(["git", "show", "v0.1.8:benchdesk.py"], cwd=ROOT, text=True)
            desk = ModuleType("baseline_desk")
            sys.modules[desk.__name__] = desk
            exec(compile(source, "v0.1.8:benchdesk.py", "exec"), desk.__dict__)
        else:
            import benchdesk as desk
        root = desk.Studio()
        root.geometry("980x720+20000+20000")
    else:
        root = tk.Tk()
        root.geometry("900x650+20000+20000")
    errors = []
    root.report_callback_exception = lambda *args: errors.append(str(args))
    controller = (root.smooth_scrolling if is_app else SmoothScrolling(root)) if mode == "smooth" else None
    tick_times = []
    if controller:
        original_tick = controller.tick
        def measured_tick(widget):
            tick_times.append(time.perf_counter())
            original_tick(widget)
        controller.tick = measured_tick
    if is_app:
        widget = root.home_canvas
        event_target = widget
    elif scenario.startswith("tree"):
        widget = ttk.Treeview(root)
        for i in range(10000):
            widget.insert("", "end", text=f"Result {i}: 144.50 FPS")
        event_target = widget
    elif scenario.startswith("text"):
        widget = tk.Text(root, wrap="none")
        widget.insert("1.0", "benchmark setting = value # configuration\n" * 20000)
        event_target = widget
    else:
        widget = tk.Canvas(root, highlightthickness=0, yscrollincrement=0 if controller else 24)
        widget.smooth_scroll = True
        content = tk.Frame(widget)
        for i in range(180):
            row = tk.Frame(content)
            row.pack(fill="x")
            tk.Label(row, text=f"Build {i:04}: Benchmark source", width=45, anchor="w").pack(side="left")
            ttk.Button(row, text="Download").pack(side="right")
        widget.create_window(0, 0, window=content, anchor="nw")
        event_target = widget
        root.update()
        widget.configure(scrollregion=widget.bbox("all"))
        if not controller:
            source = subprocess.check_output(["git", "show", "v0.1.8:benchdesk.py"], cwd=ROOT, text=True)
            studio = next(n for n in ast.parse(source).body if isinstance(n, ast.ClassDef) and n.name == "Studio")
            method = next(n for n in studio.body if isinstance(n, ast.FunctionDef) and n.name == "scroll_page")
            namespace = {}
            exec(compile(ast.Module(body=[method], type_ignores=[]), "v0.1.8:scroll_page", "exec"), namespace)
            context = SimpleNamespace(home_canvas=widget)
            root.bind("<MouseWheel>", lambda e: namespace["scroll_page"](context, e), add="+")
    if not is_app:
        widget.pack(fill="both", expand=True)
    root.update()
    widget.yview_moveto(0.4 if scenario != "edge" else 0)
    root.after(300, root.quit)
    root.mainloop()
    gc.collect()
    process = psutil.Process()
    rss_start = process.memory_info().rss
    cpu_start = time.process_time()
    start = time.perf_counter()
    heartbeat = []
    last_beat = start
    event_count = 0
    during_moves = 0
    last_position = widget.yview()[0]
    event_times = []
    rate = 240 if scenario == "canvas240" else 120 if scenario == "canvas120" else 30
    interval = max(1, round(1000 / rate))
    def beat():
        nonlocal last_beat, during_moves, last_position
        now = time.perf_counter()
        heartbeat.append((now - last_beat) * 1000)
        last_beat = now
        position = widget.yview()[0]
        if position != last_position and now - start < seconds:
            during_moves += 1
        last_position = position
        if now - start < seconds + 0.5:
            root.after(16, beat)
    def send():
        nonlocal event_count
        elapsed = time.perf_counter() - start
        if elapsed >= seconds:
            return
        direction = 1 if scenario == "edge" else (-1 if int(elapsed) % 2 == 0 else 1)
        delta = direction * (30 if rate > 30 else 120)
        before = time.perf_counter()
        event_target.event_generate("<MouseWheel>", delta=delta)
        event_times.append((time.perf_counter() - before) * 1000)
        event_count += 1
        root.after(interval, send)
    if not idle:
        root.after(16, beat)
    if not idle:
        root.after(0, send)
    root.after(int((seconds + 0.6) * 1000), root.quit)
    root.mainloop()
    wall = time.perf_counter() - start
    cpu = time.process_time() - cpu_start
    gc.collect()
    result = {"mode": mode, "scenario": scenario, "wall_s": wall,
              "cpu_ms": cpu * 1000, "cpu_one_core_pct": cpu / wall * 100,
              "rss_start_mb": rss_start / 1048576, "rss_end_mb": process.memory_info().rss / 1048576,
              "events": event_count,
              "event_p95_ms": percentile(event_times, .95),
              "heartbeat_p95_ms": percentile(heartbeat, .95), "heartbeat_max_ms": max(heartbeat, default=0),
              "ticks": len(tick_times), "moves_during_input": during_moves,
              "tick_gap_p95_ms": percentile([(b - a) * 1000 for a, b in zip(tick_times, tick_times[1:])], .95),
              "remaining_animations": len(controller.animations) if controller else 0,
              "pending_timers": len(root.tk.call("after", "info")), "errors": errors}
    root.destroy()
    stack.close()
    if sys.platform == "win32" and not native_timers:
        ctypes.windll.winmm.timeEndPeriod(1)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--worker", choices=["baseline", "smooth"])
    parser.add_argument("--scenario", default="canvas30")
    parser.add_argument("--seconds", type=float, default=3)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--output", default="artifacts/scroll-performance.json")
    parser.add_argument("--suite", choices=["widgets", "app", "tables"], default="widgets")
    parser.add_argument("--native-timers", action="store_true", help="Do not request 1ms Windows timer resolution")
    args = parser.parse_args()
    if args.worker:
        print(json.dumps(worker(args.worker, args.scenario, args.seconds, args.native_timers)))
        return
    results = []
    scenarios = {"app": ("app-lunar-idle", "app-lunar-scroll", "app-vice-idle", "app-vice-scroll"),
                 "tables": ("tree30",),
                 "widgets": ("idle", "canvas30", "canvas120", "canvas240", "tree30", "text30", "edge")}[args.suite]
    for repeat in range(args.repeats):
        for scenario in scenarios:
            for mode in (("baseline", "smooth") if repeat % 2 == 0 else ("smooth", "baseline")):
                command = [sys.executable, __file__, "--worker", mode,
                           "--scenario", scenario, "--seconds", str(args.seconds)]
                if args.native_timers:
                    command.append("--native-timers")
                raw = subprocess.check_output(command, text=True)
                result = json.loads(raw)
                result["repeat"] = repeat
                results.append(result)
                print(f"{repeat + 1} {scenario:10} {mode:8} CPU={result['cpu_one_core_pct']:.2f}% "
                      f"moves={result['moves_during_input']} ticks={result['ticks']}", flush=True)
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps({"python": sys.version, "os": platform.platform(),
                                 "logical_cpus": os.cpu_count(), "tk": tk.TkVersion,
                                 "seconds": args.seconds, "timer_resolution_requested_ms": None if args.native_timers else 1,
                                 "offscreen": True, "results": results}, indent=2))
    print(output.resolve())


if __name__ == "__main__":
    main()
