"""Verify runner selectors without evaluating expressions or executing workflow code."""
import argparse
from pathlib import Path
import re
import sys

import yaml


HOSTED = frozenset({"ubuntu-24.04", "ubuntu-latest", "windows-2025", "macos-15"})
AXIS = re.compile(r"\$\{\{\s*matrix\.([A-Za-z_][A-Za-z0-9_-]*)\s*\}\}")
WORKFLOWS = Path(__file__).resolve().parents[1] / "workflows"


class WorkflowLoader(yaml.BaseLoader):
    # BaseLoader leaves "on" and all labels as strings. Never construct Python
    # objects from a workflow, or let a second key silently replace a selector.
    def construct_mapping(self, node, deep=False):
        result = super().construct_mapping(node, deep=deep)
        if len(result) != len(node.value) or "<<" in result:
            raise ValueError("duplicate or merged YAML keys")
        return result


def mapping(value, field):
    if not isinstance(value, dict):
        raise ValueError(f"{field} must be a static mapping")
    keys = {key.lower(): item for key, item in value.items()}
    if len(keys) != len(value) or any("$" in key for key in keys):
        raise ValueError(f"ambiguous or dynamic keys in {field}")
    return keys


def hosted_labels(job):
    job = mapping(job, "job")
    if "uses" in job:
        raise ValueError("a reusable workflow requires separate runner review")
    selector = job.get("runs-on")
    if not isinstance(selector, str):
        raise ValueError("expected one hosted runs-on label or a direct matrix axis")
    match = AXIS.fullmatch(selector)
    if not match:
        labels = [selector]
    else:
        axis = match[1].lower()
        strategy = mapping(job.get("strategy"), "strategy")
        matrix = mapping(strategy.get("matrix"), "matrix")
        if axis in {"include", "exclude"}:
            raise ValueError("invalid runner axis")
        labels = matrix.get(axis, [])
        includes = matrix.get("include", [])
        if not isinstance(labels, list) or not isinstance(includes, list):
            raise ValueError("runner axis and matrix.include must be static lists")
        if not labels and set(matrix) != {"include"}:
            raise ValueError("missing or empty runner axis")
        # An include can add a new job independent of the original axes.
        # Demand an explicit hosted value there as well, even for excluded jobs.
        labels = labels + [mapping(row, "matrix.include entry").get(axis) for row in includes]
    if not labels or any(not isinstance(label, str) or label not in HOSTED for label in labels):
        raise ValueError("unapproved or unresolved runner label")
    return set(labels)


def check(directory):
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("expected a local workflows directory")
    files = sorted(path for path in directory.iterdir() if path.suffix.lower() in {".yml", ".yaml"})
    if not files:
        raise ValueError("no workflows found")
    jobs_checked = 0
    for path in files:
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"{path.name!a} must be a regular file")
        try:
            workflow = yaml.load(path.read_text(encoding="utf-8"), Loader=WorkflowLoader)
            jobs = mapping(mapping(workflow, "workflow").get("jobs"), "jobs")
            if not jobs:
                raise ValueError("no jobs found")
            for name, job in jobs.items():
                try:
                    hosted_labels(job)
                except ValueError as error:
                    raise ValueError(f"job {name!a}: {error}") from error
                jobs_checked += 1
        except (yaml.YAMLError, RecursionError) as error:
            raise ValueError(f"{path.name!a}: invalid workflow YAML") from error
        except ValueError as error:
            raise ValueError(f"{path.name!a}: {error}") from error
    return len(files), jobs_checked


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workflows", type=Path, nargs="?", default=WORKFLOWS)
    try:
        files, jobs = check(parser.parse_args().workflows)
    except (OSError, ValueError) as error:
        sys.exit(f"Runner policy failed: {error}")
    print(f"Hosted runner labels verified for {jobs} job definitions in {files} workflows.")
