#!/usr/bin/env python3
"""Summarize Auralis JSONL run logs without exposing transcript or image data."""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from collections import Counter
from pathlib import Path
from typing import Any, Iterable, Sequence


# Names follow the JSONL fields so the report can be checked directly against a run.
TIMING_PATHS: tuple[tuple[str, str, tuple[str, ...]], ...] = (
    ("request_ms", "answered", ("ms",)),
    ("encoded_ms", "answered", ("usage", "encoded_ms")),
    ("headers_ms", "answered", ("usage", "headers_ms")),
    ("server_ms", "answered", ("usage", "server_ms")),
    ("ask_failed_ms", "ask_failed", ("ms",)),
    ("misread_ms", "misread", ("ms",)),
    ("step_ms", "step", ("started_ago",)),
    ("step_settle_ms", "step", ("acted_ago",)),
    ("last_word_to_step_ms", "step", ("after_last_word",)),
    ("speech_end_ms", "heard", ("end_ms",)),
    ("marks_after_ms", "marks_followed", ("after_ms",)),
    ("picture_stable_ms", "picture_outdated", ("stable_ms",)),
    ("picture_retry_ms", "picture_outdated", ("retry_ms",)),
    ("confirm_wait_ms", "confirm_answer", ("ms",)),
)


def percentile(values: Sequence[float], q: float) -> float | None:
    """Return the linearly interpolated q-th percentile (0..100), or None."""
    if not values:
        return None
    if not 0 <= q <= 100:
        raise ValueError("percentile must be between 0 and 100")
    ordered = sorted(float(value) for value in values)
    position = (len(ordered) - 1) * q / 100
    lower = math.floor(position)
    upper = math.ceil(position)
    if lower == upper:
        result = ordered[lower]
    else:
        share = position - lower
        result = ordered[lower] + (ordered[upper] - ordered[lower]) * share
    # Keep machine-readable output stable despite binary floating-point tails.
    return round(result, 6)


def _duration(value: Any) -> float | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    number = float(value)
    if not math.isfinite(number) or number < 0:
        return None
    return number


def _field(record: dict[str, Any], path: Sequence[str]) -> Any:
    current: Any = record
    for key in path:
        if not isinstance(current, dict):
            return None
        current = current.get(key)
    return current


def discover_files(paths: Iterable[str | os.PathLike[str]]) -> list[Path]:
    """Resolve explicit files and discover run-*.jsonl files in directories."""
    found: list[Path] = []
    seen: set[str] = set()
    for raw in paths:
        path = Path(raw)
        if path.is_dir():
            candidates = sorted(
                (entry for entry in path.glob("run-*.jsonl") if entry.is_file()),
                key=lambda entry: entry.name,
            )
        elif path.is_file():
            candidates = [path]
        else:
            raise FileNotFoundError(f"log path does not exist: {path}")
        for candidate in candidates:
            identity = os.path.normcase(str(candidate.resolve()))
            if identity not in seen:
                seen.add(identity)
                found.append(candidate)
    return found


def _stats(values: list[float]) -> dict[str, int | float | None]:
    p50 = percentile(values, 50)
    p95 = percentile(values, 95)
    return {
        "count": len(values),
        "min": min(values) if values else None,
        "p50": p50,
        "p95": p95,
        "max": max(values) if values else None,
    }


