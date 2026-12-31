"""Offline fixtures for the runner policy. No GitHub actions or runner connections."""
from pathlib import Path
import tempfile
import unittest

from check_hosted import HOSTED, check, hosted_labels


class HostedRunners(unittest.TestCase):
    def test_explicit_hosted_labels(self):
        for label in HOSTED:
            self.assertEqual(hosted_labels({"runs-on": label}), {label})

    def test_runner_axis_is_local_to_each_job(self):
        job = {"runs-on": "${{ matrix.os }}", "strategy": {"matrix": {
            "os": ["windows-2025", "ubuntu-24.04"], "build": ["debug", "release"],
            "include": [{"os": "macos-15"}],
        }}}
        self.assertEqual(hosted_labels(job), {"windows-2025", "ubuntu-24.04", "macos-15"})
        job["strategy"]["matrix"] = {"include": [{"os": "ubuntu-latest"}]}
        self.assertEqual(hosted_labels(job), {"ubuntu-latest"})
        with self.assertRaises(ValueError):
            hosted_labels({"runs-on": job["runs-on"]})

    def test_custom_runners_expressions_and_reusable_workflows(self):
        for runner in ["self-hosted", "builder", "ubuntu-24.04-custom", "windows-latest",
                       ["self-hosted", "linux"], {"group": "internal", "labels": "ubuntu-latest"},
                       "${{ vars.RUNNER }}", "${{ inputs.label }}", "${{ needs.setup.outputs.os }}",
                       "${{ vars.RUNNER || 'ubuntu-24.04' }}", "${{ matrix.os.label }}"]:
            with self.subTest(runner=runner), self.assertRaises(ValueError):
                hosted_labels({"runs-on": runner})
        with self.assertRaises(ValueError):
            hosted_labels({"uses": "./.github/workflows/another.yml"})

    def test_matrix_expansion_cannot_inject_another_runner(self):
        for matrix in [
            "${{ fromJSON(inputs.axes) }}",
            {"os": "${{ fromJSON(vars.OS) }}"},
            {"os": []},
            {"os": ["ubuntu-24.04", "builder"]},
            {"os": ["ubuntu-24.04", "${{ vars.OS }}"]},
            {"os": ["ubuntu-24.04"], "include": [{"os": "self-hosted"}]},
            {"os": ["ubuntu-24.04"], "include": [{"OS": "local"}]},
            {"os": ["ubuntu-24.04"], "include": [{"os": "${{ vars.LABEL }}"}]},
            {"os": ["ubuntu-24.04"], "include": "${{ fromJSON(inputs.rows) }}"},
            {"os": ["ubuntu-24.04"], "include": [{"kind": "other"}]},
            {"os": ["ubuntu-24.04"], "OS": ["local"]},
            {"os": ["ubuntu-24.04"], "${{ vars.OVERRIDE }}": ["local"]},
        ]:
            with self.subTest(matrix=matrix), self.assertRaises(ValueError):
                hosted_labels({"runs-on": "${{ matrix.os }}", "strategy": {"matrix": matrix}})

    def test_scan_checks_push_pr_and_other_jobs_in_both_extensions(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "push.yml").write_text(
                "on: push\njobs:\n  first: &job\n    runs-on: ubuntu-latest\n  second: *job\n")
            other = root / "other.yaml"
            other.write_text("on: pull_request\njobs:\n  smoke:\n    runs-on: macos-15\n")
            self.assertEqual(check(root), (2, 3))
            for event in ["push", "pull_request", "workflow_dispatch", "workflow_call"]:
                other.write_text(f"on: {event}\njobs:\n  ok:\n    runs-on: macos-15\n"
                                 "  hidden:\n    if: false\n    runs-on: local\n")
                with self.subTest(event=event), self.assertRaisesRegex(ValueError, "hidden"):
                    check(root)

    def test_ambiguous_and_empty_workflow_definitions_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with self.assertRaises(ValueError):
                check(root)
            for contents in ["", "jobs: {}", "jobs: [", "jobs: ${{ vars.JOBS }}",
                             "jobs:\n  a:\n    runs-on: local\n    runs-on: ubuntu-latest",
                             "jobs:\n  a:\n    runs-on: ubuntu-latest\n    RUNS-ON: local",
                             "jobs:\n  a:\n    <<: {runs-on: local}\n    runs-on: ubuntu-latest"]:
                (root / "check.yml").write_text(contents)
                with self.subTest(contents=contents), self.assertRaises(ValueError):
                    check(root)
