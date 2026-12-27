"""Summarize complete G4 runs by label. Use a fresh label per workload and build."""
import argparse
import csv
import json
from pathlib import Path
from statistics import median

RESULTS = Path(__file__).resolve().parents[1] / "target" / "g4-results"
MIB = 1024 * 1024
SWEEPS = ("loading", "deep", "sidebar_off")
FRAMES = 180


def read_run(log):
    with log.open(encoding="utf-8-sig") as file:
        phases = {row["phase"]: row for row in map(json.loads, file)}
    with log.with_suffix(".csv").open(encoding="utf-8-sig") as file:
        samples = list(csv.DictReader(file))
    memory = phases["memory"]
    if not samples or memory["samples"] != len(samples):
        raise ValueError(f"{log}: missing memory samples")
    half_second = min(samples, key=lambda row: abs(int(row["elapsed_ms"]) - 500))
    metrics = {
        "Private at ~500 ms (MiB)": int(half_second["private_bytes"]) / MIB,
        "Peak app working set (MiB)": memory["peak_working_set_mib"],
        "Peak app private (MiB)": memory["sampled_private_mib"],
    }
    backend = phases.get("setup", {}).get("renderer", "unrecorded renderer")
    if "startup_only" in phases:
        return f"empty window, {backend}", metrics

    opened = phases["open"]
    lanes = phases["root"]["lanes"]
    workload = (f'{lanes} lanes, {opened["width"]}x{opened["height"]} '
                f'at {opened["scale"]}x, {backend}')
    if "combined_private_mib" in memory:
        workload += ", Git sampling"
        metrics["Peak Git private (MiB)"] = memory["git_private_mib"]
        metrics["Peak combined private (MiB)"] = memory["combined_private_mib"]
    metrics["First graph paint (ms)"] = opened["first_paint_ms"]
    metrics["Latest files (ms)"] = phases["latest"]["files_ms"]
    metrics["Remaining seek (ms)"] = phases["root"]["remaining_seek_ms"]
    for phase in SWEEPS:
        row = phases[phase]
        if row["wheel_ms"]["n"] != 90 or row["frame_ms"]["n"] != FRAMES:
            raise ValueError(f"{log}: incomplete {phase} sweep")
        name = "far right" if phase == "sidebar_off" and lanes > 2 else phase
        metrics[name + " CPU median (ms)"] = row["cpu_ms"]["median"]
        metrics[name + " input p95 (ms)"] = row["wheel_ms"]["p95"]
        metrics[name + " frame p95 (ms)"] = row["frame_ms"]["p95"]
        metrics[name + " frame max (ms)"] = row["frame_ms"]["max"]
        metrics[name + " frames >33.33 ms"] = row["frame_ms"]["over_33"]
    metrics["Total frames >33.33 ms"] = sum(phases[s]["frame_ms"]["over_33"] for s in SWEEPS)
    return workload, metrics


def summarize(label):
    files = sorted((RESULTS / label).glob("*.jsonl"), key=lambda file: int(file.stem))
    if not files:
        raise ValueError(f"No runs found for {label}")
    runs = [read_run(file) for file in files]
    workload = runs[0][0]
    if any(w != workload for w, _ in runs):
        raise ValueError(f"{label} mixes different test conditions")
    print(f"\n{label} ({len(files)} runs, {workload})")
    if workload.startswith("empty window"):
        if len(runs) > 1:
            for kind in ("working set", "private"):
                key = f"Peak app {kind} (MiB)"
                first, *repeats = [m[key] for _, m in runs]
                warm = median(repeats)
                print(f"{key}  first {first:.2f}  repeats {warm:.2f} median  "
                      f"difference {first - warm:+.2f}")
    else:
        counts = [m["Total frames >33.33 ms"] for _, m in runs]
        print(f"Frames >33.33 ms  {sum(counts)} of {len(runs) * len(SWEEPS) * FRAMES}  "
              f"per run {counts}")
    print(f"{'Metric':32} {'Median':>10} {'Min':>10} {'Max':>10}")
    for key in runs[0][1]:
        values = [metrics[key] for _, metrics in runs]
        print(f"{key:32} {median(values):10.2f} {min(values):10.2f} {max(values):10.2f}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("labels", nargs="+", help="labels used with tools/measure.ps1")
    try:
        for name in parser.parse_args().labels:
            summarize(name)
    except (OSError, KeyError, ValueError) as error:
        parser.error(f"Incomplete or invalid G4 results: {error}")
