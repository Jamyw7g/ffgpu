"""Exercise the publishing check with synthetic, isolated data."""

from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

CHECK = Path(__file__).resolve().parents[1] / "scripts/check-privacy"


def check(*paths, errors=(), hidden=()):
    result = subprocess.run([sys.executable, CHECK, *paths], cwd=root, text=True, capture_output=True)
    assert result.returncode == bool(errors), (result.stdout, result.stderr)
    assert all(label in result.stderr for label in errors)
    assert all(value not in result.stderr + result.stdout for value in hidden)


with TemporaryDirectory() as temp:
    root = Path(temp)
    sample = root / "demo.ff"
    home = "/Us" + "ers/ExampleBuilder/.cargo/x"
    address = "personal" + "@" + "example.invalid"
    token = "gh" + "p_" + "A" * 36
    key = "-----BEGIN " + "PRIVATE KEY-----"
    sample.write_text("rgb(u, v, 0.35)")
    check(sample.name)
    sample.write_text("\n".join((home, address, token, key)))
    hidden = [home, address, token, key]
    check(sample.name, errors=["private path", "email", "access token", "key material"], hidden=hidden)
    with ZipFile(root / "demo.zip", "w") as z:
        z.write(sample, "public/demo.ff")
    check("demo.zip", errors=["private path", "access token"], hidden=hidden)
    # The checker must read the staged blob even when the working copy is already clean.
    subprocess.run(["git", "init", "-q"], cwd=root, check=True)
    subprocess.run(["git", "add", sample.name], cwd=root, check=True)
    sample.write_text("x = input(5)\nrelu(x * 2 + 1)")
    check("--staged", errors=["email", "private path"], hidden=hidden)
    subprocess.run(["git", "add", sample.name], cwd=root, check=True)
    check("--staged")
    image = root / "sample.png"
    image.write_bytes(b"\x89PNG\r\n\x1a\n" + b"\0\0\0\0eXIf" + b"\0" * 4)
    check(image.name, errors=["PNG metadata"])
    sample.write_text("123+demo@users.noreply.github.com")
    check(sample.name)
    sample.write_text("demo")
    (root / ".env.local").write_text("preview")
    check(".env.local", errors=["private file"])
    print("Privacy fixtures passed: secrets, redaction, Git staging, archive, image and private files.")
