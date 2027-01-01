import {archive} from "./archive.mjs";

const $ = selector => document.querySelector(selector);
const {ui: translations, examples, inputs} = JSON.parse($("#data").textContent);
let ui = translations[document.documentElement.lang === "zh-Hans" ? "zh" : "en"];
const compilerURL = new URL("compiler.mjs", import.meta.url);
compilerURL.search = new URL(import.meta.url).search;
const source = $("#source"), highlight = $("#highlight"), numbers = $("#numbers");
const file = $("#file"), output = $("#output"), status = $("#status");
const run = $("#run"), compile = $("#compile"), target = $("#target");
const values = $("#values"), frame = $("#frame"), sample = $("#sample");
const errorBox = $("#error"), label = $("#label");
const drafts = new Map(Object.entries(examples));
let current = "affine", worker, timer, result, busy = false;

function pressed(selector, button) {
  for (const item of document.querySelectorAll(selector)) {
    item.setAttribute("aria-pressed", String(item === button));
  }
}
for (const button of document.querySelectorAll("[data-pass]")) {
  button.onclick = () => {
    pressed("[data-pass]", button);
    $("#studio").src = "assets/docs/" + button.dataset.pass + ".png";
    $("#studio").alt = button.dataset.alt;
  };
}
// Locale is part of the address, not a browser preference. Switching in place
// keeps drafts, the live GPU canvas and generated files entirely in memory.
const locale = $(".locale");
function switchLink() {
  const other = document.documentElement.lang === "en" ? "zh-Hans" : "en";
  locale.lang = locale.hreflang = other;
  locale.href = (other === "en" ? "./" : "zh.html") + location.hash;
}
function message(el, key) {
  el.dataset.msg = key;
  el.textContent = ui[key];
}
function updateStatus(key) {
  status.dataset.status = key;
  let text = ui[key];
  if (key === "done") {
    text += " · " + target.selectedOptions[0].text + " · " + result.files.size + " " + ui.filesCount;
  } else if (key === "gpuDone" && !frame.hidden) {
    text += " · " + frame.width + " × " + frame.height;
  }
  status.textContent = text;
}
function translate() {
  const lang = location.pathname.endsWith("/zh.html") ? "zh" : "en";
  if (ui === translations[lang]) return;
  ui = translations[lang];
  document.documentElement.lang = lang === "zh" ? "zh-Hans" : "en";
  document.title = ui.pageTitle;
  const canonical = $('link[hreflang="' + document.documentElement.lang + '"]').href;
  $('link[rel="canonical"]').href = canonical;
  $('meta[property="og:url"]').content = canonical;
  $('meta[property="og:title"]').content = ui.pageTitle;
  $('meta[name="description"]').content = $('meta[property="og:description"]').content = ui.description;
  for (const el of document.querySelectorAll("[data-msg]")) el.textContent = ui[el.dataset.msg];
  for (const attr of ["aria-label", "title", "alt", "data-alt"]) {
    const marker = "data-msg-" + attr;
    for (const el of document.querySelectorAll("[" + marker + "]")) {
      el.setAttribute(attr, ui[el.getAttribute(marker)]);
    }
  }
  for (const a of document.querySelectorAll('a[href^="docs.html#"]')) {
    // Assigning a.hash would turn this into an absolute URL after one switch.
    a.setAttribute("href", a.getAttribute("href").replace(/#(en|zh)\//, "#" + lang + "/"));
  }
  $("#studio").alt = $('[data-pass][aria-pressed="true"]').dataset.alt;
  updateStatus(status.dataset.status);
  switchLink();
}
switchLink();
addEventListener("hashchange", switchLink);
addEventListener("popstate", translate);
locale.onclick = event => {
  if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  history.pushState(null, "", locale.href);
  translate();
  document.getElementById(location.hash.slice(1))?.scrollIntoView();
};

async function copy(text) {
  const notice = $("#notice");
  try {
    await navigator.clipboard.writeText(text);
    message(notice, "copied");
  } catch {
    message(notice, "copyFail");
  }
  notice.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => { notice.hidden = true; }, 2400);
}
$("#copy-source").onclick = () => copy(source.value);
$("#copy-code").onclick = () => copy(output.textContent);
for (const button of document.querySelectorAll(".copy-command")) {
  button.onclick = () => copy(button.previousElementSibling.textContent);
}

function sync() {
  highlight.scrollTop = numbers.scrollTop = source.scrollTop;
  highlight.scrollLeft = source.scrollLeft;
}
function colorize() {
  const text = source.value;
  const tokens = /#[^\n]*|"[^"\n]*"|[A-Za-z_]\w*(?=\()|\b\d+\.?\d*|\.\d+/g;
  let cursor = 0;
  highlight.replaceChildren();
  for (const match of text.matchAll(tokens)) {
    const token = match[0], span = document.createElement("span");
    span.className = token[0] === "#" ? "comment" : token[0] === '"' ? "string"
      : /^[\d.]/.test(token) ? "number" : "fn";
    span.textContent = token;
    highlight.append(text.slice(cursor, match.index), span);
    cursor = match.index + token.length;
  }
  highlight.append(text.slice(cursor) + "\n");
  numbers.textContent = text.split("\n").map((_, i) => i + 1).join("\n") + "\n";
  $(".editor").classList.add("active");
  sync();
}
source.onscroll = sync;

function show(panel, caption, state) {
  for (const el of [values, frame, sample, output, errorBox]) el.hidden = panel !== el;
  for (const el of [file, $("#copy-code"), $("#download")]) el.hidden = panel !== output;
  label.hidden = panel === output;
  if (caption) message(label, caption);
  updateStatus(state);
  status.classList.toggle("failed", panel === errorBox);
}
function tensor(array) {
  values.replaceChildren();
  if (array.length && array.length <= 10 && array.every(Number.isFinite)) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 320 156");
    svg.setAttribute("aria-hidden", "true");
    const top = Math.max(0, ...array), bottom = Math.min(0, ...array);
    const scale = 112 / (top - bottom || 1);
    const y = 22 + top * scale, step = 320 / array.length;
    for (const [i, value] of array.entries()) {
      const x = (i + .5) * step, w = Math.min(step * .67, 42);
      const bar = document.createElementNS(svg.namespaceURI, "rect");
      const h = Math.abs(value) * scale;
      for (const [key, v] of Object.entries({x: x - w / 2, width: w, rx: 4, height: Math.max(3, h),
        y: value > 0 ? y - h : y, fill: value === 0 ? "#a6bcb3" : value > 0 ? "#00866a" : "#dd603d"})) {
        bar.setAttribute(key, v);
      }
      svg.append(bar);
      if (String(value).length < 5) {
        const text = document.createElementNS(svg.namespaceURI, "text");
        text.textContent = value;
        text.setAttribute("x", x);
        text.setAttribute("y", value >= 0 ? y - h - 8 : y + h + 17);
        text.setAttribute("text-anchor", "middle");
        text.setAttribute("font-size", 14);
        text.setAttribute("fill", "#294d44");
        svg.append(text);
      }
    }
    values.append(svg);
  }
  const line = document.createElement("code");
  const first = Array.from(array.slice(0, 50), v => Number(v.toPrecision(6)));
  line.textContent = "[" + first.join(", ") + (array.length > 50 ? ", …" : "") + "]";
  values.append(line);
}

