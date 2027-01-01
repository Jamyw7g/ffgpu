"""Reproduce the published target matrix with a local FFGPU CLI, without third-party Python packages."""
import argparse
from collections import Counter
import json
from pathlib import Path
import platform
from subprocess import run
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = ("opengl", "vulkan", "d3d", "metal", "webgpu")
KINDS = ("compute", "render", "scene")
SIZE = "321x197"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    default = "ffgpu.exe" if sys.platform == "win32" else "ffgpu"
    parser.add_argument("--cli", type=Path, default=ROOT / "target/release" / default)
    parser.add_argument("--device", action="append", default=[], choices=TARGETS[:-1],
                        help="Verify direct execution on this device. Repeat for additional devices.")
    args = parser.parse_args()
    cli = args.cli.resolve()

    def call(*params):
        result = run([str(cli), *map(str, params)], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
        if result.returncode:
            raise ValueError(result.stderr.strip() or f"ffgpu exited with {result.returncode}")
        return result.stdout.strip()

    report = {"version": call("--version"), "system": platform.system(), "machine": platform.machine(),
              "size": SIZE, "targets": list(TARGETS), "inputs": {}, "devices": {}, "errors": []}
    sources = sorted((ROOT / "examples").glob("*.ff"))
    require(sources, "No examples found")
    with tempfile.TemporaryDirectory(prefix="ffgpu-matrix-") as directory:
        work = Path(directory)
        for source in sources:
            name = source.stem
            try:
                spec = json.loads(call("check", source, "--json"))
                kind = spec["kind"]
                require(kind in KINDS, f"Unknown kind {kind}")
                graphic = [] if kind == "compute" else ["--size", SIZE]
                folder = work / name
                call("compile", source, "-t", "all", "--cpp", name, "-o", folder, *graphic)
                m = json.loads((folder / "manifest.json").read_text())
                require(m["kind"] == kind and set(m["targets"]) == set(TARGETS), "Target mismatch")
                require((folder / "program.mjs").stat().st_size, "Missing JS loader")
                for api in TARGETS[:-1]:
                    header = folder / m["cpp"]["headers"][api]
                    require(f"namespace ff_{name}::{api}" in header.read_text(), f"Bad header for {api}")
                report["inputs"][name] = {"kind": kind, "pictures": len(m["inputs"]) if kind == "render" else 0}
            except (ValueError, KeyError, OSError) as error:
                report["errors"].append({"api": "export", "name": name, "reason": str(error)})
        if args.device:
            for n, expr in enumerate(("rgb(u,v,.35)", "rgb(.7,1-u,v)")):
                call("eval", expr, "--size", SIZE, "--device", "cpu", "-o", work / f"source{n}.png")
        for api in dict.fromkeys(args.device):
            dev = {"name": "", "passed": {k: [] for k in KINDS}, "skipped": []}
            report["devices"][api] = dev
            for name, item in report["inputs"].items():
                kind = item["kind"]
                if sys.platform == "darwin" and api == "opengl" and kind == "compute":
                    dev["skipped"].append(name)
                    continue
                params = ["run", ROOT / "examples" / f"{name}.ff", "--device", api, "--verify",
                          "--no-cache", "--tune", "off", "--json"]
                if kind == "compute":
                    params.append("--demo")
                else:
                    params.extend(("--size", SIZE, "-o", work / "frame.png"))
                    for i in range(item["pictures"]):
                        params.extend(("-i", work / f"source{i}.png"))
                    if kind == "scene":
                        params.extend(("--aa", "4", "--depth-raw", work / "depth.f32"))
                try:
                    result = json.loads(call(*params))
                    require(result["kind"] == kind and result["cpu_checked"], "Missing CPU check")
                    require(result["backend"].lower() not in ("", "cpu"), "GPU device required")
                    dev["name"] = result["device"]
                    if kind == "scene":
                        require((work / "depth.f32").stat().st_size == 321 * 197 * 4, "Wrong depth size")
                    dev["passed"][kind].append(name)
                except (ValueError, KeyError, OSError) as error:
                    report["errors"].append({"api": api, "name": name, "reason": str(error)})
            print(api, {key: len(names) for key, names in dev["passed"].items()},
                  "skipped", len(dev["skipped"]), file=sys.stderr)
    report["exports"] = dict(Counter(item["kind"] for item in report["inputs"].values()))
    print("exports", report["exports"], "errors", len(report["errors"]), file=sys.stderr)
    print(json.dumps(report, indent=2))
    return int(bool(report["errors"]))


if __name__ == "__main__":
    sys.exit(main())
