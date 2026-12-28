import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

import summarize_latency as report


def write_jsonl(path: Path, rows: list[object], extra: str = "") -> None:
    text = "\n".join(json.dumps(row, ensure_ascii=False) if not isinstance(row, str) else row for row in rows)
    path.write_text(text + "\n" + extra, encoding="utf-8")


class PercentileTests(unittest.TestCase):
    def test_percentiles_use_linear_interpolation(self):
        values = [30, 0, 20, 10]
        self.assertEqual(report.percentile(values, 0), 0)
        self.assertEqual(report.percentile(values, 50), 15)
        self.assertEqual(report.percentile(values, 95), 28.5)
        self.assertEqual(report.percentile(values, 100), 30)
        self.assertEqual(values, [30, 0, 20, 10], "input order is not changed")

    def test_empty_and_invalid_percentiles(self):
        self.assertIsNone(report.percentile([], 50))
        with self.assertRaises(ValueError):
            report.percentile([1], 101)


class SummaryTests(unittest.TestCase):
    def test_missing_and_invalid_timing_fields_are_ignored(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "run-20261228-120000-1.jsonl"
            write_jsonl(
                path,
                [
                    {"ev": "answered", "id": 1, "ms": 120, "usage": {"encoded_ms": 30, "headers_ms": None}},
                    {"ev": "answered", "id": 2, "ms": "slow", "usage": {"encoded_ms": True, "headers_ms": -1}},
                    {"ev": "answered", "id": 3},
                    {"ev": "step", "started_ago": 0, "acted_ago": 15},
                    {"ev": "call", "id": 7, "ms": 44},
                    {"ev": "call", "id": 7, "ms": 32},
                    {"ev": "call", "id": 8, "ms": 50},
                ],
            )
            result = report.summarize([path])
        self.assertEqual(result["records"], 7)
        self.assertEqual(result["timings"]["request_ms"], {"count": 1, "min": 120, "p50": 120, "p95": 120, "max": 120})
        self.assertEqual(result["timings"]["encoded_ms"]["count"], 1)
        self.assertEqual(result["timings"]["encoded_ms"]["p50"], 30)
        self.assertEqual(result["timings"]["headers_ms"], {"count": 0, "min": None, "p50": None, "p95": None, "max": None})
        self.assertEqual(result["timings"]["step_ms"]["min"], 0)
        self.assertEqual(result["timings"]["first_action_ms"], {"count": 2, "min": 32, "p50": 41, "p95": 49.1, "max": 50})

    def test_bad_lines_are_counted_and_skipped(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "run-20261228-120001-2.jsonl"
            write_jsonl(
                path,
                [
                    {"ev": "ask", "why": "speech"},
                    "{not json",
                    "[1, 2, 3]",
                    {"ev": "ask_failed", "ms": 100},
                ],
                extra="\n",
            )
            result = report.summarize([path])
        self.assertEqual(result["records"], 2)
        self.assertEqual(result["malformed_lines"], 3, "bad JSON, a non-object, and the blank line")
        self.assertEqual(result["requests"], {"total": 1, "by_why": {"speech": 1}})
        self.assertEqual(result["ask_failed"], 1)

    def test_directory_aggregates_run_files_only(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            write_jsonl(
                root / "run-20261228-120000-10.jsonl",
                [
                    {"ev": "ask", "why": "speech"},
                    {"ev": "answered", "id": 1, "ms": 200, "usage": {"encoded_ms": 40, "headers_ms": 80, "cache_hits": 0, "cache_misses": 1}},
                    {"ev": "call", "id": 1, "ms": 130},
                    {"ev": "step", "started_ago": 25, "acted_ago": 10},
                    {"ev": "picture_outdated", "stable_ms": 510, "retry_ms": 250},
                ],
            )
            write_jsonl(
                root / "run-20261228-120000-10.2.jsonl",
                [
                    {"ev": "ask", "why": "retry"},
                    {"ev": "ask", "why": "quick"},
                    {"ev": "answered", "id": 1, "ms": 400, "usage": {"encoded_ms": 80, "headers_ms": 120, "cache_hits": 1, "cache_misses": 0, "cache_evictions": 2}},
                    {"ev": "call", "id": 1, "ms": 90},
                    {"ev": "ask_failed", "ms": 400, "error": "secret error text"},
                ],
            )
            write_jsonl(root / "costs.jsonl", [{"ev": "ask", "why": "ignored"}])
            files = report.discover_files([root, root / "run-20261228-120000-10.jsonl"])
            result = report.summarize(files)

        self.assertEqual([path.name for path in files], ["run-20261228-120000-10.2.jsonl", "run-20261228-120000-10.jsonl"])
        self.assertEqual(result["records"], 10)
        self.assertEqual(result["requests"], {"total": 3, "by_why": {"quick": 1, "retry": 1, "speech": 1}})
        self.assertEqual(result["picture_outdated"], 1)
        self.assertEqual(result["ask_failed"], 1)
        self.assertEqual(result["retries"], 1)
        self.assertEqual(result["cache"], {"hits": 1, "misses": 1, "evictions": 2})
        self.assertEqual(result["timings"]["request_ms"], {"count": 2, "min": 200, "p50": 300, "p95": 390, "max": 400})
        self.assertEqual(result["timings"]["encoded_ms"], {"count": 2, "min": 40, "p50": 60, "p95": 78, "max": 80})
        self.assertEqual(result["timings"]["first_action_ms"], {"count": 2, "min": 90, "p50": 110, "p95": 128, "max": 130})
        self.assertEqual(result["timings"]["step_ms"]["count"], 1)
        self.assertEqual(result["timings"]["ask_failed_ms"]["max"], 400)

    def test_cli_table_is_stable_and_omits_private_content(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            write_jsonl(
                root / "run-20261228-120002-3.jsonl",
                [
                    {"ev": "ask", "why": "speech", "text": "private transcript"},
                    {"ev": "ask_failed", "error": "sk-secret", "image_url": "data:image/jpeg;base64,AAAA"},
                ],
            )
            output = io.StringIO()
            with redirect_stdout(output):
                status = report.main(["--json", str(root)])
            data = json.loads(output.getvalue())
            table = report.render(report.summarize([root / "run-20261228-120002-3.jsonl"]))

        self.assertEqual(status, 0)
        self.assertEqual(data["requests"]["by_why"], {"speech": 1})
        self.assertNotIn("private transcript", table)
        self.assertNotIn("sk-secret", table)
        self.assertNotIn("data:image", table)
        self.assertIn("Requests by why:", table)
        self.assertIn("Timings (ms):", table)
        self.assertIn("encoded_ms", table)
        self.assertIn("first_action_ms", table)


if __name__ == "__main__":
    unittest.main()
