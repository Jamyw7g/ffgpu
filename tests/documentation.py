"""Check the bilingual guide, its relative links and the .ff samples in each chapter."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
from shutil import copytree
import subprocess
import sys
import tempfile
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
CHAPTERS = [*sorted(ROOT.glob("README*.md")), *sorted((ROOT / "docs").glob("*.md"))]
FENCES = re.compile(r"^```(\S*)\n(.*?)^``` *$", re.MULTILINE | re.DOTALL)


def slug(title):
    return "".join(c for c in title.lower().replace(" ", "-") if c.isalnum() or c in "_-")


def headings(doc):
    return re.findall(r"^(#+) ", FENCES.sub("", doc), re.MULTILINE)


def validate_links(path, text, translation):
    links = re.findall(r"\]\(([^)]+)\)", FENCES.sub("", text))
    local = 0
    for link in links:
        if ":" in link:
            continue
        local += 1
        relative, _, fragment = unquote(link).partition("#")
        dest = path.parent / relative if relative else path
        if not dest.exists():
            raise ValueError(f"{path}: missing {link}")
        if dest.suffix == ".md" and dest.name.endswith(".zh.md") != path.name.endswith(".zh.md"):
            if dest != translation or f"]({link})" not in text.splitlines()[2]:
                raise ValueError(f"{path}: unexpected change of language at {link}")
        if fragment and dest.suffix == ".md":
            out = FENCES.sub("", dest.read_text(encoding="utf-8"))
            anchors = {slug(title) for title in re.findall(r"^#+\s+(.+)", out, re.MULTILINE)}
            if fragment not in anchors:
                raise ValueError(f"{path}: invalid section {link}")
    return local, len(links) - local


def run_example(cli, source, manifest, device):
    root = source.parent
    kind = manifest["kind"]
    params = ["run", source, "--device", device, "--json", "--no-cache", "--tune", "off"]
    if device != "cpu":
        params.append("--verify")
    if kind == "compute":
        params.append("--demo")
    else:
        params.extend(["--size", "321x197", "-o", source.with_suffix(".png")])
        if kind == "scene":
            params.extend(["--aa", "4", "--depth-raw", source.with_suffix(".f32")])
        else:
            for i, _ in enumerate(manifest["inputs"]):
                params.extend(["-i", root / f"input{i}.png"])
    result = subprocess.run([cli, *params], capture_output=True, text=True, encoding="utf-8")
    if result.returncode:
        raise ValueError(f"{source.read_text(encoding='utf-8')}\n{result.stderr}")
    data = json.loads(result.stdout)
    if data["kind"] != kind or (device != "cpu" and not data["cpu_checked"]):
        raise ValueError(f"{source} unexpected result on {device}")
    if kind == "scene" and source.with_suffix(".f32").stat().st_size != 321 * 197 * 4:
        raise ValueError(f"{source} depth size mismatch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    exe = "ffgpu.exe" if sys.platform == "win32" else "ffgpu"
    parser.add_argument("--cli", type=Path, default=ROOT / "target/release" / exe)
    parser.add_argument("--device", choices=["cpu", "metal", "vulkan", "opengl", "d3d"],
                        action="append", default=[], help="Also execute examples. Repeat for multiple devices.")
    args = parser.parse_args()
    cli = args.cli.resolve()
    executed = Counter()
    remote = 0
    total = links = programs = blocks = 0
    with tempfile.TemporaryDirectory(prefix="ffgpu-docs-") as tmp:
        root = Path(tmp)
        copytree(ROOT / "examples/models", root / "models")
        if args.device:
            for i, expr in enumerate(("rgb(u,v,.35)", "rgb(.7,1-u,v)")):
                subprocess.run([cli, "eval", expr, "--size", "321x197", "--device", "cpu",
                                "-o", root / f"input{i}.png"], check=True, stdout=subprocess.DEVNULL)
        labels = dict(line.split(" ", 1) for line in (ROOT / "docs/reader.zh.txt").read_text(
            encoding="utf-8").splitlines() if line)
        chinese = labels["locale"]
        for en in CHAPTERS:
            if en.name.endswith(".zh.md"):
                if not en.with_name(en.name.replace(".zh.md", ".md")).is_file():
                    raise ValueError(f"{en}: missing English edition")
                continue
            total += 1
            zh = en.with_suffix(".zh.md")
            original = en.read_text(encoding="utf-8")
            other = zh.read_text(encoding="utf-8")
            en_nav = f"**English** · [{chinese}]({zh.name})"
            zh_nav = f"[English]({en.name}) · **{chinese}**"
            if not original.splitlines()[2].startswith(en_nav) or not other.splitlines()[2].startswith(zh_nav):
                raise ValueError(f"{en}: missing language switch")
            if re.search(r"[\u3400-\u9fff]", original.replace(en_nav, "", 1)):
                raise ValueError(f"{en}: untranslated text")
            if not re.search(r"[\u3400-\u9fff]", other.replace(zh_nav, "", 1)):
                raise ValueError(f"{zh}: missing translation")
            fences = FENCES.findall(original)
            blocks += len(fences)
            if FENCES.findall(other) != fences:
                raise ValueError(f"{zh.name}: code examples differ by language")
            if headings(original) != headings(other):
                raise ValueError(f"{zh}: mismatched headings")
            for file, body, translation in ((en, original, zh), (zh, other, en)):
                if body.count("```") != 2 * len(fences):
                    raise ValueError(f"{file}: unmatched code fence")
                local, external = validate_links(file, body, translation)
                links += local
                remote += external
            if en.name == "language.md":
                for sample in (ROOT / "examples/guide").glob("*.ff"):
                    if ("ff", sample.read_text(encoding="utf-8")) not in fences:
                        raise ValueError(f"{sample}: snippet and file differ")
            for lang, code in fences:
                if lang not in ("ff", "ffgpu"):
                    continue
                programs += 1
                source = root / f"sample{programs}.ff"
                source.write_text(code, encoding="utf-8")
                dest = root / str(programs)
                result = subprocess.run([cli, "compile", str(source), "-t", "all",
                                         "--cpp", f"sample{programs}", "-o", str(dest)],
                                        capture_output=True, text=True, encoding="utf-8")
                if result.returncode:
                    raise ValueError(f"{en.name}:\n{code}\n{result.stderr}")
                if len(list(dest.glob("*.hpp"))) != 4 or not (dest / "program.mjs").is_file():
                    raise ValueError(f"{en.name}: missing generated host code")
                manifest = json.loads((dest / "manifest.json").read_text(encoding="utf-8"))
                if set(manifest["targets"]) != {"metal", "opengl", "webgpu", "vulkan", "d3d"}:
                    raise ValueError(f"{en.name}: missing backend")
                for device in dict.fromkeys(args.device):
                    if sys.platform == "darwin" and device == "opengl" and manifest["kind"] == "compute":
                        executed["opengl_compute_skipped"] += 1
                        continue
                    run_example(cli, source, manifest, device)
                    executed[device] += 1
    print(f"{total} chapter pairs, {blocks} code blocks per edition, {links} local links checked, "
          f"{remote} external links skipped, {programs} FFGPU samples x 5 targets")
    if executed:
        print("Execution results", dict(executed))


if __name__ == "__main__":
    main()
