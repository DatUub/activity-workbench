# Smooth scrolling performance report

Measured locally on Windows, AMD Ryzen 7 7800X3D (8 cores / 16 logical CPUs), Python 3.13.14, Tk 8.6.

Baseline: upstream v0.1.8 (`eeccd80a58debceb334d0fadc7e6c3403303c839`). Each result below is the median of three fresh-process runs with 4 seconds of input plus 0.6 seconds to settle. Baseline/smooth order alternates between repetitions. CPU is process CPU time divided by elapsed time.

## CPU measurements

Percentages below are **of one logical CPU**. Divide by 16 for the fraction of this machine's total CPU capacity. They include Tk rendering and measurement callbacks, not just animation math.

| Scenario | v0.1.8 | Smooth | Added percentage points |
|---|---:|---:|---:|
| Idle scroll controller | 0.00% | 0.00% | +0.00 |
| 180-row page, normal wheel | 5.09% | 5.43% | +0.34 |
| 180-row page, rapid input (120 requested/sec) | 7.47% | 9.85% | +2.38 |
| 180-row page, rapid input (240 requested/sec) | 11.55% | 14.94% | +3.40 |
| 10,000-row table | 16.64% | 19.02% | +2.38 |
| 20,000-line editor | 14.95% | 18.00% | +3.06 |
| Wheel at page boundary | 3.40% | 3.40% | -0.00 |
| Lunar Studio: idle | 0.34% | 0.68% | +0.34 |
| Lunar Studio: scrolling | 3.06% | 6.45% | +3.40 |
| Vice City Nights: idle | 0.34% | 0.68% | +0.34 |
| Vice City Nights: scrolling | 4.08% | 7.47% | +3.40 |

## Findings and fixes

- Rapid input originally cancelled and rescheduled every frame, preventing movement during sustained trackpad events. Input now updates the target while preserving the scheduled frame. There is at most one pending frame per scrolling widget.
- Outward input at an already-reached boundary no longer schedules a redundant frame.
- Native tables now use a 32ms animation interval; pages and text retain 16ms. The large-table median fell from 35.33% to 19.02% of one CPU (46% reduction). The easing time remains the same. Tables still move in whole rows.
- Idle controller runs produced zero animation ticks. All synthetic runs settled with no animation timers remaining. The full application retains its pre-existing housekeeping timers.
- 64 regression tests pass, including 100 page replacements with weak-reference checks for released widgets, 1,000 input events with one pending frame, cancellation when hidden/destroyed, and fast-input responsiveness.
- Across the repeated smooth runs, maximum observed positive end-minus-start process RSS was 0.00 MiB. RSS includes Python/Tk caches and OS working-set changes; this is not proof of zero memory allocation.

## Sustained run

A 30-second rapid-input run with the normal Windows timer configuration delivered 1972 wheel events, recorded 1388 position changes during input and 1401 animation ticks. CPU: 5.67% of one CPU. End-minus-start RSS: -0.51 MiB. Remaining animations: 0. Remaining timers: 0. Callback errors: 0.

## Responsiveness and limits

| Scenario | Smooth median event-handler p95 | Smooth median heartbeat interval p95 |
|---|---:|---:|
| 180-row page, normal wheel | 0.091 ms | 16.83 ms |
| 180-row page, rapid input (120 requested/sec) | 0.086 ms | 16.89 ms |
| 180-row page, rapid input (240 requested/sec) | 0.085 ms | 16.93 ms |
| 10,000-row table | 0.103 ms | 16.94 ms |
| 20,000-line editor | 0.099 ms | 16.69 ms |
| Lunar Studio: scrolling | 0.091 ms | 16.74 ms |
| Vice City Nights: scrolling | 0.096 ms | 16.85 ms |

Heartbeat intervals measure event-loop responsiveness, not displayed FPS or input-to-photon latency.

- Windows were mapped offscreen. These tests exercise Tk layout/redrawing, but do not measure desktop compositor/GPU cost, power consumption, or effects on a running game benchmark. No game or benchmark workload was launched.
- Repeated runs request 1ms Windows timer resolution to stress frequent input and drawing consistently. The sustained run uses the normal timer configuration. Requested input rates are not guaranteed delivery rates; raw files contain delivered event counts.
- Rapid-input baseline canvases truncate small deltas and often do not move, whereas smooth scrolling does. Those stress comparisons include the cost of newly supported motion and are not equivalent rendered workloads.
- Full-app runs use temporary custom-kit profiles, disabled launcher animation/auto-update, and stubbed worker-thread startup to isolate UI cost and avoid networking or hardware scans. They do not use or change the user's saved profile.
- CPU scheduling and background machine load vary. These are local measurements, not cross-hardware guarantees.

## Reproduction

```powershell
python -m unittest discover -s tests
python tests/scroll_performance.py --seconds 4 --repeats 3
python tests/scroll_performance.py --suite app --seconds 4 --repeats 3 --output artifacts/scroll-app.json
python tests/scroll_performance.py --worker smooth --scenario canvas120 --seconds 30 --native-timers
```

Raw data: scroll-performance.json (before table rate adjustment), scroll-tables-final.json, scroll-app.json, scroll-soak.json. scroll-before.json is the exploratory pre-fix run, whose observer/timer settings differ; its CPU values are not directly comparable to the repeated runs.
