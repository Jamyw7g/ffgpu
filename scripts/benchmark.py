"""Report all schedules, including regressions. Run after cargo build --release."""
import argparse
import json
from pathlib import Path
from statistics import median
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
cli = argparse.ArgumentParser()
cli.add_argument("--device", default="gpu")
cli.add_argument("--samples", type=int, default=11)
cli.add_argument("--rounds", type=int, default=3)
cli.add_argument("--out", type=Path, default=root / "out" / "benchmark.json")
args = cli.parse_args()
if args.rounds < 1:
    cli.error("--rounds must be positive")


def measure(case, mode, cache):
    command = [root / "target/release/ffgpu", "bench", root / "examples" / (case + ".ff"),
               "--device", args.device, "--samples", str(args.samples), "--tune", mode,
               "--cache", cache, "--json"]
    result = json.loads(subprocess.check_output(command))
    if mode == "auto" and any(s["source"] != "cache" for s in result["stages"]):
        raise RuntimeError("cache miss for " + case)
    return result


report = {}
with tempfile.TemporaryDirectory() as cache:
    for case in ["linear", "gemm", "map", "softmax", "dot", "normalize", "attention", "edges"]:
        trials = measure(case, "refresh", cache)
        stats = {mode: [] for mode in ["baseline", "off", "auto"]}
        for i in range(args.rounds):
            order = list(stats)
            for mode in order[i % len(order):] + order[:i % len(order)]:
                run = measure(case, mode, cache)
                stats[mode].append(run["graph"])
        times = {mode: median(t["median_us"] for t in runs) for mode, runs in stats.items()}
        report[case] = {"search": trials, "measurements": stats, "median_us": times}
        print(case, {k: round(v, 3) for k, v in times.items()}, flush=True)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(report, indent=2) + "\n")
