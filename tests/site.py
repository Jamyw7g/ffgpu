"""Validate the static Pages tree and verify the actual browser compiler downloads."""

from html.parser import HTMLParser
from pathlib import Path
import json
import subprocess
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "out/site"


class Page(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.ids = set()
        self.urls = []
        self.data = {}
        self.script = ""
        self.feed(path.read_text(encoding="utf-8"))
        self.close()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            assert attrs["id"] not in self.ids, ("duplicate id", attrs["id"])
            self.ids.add(attrs["id"])
        if tag == "script" and attrs.get("type") == "application/json":
            self.script = attrs["id"]
        for key in ("src", "href"):
            if key in attrs:
                url = urlsplit(attrs[key])
                if url.scheme or url.netloc:
                    assert tag in ("a", "link") and url.scheme == "https", attrs[key]
                else:
                    self.urls.append(url)

    def handle_endtag(self, tag):
        if tag == "script":
            self.script = ""

    def handle_data(self, data):
        if self.script:
            self.data[self.script] = json.loads(data)


def main():
    assert (SITE / ".nojekyll").is_file()
    reader = Page(SITE / "docs.html").data
    chapters = reader["book"]["pages"]
    assert len(chapters) == 22
    for entry in reader["assets"].values():
        if "url" in entry:
            assert (SITE / entry["url"]).stat().st_size == entry["size"]
    pages = [Page(SITE / name) for name in ("index.html", "en.html")]
    revisions = [url.query for page in pages for url in page.urls if url.path in ("style.css", "home.mjs")]
    assert len(revisions) == 4 and len(set(revisions)) == 1 and revisions[0].startswith("v=")
    for page in pages:
        for url in page.urls:
            if url.path:
                assert not url.path.startswith("/")
                assert (SITE / url.path).exists(), url
            if not url.fragment:
                continue
            if url.path == "docs.html":
                lang, name, *rest = url.fragment.split("/")
                chapter = chapters[lang + "/" + name]
                if rest:
                    assert rest[0] in {heading["id"] for heading in chapter["headings"]}, url
            else:
                assert url.fragment in page.ids, url
    samples = pages[0].data["data"]["examples"]
    assert samples == pages[1].data["data"]["examples"]
    with TemporaryDirectory() as tmp:
        subprocess.run(["node", "--input-type=module", "-e", """
          import {readFile,writeFile} from "node:fs/promises";
          import {archive} from "./out/site/archive.mjs";
          // Exercise the deployed worker and its exact module naming options.
          let reply;
          globalThis.self = {postMessage: data => { reply = data; }};
          globalThis.fetch = async url => new Response(await readFile(url));
          await import("./out/site/compiler.mjs");
          for (const [name,source] of Object.entries(JSON.parse(process.argv[1]))) {
            for (const target of ["webgpu","vulkan","opengl","metal","d3d"]) {
              reply = null;
              await self.onmessage({data:{name, source, target, graphics:name !== "affine", run:false}});
              if (!reply?.program) throw new Error(reply?.error || "Failed to compile sample");
              const zip = await archive(reply.program.files).arrayBuffer();
              await writeFile(process.argv[2]+"/"+name+"-"+target+".zip", new Uint8Array(zip));
            }
          }""", json.dumps(samples), tmp], cwd=ROOT, check=True)
        archives = list(Path(tmp).glob("*.zip"))
        assert len(archives) == 15
        for path in archives:
            name, target = path.stem.split("-")
            with ZipFile(path) as bundle:
                assert bundle.testzip() is None
                manifest = json.loads(bundle.read("manifest.json"))
                assert manifest["targets"] == [target]
                assert manifest["kind"] == {"affine": "compute", "sky": "render", "rim": "scene"}[name]
                host = "program.mjs" if target == "webgpu" else f"{name}.{target}.hpp"
                content = bundle.read(host)
                assert content
                if target != "webgpu":
                    assert f"namespace ff_{name}::{target}".encode() in content
    print(f"Both homepages, {len(chapters)} chapters and {len(archives)} native packages passed.")


if __name__ == "__main__":
    main()