function preview() {
  result = null;
  const original = source.value === examples[current];
  if (current === "affine") tensor(inputs.map(x => Math.max(0, x * 2 + 1)));
  else sample.src = "assets/docs/" + current + ".png";
  show(current === "affine" ? values : sample, "reference", original ? "ready" : "modified");
}
function selectExample(button) {
  current = button.dataset.example;
  pressed("[data-example]", button);
  $("#name").textContent = current + ".ff";
  $(".input-hint").hidden = current !== "affine";
  source.value = drafts.get(current);
  source.scrollTop = source.scrollLeft = 0;
  colorize();
  preview();
}
for (const button of document.querySelectorAll("[data-example]")) {
  button.onclick = () => selectExample(button);
}
$("#reset-source").onclick = () => {
  drafts.set(current, examples[current]);
  selectExample($('[data-example][aria-pressed="true"]'));
};
source.oninput = () => {
  drafts.set(current, source.value);
  colorize();
  preview();
};
source.onkeydown = event => {
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    execute(true);
  }
};
target.onchange = () => { if (result) preview(); };

function displayFile() {
  const bytes = result.files.get(file.value);
  if (/\.(spv|uniform|indices|vertices|rgba|bin)$/.test(file.value)) {
    const rows = [];
    for (let i = 0; i < Math.min(8192, bytes.length); i += 16) {
      rows.push(i.toString(16).padStart(6, "0") + "   " +
        Array.from(bytes.subarray(i, i + 16), b => b.toString(16).padStart(2, "0")).join(" "));
    }
    output.textContent = bytes.length + " bytes\n\n" + rows.join("\n") + (bytes.length > 8192 ? "\n…" : "");
  } else {
    output.textContent = new TextDecoder().decode(bytes);
  }
  output.scrollTop = output.scrollLeft = 0;
}
file.onchange = displayFile;
function exported(program) {
  result = program;
  const names = [...program.files.keys()];
  file.replaceChildren(...names.map(name => new Option(name, name)));
  file.value = names.find(s => /(?:kernel_\d+|\.frag)\.(?:hlsl|metal|wgsl|comp)$|\.frag$/.test(s))
    ?? names.find(s => s.endsWith(".hpp")) ?? names[0];
  displayFile();
  show(output, "", "done");
}
$("#download").onclick = () => {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(archive(result.files));
  a.download = "ffgpu-" + current + "-" + target.value + ".zip";
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
};