def summarize(files: Sequence[Path]) -> dict[str, Any]:
    """Read files and return a stable, aggregate-only latency report."""
    requests = Counter()
    picture_outdated = 0
    ask_failed = 0
    retries = 0
    records = 0
    malformed = 0
    cache_hits = 0
    cache_misses = 0
    cache_evictions = 0
    timings: dict[str, list[float]] = {name: [] for name, _, _ in TIMING_PATHS}
    timings["first_action_ms"] = []

    for path in files:
        first_actions: dict[str, float] = {}
        with path.open("r", encoding="utf-8", errors="replace") as stream:
            for line in stream:
                try:
                    record = json.loads(line)
                except (json.JSONDecodeError, UnicodeDecodeError):
                    malformed += 1
                    continue
                if not isinstance(record, dict):
                    malformed += 1
                    continue
                records += 1
                event = record.get("ev")
                if event == "ask":
                    why = record.get("why")
                    requests[why if isinstance(why, str) and why else "<missing>"] += 1
                    if why == "retry":
                        retries += 1
                elif event == "picture_outdated":
                    picture_outdated += 1
                elif event == "ask_failed":
                    ask_failed += 1

                if event == "answered" and isinstance(record.get("usage"), dict):
                    usage = record["usage"]
                    cache_hits += _counter(usage.get("cache_hits"))
                    cache_misses += _counter(usage.get("cache_misses"))
                    cache_evictions += _counter(usage.get("cache_evictions"))

                if event == "call":
                    action_ms = _duration(record.get("ms"))
                    if action_ms is not None:
                        request_id = record.get("id")
                        if isinstance(request_id, (str, int)) and not isinstance(request_id, bool):
                            key = f"{type(request_id).__name__}:{request_id}"
                            previous = first_actions.get(key)
                            first_actions[key] = action_ms if previous is None else min(previous, action_ms)
                        else:
                            timings["first_action_ms"].append(action_ms)

                for name, wanted_event, field_path in TIMING_PATHS:
                    if event != wanted_event:
                        continue
                    value = _duration(_field(record, field_path))
                    if value is not None:
                        timings[name].append(value)
        timings["first_action_ms"].extend(first_actions.values())

    return {
        "files": [str(path) for path in files],
        "records": records,
        "malformed_lines": malformed,
        "requests": {
            "total": sum(requests.values()),
            "by_why": dict(sorted(requests.items())),
        },
        "picture_outdated": picture_outdated,
        "ask_failed": ask_failed,
        "retries": retries,
        "cache": {
            "hits": cache_hits,
            "misses": cache_misses,
            "evictions": cache_evictions,
        },
        "timings": {name: _stats(values) for name, values in timings.items()},
    }


def _counter(value: Any) -> int:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return 0
    if not math.isfinite(float(value)) or value < 0:
        return 0
    return int(value)


def _format_number(value: int | float | None) -> str:
    return "-" if value is None else f"{value:.1f}"


def render(report: dict[str, Any]) -> str:
    """Render the aggregate report as a compact, stable text table."""
    lines = [
        f"Files: {len(report['files'])}",
        f"Records: {report['records']} (malformed: {report['malformed_lines']})",
        f"Requests: {report['requests']['total']}",
        f"picture_outdated: {report['picture_outdated']}",
        f"ask_failed: {report['ask_failed']}",
        f"retries: {report['retries']}",
        (
            "cache: "
            f"hits={report['cache']['hits']} "
            f"misses={report['cache']['misses']} "
            f"evictions={report['cache']['evictions']}"
        ),
        "",
        "Requests by why:",
    ]
    by_why = report["requests"]["by_why"]
    if by_why:
        width = max(len(why) for why in by_why)
        lines.extend(f"  {why:<{width}}  {count}" for why, count in by_why.items())
    else:
        lines.append("  (none)")

    lines.extend(
        [
            "",
            "Timings (ms):",
            "  metric                 count       min       p50       p95       max",
        ]
    )
    for name, stats in report["timings"].items():
        lines.append(
            f"  {name:<22} {stats['count']:>5}"
            f" {_format_number(stats['min']):>9}"
            f" {_format_number(stats['p50']):>9}"
            f" {_format_number(stats['p95']):>9}"
            f" {_format_number(stats['max']):>9}"
        )
    return "\n".join(lines)


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="+", help="run-*.jsonl files or directories containing them")
    parser.add_argument("--json", action="store_true", help="emit the aggregate report as JSON")
    args = parser.parse_args(argv)
    try:
        files = discover_files(args.paths)
        report = summarize(files)
    except OSError as error:
        print(f"summarize_latency: {error}", file=sys.stderr)
        return 2
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        print(render(report))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
