"""Fast checks for the benchmark runner, without a Rust build, Git network or real profile."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import measure


class Runner(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.options = SimpleNamespace(mode="cases", match=[], include=[], history=None,
                                       runs=1, trace_git=False)
        self.inventory = {"client": (self.root, "test-client")}
        self.cases = [("client/check", self.root, ["test-client", "--exact", "check"])]

    def test_scale_rebase_pages_and_older_baseline(self):
        source = self.root / "core/src/review/rebase.rs"
        source.parent.mkdir(parents=True)
        for method in ["rebase_page", "rebase_preview"]:
            source.write_text(f"pub fn {method}(", encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()):
                probe = measure.scale_probe(self.root)
            self.assertIn(f"repo.{method}(", probe)
            self.assertEqual("RebasePreview::default()" in probe, method == "rebase_page")
            self.assertIn("for limit in [32, 64, 96]", probe)
            self.assertIn("page(limit).unwrap()", probe)

    def test_workspace_scale_and_older_inputs(self):
        source = measure.HERE.parents[3]
        workspace, _ = measure.stage("scale", self.root, source)
        assets = ("LICENSE", "tools/install-difftastic.ps1")
        for path in assets:
            self.assertEqual((workspace / path).read_bytes(), (source / path).read_bytes())
        probe = Path("desktop/src/tests/scale_benchmark/integrations.rs")
        self.assertIn('ui.wait_for_operation("Automatic fetch");', (workspace / probe).read_text(encoding="utf-8"))

        # Model a baseline before those assets and the operation label existed.
        old, _ = measure.stage("steps", self.root / "old", source, actions={})
        for path in assets:
            (old / path).unlink()
        tests = old / "desktop/src/tests.rs"
        tests.write_text("fn wait_for_operation(&mut self) {}\n", encoding="utf-8")
        baseline, _ = measure.stage("scale", self.root / "comparison", old, baseline=True)
        self.assertIn("ui.wait_for_operation();", (baseline / probe).read_text(encoding="utf-8"))

    def test_workspace_steps(self):
        actions = measure.steps.selected([])
        source = measure.HERE.parents[3]
        workspace, _ = measure.stage("steps", self.root, source, actions=actions)
        spans = json.loads((self.root / "steps.json").read_text(encoding="utf-8"))
        self.assertEqual(spans.keys(), actions.keys())
        for case, step in actions.items():
            with self.subTest(case=case):
                text = (workspace / step.file).read_text(encoding="utf-8")
                self.assertEqual(text.count(f'METRIC {step.metric} '), 1)
                self.assertEqual(spans[case]["last"] - spans[case]["first"] + 1, step.count)

    def test_isolation(self):
        with patch.dict(os.environ, {"GIT_DIR": "unrelated", "GIT_TRACE2_EVENT": "real",
                                     "LUXOGIT_UPDATE_KEY": "unused"}):
            env = measure.environment(self.root)
        for key in ("GIT_DIR", "GIT_TRACE2_EVENT", "LUXOGIT_UPDATE_KEY"):
            self.assertNotIn(key, env)
        self.assertEqual(env["GIT_ALLOW_PROTOCOL"], "file")
        self.assertEqual(env["GIT_TERMINAL_PROMPT"], "0")
        self.assertEqual(env["GIT_CONFIG_NOSYSTEM"], "1")
        self.assertEqual(Path(env["GIT_CONFIG_GLOBAL"]).parent, self.root / "profile")
        with self.assertRaises(FileExistsError):
            measure.environment(self.root)

    def test_missing_selector_and_wrong_binary(self):
        with patch.object(measure, "output", side_effect=["check: test\nmanual: test", "manual: test"]):
            cases, skipped = measure.inventory(self.inventory, {}, self.options)
        self.assertEqual(cases[0][2][2], "check")
        self.assertEqual(skipped, ["client/manual"])
        self.options.match = ["check", "typo"]
        with patch.object(measure, "output", side_effect=["check: test", ""]):
            with self.assertRaisesRegex(RuntimeError, "typo"):
                measure.inventory(self.inventory, {}, self.options)
        with patch.object(measure, "output", side_effect=["tests::scale_benchmark::example: test", ""]):
            with self.assertRaisesRegex(RuntimeError, "Probe binary"):
                measure.inventory(self.inventory, {}, self.options)

    def test_action_boundaries(self):
        step = measure.steps.Step("type_ms", "client/demo::input", "source.rs", 2, "press();",
                                  "wait();", "Type and wait")
        demo = "fn input() {\n    setup();\n    press();\n    wait();\n    verify();\n}\n"
        source = self.root / step.file
        source.write_text(demo, encoding="utf-8")
        spans = measure.steps.instrument(self.root, {step.case: step})
        self.assertEqual((spans[step.case]["first"], spans[step.case]["last"]), (3, 4))
        result = source.read_text(encoding="utf-8")
        order = ["setup();", "Instant::now", "press();", "wait();", "METRIC type_ms", "verify();"]
        self.assertEqual(sorted(order, key=result.index), order)
        for replacement in ["wait_more();", "other();\n    wait();", "wait();\n    press();\n    wait();"]:
            with self.assertRaisesRegex(RuntimeError, "boundaries"):
                step.insert(demo.replace("wait();", replacement))
        with self.assertRaisesRegex(RuntimeError, "declaration"):
            step.insert(demo + demo)

    def test_compiles_only_action_targets(self):
        actions = measure.steps.selected([])
        flags = measure.steps.cargo_targets(actions)
        self.assertIn("--lib", flags)
        self.assertIn("--bin", flags)
        self.assertEqual(flags.count("--test"), 6)
        focused = measure.steps.selected(["crash_recovery_reviews"])
        self.assertEqual(measure.steps.cargo_targets(focused), ["--bin", "luxogit"])

    def test_action_selection_and_output(self):
        step = measure.steps.STEPS[0]
        self.options.mode = "steps"
        self.options.match = [step.case]
        target, test = step.case.split("/", 1)
        with patch.object(measure, "output", side_effect=[f"other: test\n{test}: test", ""]):
            cases, skipped = measure.inventory({target: (self.root, "exe")}, {}, self.options)
        self.assertEqual([case[0] for case in cases], [step.case])
        self.assertEqual(skipped, [])
        with patch.object(measure, "output", side_effect=["other: test", ""]):
            with self.assertRaisesRegex(RuntimeError, "Missing action tests"):
                measure.inventory({target: (self.root, "exe")}, {}, self.options)
        wrong = b"METRIC unrelated_ms 2\ntest result: ok. 1 passed; 0 failed;"
        with patch.object(measure.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, wrong)):
            with contextlib.redirect_stdout(io.StringIO()), self.assertRaisesRegex(RuntimeError, "Incomplete"):
                measure.measure(cases, self.root, {}, self.options)

    def test_windows_control_order_and_input_checks(self):
        import windows_git

        (self.root / ".git").mkdir()

        def run(command, **options):
            args = command[command.index("-C") + 2:]
            reply = {
                "rev-list": b"5000" if "--merges" in args else b"100000",
                "show": b"revision = 100000",
                "status": b"",
                "stash": b"",
                "rev-parse": b"test-head",
                "for-each-ref": b"ref\n" * 2001,
                "--version": b"git version fixture",
            }[args[0]]
            self.assertEqual(options["env"]["GIT_ALLOW_PROTOCOL"], "file")
            return subprocess.CompletedProcess(command, 0, stdout=reply, stderr=b"")

        with patch.object(subprocess, "CREATE_NO_WINDOW", 0x08000000, create=True):
            with contextlib.redirect_stdout(io.StringIO()), patch.object(subprocess, "run", run):
                rows = windows_git.measure(self.root, 2)
            self.assertEqual(len(rows), 12)
            self.assertEqual([row[2] for row in rows[:4]],
                             ["new_hidden_console", "inherited_hidden_console",
                              "inherited_hidden_console", "new_hidden_console"])
            wrong = subprocess.CompletedProcess([], 0, stdout=b"wrong", stderr=b"")
            with patch.object(subprocess, "run", return_value=wrong):
                with self.assertRaisesRegex(RuntimeError, "two-lane fixture"):
                    windows_git.measure(self.root, 2)

    def test_provider_inventory(self):
        self.options.mode = "providers"
        provider = "hosting::tests::provider_benchmark::rules"
        suite = f"hosting::tests::ordinary: test\n{provider}: test"
        with patch.object(measure, "output", side_effect=[suite, ""]):
            cases, skipped = measure.inventory(self.inventory, {}, self.options)
        self.assertEqual([case[2][2] for case in cases], [provider])
        self.assertEqual(skipped, [])
        self.options.mode = "cases"
        with patch.object(measure, "output", side_effect=[suite, ""]):
            with self.assertRaisesRegex(RuntimeError, "Probe binary"):
                measure.inventory(self.inventory, {}, self.options)

    def test_optional_probes(self):
        self.options.mode = "scale"
        self.options.include = ["lfs"]
        probe = next(iter(measure.OPTIONAL["lfs"])) + ": test"
        other = "tests::scale_benchmark::history_100k: test"
        with patch.object(measure, "output", side_effect=[f"ordinary: test\n{probe}\n{other}", probe]):
            cases, skipped = measure.inventory(self.inventory, {}, self.options)
        self.assertEqual(len(cases), 1)
        self.assertIn("--ignored", cases[0][2])
        self.assertEqual(skipped, ["client/tests::scale_benchmark::history_100k"])

    @staticmethod
    def passed(lines=""):
        payload = (lines + "\ntest result: ok. 1 passed; 0 failed;").encode()
        return subprocess.CompletedProcess(["test-client"], 0, stdout=payload)

    def execute(self, replies):
        with patch.object(measure.subprocess, "run", side_effect=replies):
            with contextlib.redirect_stdout(io.StringIO()):
                measure.measure(self.cases, self.root, {}, self.options)

    def test_alternating_pairs(self):
        cases = [(name, self.root, ["test-client"]) for name in ("a", "new", "b")]
        reference = {name: ("baseline/" + name, self.root, ["other"]) for name in ("a", "b")}
        runs = [[c[0] for c in measure.pair_order(cases, reference, n)] for n in (1, 2, 3)]
        self.assertEqual(runs[0], ["a", "baseline/a", "new", "baseline/b", "b"])
        self.assertEqual(runs[1], ["baseline/a", "a", "new", "b", "baseline/b"])
        self.assertEqual(runs[2], runs[0])

    def test_separate_profiles(self):
        self.options.runs = 2
        self.options.mode = "scale"
        reference = {"client/check": ("baseline/client/check", self.root, ["other"])}
        calls = []

        def observed(cmd, **kwargs):
            calls.append((cmd[0], kwargs["env"]["LOCALAPPDATA"]))
            return self.passed("METRIC read_ms 2.5")

        with patch.object(measure.subprocess, "run", observed), contextlib.redirect_stdout(io.StringIO()):
            measure.measure(self.cases, self.root, {"LOCALAPPDATA": "current"}, self.options,
                            reference, {"LOCALAPPDATA": "prior"})
        self.assertEqual(calls, [("test-client", "current"), ("other", "prior"),
                                 ("other", "prior"), ("test-client", "current")])
        summary = json.loads((self.root / "summary.json").read_text())
        self.assertEqual([s["case"] for s in summary], ["baseline/client/check", "client/check"])
        self.assertTrue(all(s["runs"] == [2.5, 2.5] for s in summary))

    def test_incomplete_series(self):
        self.options.runs = 3
        no_test = subprocess.CompletedProcess(["test-client"], 0, stdout=b"0 passed")
        with self.assertRaisesRegex(RuntimeError, "Incomplete series"):
            self.execute([self.passed(), no_test, self.passed()])
        self.assertEqual(json.loads((self.root / "summary.json").read_text()), [])
        self.assertEqual((self.root / "failure-2-1.log").read_bytes(), b"0 passed")

    def test_timeout(self):
        with self.assertRaisesRegex(RuntimeError, "timed out"):
            self.execute([subprocess.TimeoutExpired("test-client", 600, output=b"waiting")])
        self.assertEqual((self.root / "failure-1-1.log").read_bytes(), b"waiting")
        self.assertFalse((self.root / "summary.json").exists())

    def test_distinct_metrics_on_repeat(self):
        self.options.runs = 2
        self.options.mode = "scale"
        with self.assertRaisesRegex(RuntimeError, "Incomplete series"):
            self.execute([self.passed("METRIC first_ms 1.0"), self.passed("METRIC second_ms 2.0")])

    def test_trace_counts_exclude_fixture(self):
        self.options.mode = "scale"
        self.options.trace_git = True

        def traced(*cmd, **kwargs):
            path = Path(kwargs["env"]["GIT_TRACE2_EVENT"])
            fixture = b'{"event":"cmd_name","name":"init"}\n'
            measured = b'{"event":"cmd_name","name":"show"}\n{"event":"exit"}\n'
            path.write_bytes(fixture + measured + fixture)
            return self.passed(f"METRIC read_ms 2.5\nTRACE read_ms {len(fixture)} {len(fixture + measured)}")

        self.execute(traced)
        row = json.loads((self.root / "runs.jsonl").read_text())
        self.assertEqual(row["git_commands"], {"read_ms": {"show": 1}})
        self.assertEqual(row["metrics"], {"read_ms": 2.5})
        self.assertEqual(json.loads((self.root / "summary.json").read_text())[0]["median"], 2.5)


if __name__ == "__main__":
    unittest.main()