class PlaygroundError extends Error {
  constructor(key) {
    super(ui[key]);
    this.key = key;
  }
}

function build(run) {
  return new Promise((resolve, reject) => {
    worker ??= new Worker(compilerURL, {type: "module"});
    function fail(key) {
      worker.terminate();
      worker = null;
      reject(new PlaygroundError(key));
    }
    const stop = setTimeout(() => fail("timeout"), 30000);
    worker.onerror = () => { clearTimeout(stop); fail("busyFailed"); };
    worker.onmessage = ({data}) => {
      clearTimeout(stop);
      if (data.program) resolve(data.program);
      else reject(data.limit ? new PlaygroundError("tooLarge") : new Error(data.error));
    };
    worker.postMessage({source: source.value, name: current, graphics: current !== "affine", run,
                        target: run ? "webgpu" : target.value});
  });
}

async function executeGPU(program) {
  const manifest = program.manifest;
  const args = {};
  const tensors = manifest.inputs?.filter(input => input.name !== undefined) ?? [];
  if (manifest.kind === "compute" && tensors.length) {
    if (tensors.length !== 1 || tensors[0].name !== "x" || manifest.slot_bytes[tensors[0].slot] !== inputs.length * 4) {
      throw new PlaygroundError("inputError");
    }
    args.x = new Float32Array(inputs);
  }
  if (!navigator.gpu) throw new PlaygroundError("noGpu");
  updateStatus("running");
  const {Runtime} = await import("./browser/ffgpu.mjs");
  // Pass the already compiled package to the runtime. No second WASM download.
  const {requestGraphicsDevice} = await import("./browser/render.mjs");
  const adapter = await navigator.gpu.requestAdapter();
  if (!adapter) throw new PlaygroundError("noGpu");
  const gpu = new Runtime(null, await requestGraphicsDevice(adapter), true);
  try {
    const data = await gpu.run(program, args);
    if (manifest.kind === "compute") {
      tensor(data);
      show(values, "result", "gpuDone");
    } else {
      const pixels = manifest.kind === "scene" ? data.color : data;
      frame.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(pixels), frame.width, frame.height), 0, 0);
      show(frame, "result", "gpuDone");
    }
  } finally {
    gpu.destroy();
  }
}


async function execute(onGPU) {
  if (busy) return;
  busy = true;
  const controls = [run, compile, target, $("#reset-source"), ...document.querySelectorAll("[data-example]")];
  for (const el of controls) el.disabled = true;
  source.readOnly = true;
  preview();
  updateStatus("busy");
  try {
    const program = await build(onGPU);
    if (onGPU) await executeGPU(program);
    else exported(program);
  } catch (error) {
    if (error instanceof PlaygroundError) message(errorBox, error.key);
    else {
      // Keep compiler and driver diagnostics verbatim across languages.
      delete errorBox.dataset.msg;
      errorBox.textContent = error.message;
    }
    show(errorBox, "error", "error");
  } finally {
    for (const el of controls) el.disabled = false;
    source.readOnly = false;
    busy = false;
  }
}
run.onclick = () => execute(true);
compile.onclick = () => execute(false);
selectExample($("[data-example]"));
