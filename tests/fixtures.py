"""Generate small complete cross-runtime test packages with CPU answers."""
import json
from pathlib import Path
import re
import subprocess

root = Path(__file__).resolve().parents[1]
compiler = root / "target/release/ffgpu"
fixtures = {
    "edges": (root / "examples/edges.ff").read_text().replace("input(1080, 1920)", "reshape(arange(323),17,19)/10"),
    "hello": (root / "examples/hello.ff").read_text(),
    "predict": (root / "examples/predict.ff").read_text(),
    "tiled": "a=input(31,17); b=input(17,19); relu(a @ b + arange(19))",
    "packed": "a=input(35,32); b=input(32,28); relu(a @ b + arange(28))",
    "reduction": "a=input(5001); sum(a * arange(5001))",
    "vector": "a=input(1024); b=input(1024); sigmoid(a*2+b)",
    "normalize": "a=input(17,137); x=a+reshape(arange(2329),17,137)/100; c=x-rowmean(x); c/sqrt(rowmean(c*c)+1e-5)",
    "softmax": "a=input(7,265); softmax(a*arange(265))",
    "scalar": "sqrt(4)",
    "identity": "x=input(4);x",
}


def ones(dims):
    if not dims:
        return 1
    return [ones(dims[1:])] * dims[0]


for name, source in fixtures.items():
    directory = root / "out/fixtures" / name
    directory.mkdir(parents=True, exist_ok=True)
    src = directory / "program.ff"
    src.write_text(source)
    extra = ["--variants"] if name in ("normalize", "packed", "softmax", "reduction") else []
    subprocess.run([compiler, "build", src, "-o", directory, *extra], check=True)
    data = {key: ones([int(x) for x in dims.split(",") if x])
            for key, dims in re.findall(r"(\w+)\s*=\s*input\(([\d, ]*)\)", source)}
    with (directory / "expected.json").open("w") as out:
        subprocess.run([compiler, "run", src, "--full", "--device", "cpu",
                        "--data", json.dumps(data)], stdout=out, check=True)
