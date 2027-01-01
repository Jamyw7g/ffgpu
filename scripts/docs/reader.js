"use strict";
const $ = selector => document.querySelector(selector);
const book = JSON.parse($("#book").textContent);
const assets = JSON.parse($("#assets").textContent);
const chapters = Object.values(book.groups).flat();
const initial = document.documentElement.lang === "zh-Hans" ? "zh" : "en";
const article = $("article");
const finder = $("#finder");
const viewer = $("#file");
const query = $("#query");
const results = $("#results");
let lang, current, words, headings = [], activeIndex = -1;
let matches = [], selection = 0, downloadUrl;
const searchIndex = new Map();

function node(tag, text, cls) {
  const el = document.createElement(tag);
  if (text !== undefined) el.textContent = text;
  if (cls) el.className = cls;
  return el;
}
function icon(id) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(svg.namespaceURI, "use");
  use.setAttribute("href", "#" + id);
  svg.append(use);
  return svg;
}
function link(label, href, cls) {
  const a = node("a", label, cls);
  a.href = "#" + href;
  return a;
}
function closeMenu() {
  document.body.classList.remove("open");
  $("#shade").hidden = true;
  $("#menu").setAttribute("aria-expanded", "false");
}
function locationKey() {
  return lang + "/" + current;
}
function translate() {
  words = book.ui[lang];
  document.documentElement.lang = lang === "en" ? "en" : "zh-Hans";
  $("#brand").href = document.documentElement.dataset.site
    ? (lang === "zh" ? "zh.html" : "./") : "#" + lang + "/home";
  $("#version").textContent = "v" + book.version;
  $("#search span").textContent = words.search;
  $("#search").setAttribute("aria-label", words.search);
  $("#menu").setAttribute("aria-label", words.menu);
  $("#shade").setAttribute("aria-label", words.cancel);
  $("#language span").textContent = book.ui[lang === "en" ? "zh" : "en"].locale;
  $("#language").lang = $("#language").hreflang = lang === "en" ? "zh-Hans" : "en";
  query.placeholder = words.shortcut;
  query.setAttribute("aria-label", words.search);
  finder.setAttribute("aria-label", words.search);
  $("#save").textContent = words.download;
  for (const button of document.querySelectorAll(".close")) button.setAttribute("aria-label", words.cancel);
}
function navigation() {
  const nav = $("#nav");
  nav.replaceChildren();
  const crumb = $("#crumb");
  crumb.replaceChildren(link(words.title, lang + "/home"), node("span", "/"));
  for (const [group, items] of Object.entries(book.groups)) {
    nav.append(node("p", words[group]));
    if (items.includes(current)) crumb.append(words[group]);
    for (const key of items) {
      const a = link(words[key], lang + "/" + key);
      if (key === current) a.setAttribute("aria-current", "page");
      nav.append(a);
    }
  }
  const refs = fileLink("examples/", words.sources);
  refs.id = "sources";
  refs.append(icon("arrow"));
  nav.append(refs);
  const pos = chapters.indexOf(current);
  const footer = $("footer");
  footer.replaceChildren();
  for (const [direction, offset] of [["previous", -1], ["next", 1]]) {
    const other = chapters[pos + offset];
    if (!other) continue;
    const a = link("", lang + "/" + other, direction);
    a.append(node("small", words[direction]), offset > 0 ? words[other] + " →" : "← " + words[other]);
    footer.append(a);
  }
  $("#up").href = "#" + locationKey();
  $("#up").textContent = "↑  " + words.top;
}
function sectionTracker() {
  let index = 0;
  const top = $("header").getBoundingClientRect().bottom + 40;
  headings.forEach((el, i) => { if (el.getBoundingClientRect().top < top) index = i; });
  if (window.scrollY > 0 && window.scrollY + innerHeight >= document.documentElement.scrollHeight - 2) index = headings.length - 1;
  if (index === activeIndex) return;
  activeIndex = index;
  document.querySelectorAll("#contents a").forEach((a, i) => {
    if (i + 1 === index) {
      a.setAttribute("aria-current", "location");
      const sidebar = $("aside");
      if (a.offsetTop < sidebar.scrollTop || a.offsetTop + a.offsetHeight > sidebar.scrollTop + sidebar.clientHeight) {
        sidebar.scrollTop = Math.max(0, a.offsetTop - sidebar.clientHeight / 3);
      }
    }
    else a.removeAttribute("aria-current");
  });
  const other = (lang === "zh" ? "en" : "zh") + "/" + current;
  const section = book.pages[other].headings[index];
  $("#language").href = "#" + other + (index && section ? "/" + section.id : "");
}
function outline() {
  headings = [...article.querySelectorAll("h1,h2,h3")];
  const contents = $("#contents");
  contents.replaceChildren(node("p", words.onPage));
  const mobile = node("div", undefined, "subpages");
  for (const h of headings.slice(1)) {
    const href = locationKey() + "/" + h.id;
    const item = link(h.textContent, href, h.tagName === "H3" ? "sub" : "");
    contents.append(item);
    if (h.tagName === "H2") mobile.append(item.cloneNode(true));
    h.replaceChildren(link(h.textContent, href));
  }
  $("#nav a[aria-current]").after(mobile);
  activeIndex = -1;
}
function highlight(code, source) {
  const parts = /(#.*)|("(?:[^"\\]|\\.)*")|(\b[a-zA-Z_]\w*(?=\())|((?:\b\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)/g;
  const tokens = [];
  let prev = 0;
  for (const m of source.matchAll(parts)) {
    tokens.push(source.slice(prev, m.index), node("span", m[0],
        m[1] ? "t-comment" : m[2] ? "t-string" : m[3] ? "t-fn" : "t-n"));
    prev = m.index + m[0].length;
  }
  code.replaceChildren(...tokens, source.slice(prev));
}
function codeBlock(pre, language) {
  const code = pre.querySelector("code");
  const source = code.textContent;
  const box = node("div", undefined, "block");
  const bar = node("div", undefined, "codebar");
  const button = node("button");
  const label = node("span", words.copy);
  button.append(icon("copy"), label);
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(source);
      label.textContent = words.copied;
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      label.textContent = words.copyHint;
    }
    setTimeout(() => { label.textContent = words.copy; }, 1800);
  };
  const names = {ff: "FFGPU", cpp: "C++", js: "JavaScript", sh: "Shell", mjs: "JavaScript", rs: "Rust",
    mm: "Objective-C++", objc: "Objective-C", powershell: "PowerShell", text: "Text"};
  bar.append(node("span", names[language] || language || "Text"), button);
  pre.replaceWith(box);
  box.append(bar, pre);
  if (language === "ff") highlight(code, source);
}
function render() {
  const page = book.pages[locationKey()];
  translate();
  navigation();
  document.title = words[current] + " · FFGPU " + book.version;
  article.innerHTML = page.html;
  for (const img of article.querySelectorAll("img")) {
    img.src = assets[img.dataset.image].url;
    img.decoding = "async";
  }
  for (const table of article.querySelectorAll("table")) {
    const box = node("div", undefined, "grid");
    const columns = [...table.querySelectorAll("th")];
    if (columns.length && !table.querySelector("img")) {
      box.classList.add(current === "compatibility" && columns.length === 5 ? "matrix" : "data");
      for (const row of table.tBodies[0].rows) {
        for (const field of row.cells) {
          field.dataset.label = columns[field.cellIndex].textContent;
        }
      }
    } else if (table.querySelector("img")) box.classList.add("figures");
    box.tabIndex = 0;
    table.replaceWith(box);
    box.append(table);
  }
  for (const pre of article.querySelectorAll("pre")) {
    codeBlock(pre, pre.firstElementChild.className.replace(/^language-/, ""));
  }
  outline();
}
function route() {
  let parts;
  try { parts = decodeURIComponent(location.hash.slice(1)).split("/"); } catch { parts = []; }
  const [locale, name, slug] = parts;
  const valid = book.pages[locale + "/" + name];
  const fallback = locale === "en" || locale === "zh" ? locale : initial;
  const target = valid ? locale + "/" + name : fallback + "/language";
  closeMenu();
  finder.close();
  viewer.close();
  if (target !== locationKey()) {
    [lang, current] = target.split("/");
    render();
  }
  const heading = headings.find(h => h.id === slug);
  if (heading) heading.scrollIntoView();
  else window.scrollTo(0, 0);
  sectionTracker();
}
function fileLink(path, title) {
  const a = link(title, "file/" + path);
  a.dataset.file = path;
  return a;
}
function releaseDownload() {
  if (downloadUrl) URL.revokeObjectURL(downloadUrl);
  downloadUrl = null;
}
function openFile(path) {
  closeMenu();
  releaseDownload();
  const data = assets[path];
  const panel = $("#source");
  const save = $("#save");
  $("#filename").textContent = path;
  panel.replaceChildren();
  save.hidden = !data;
  if (!data) {
    const dirs = new Set();
    const files = [];
    for (const key of Object.keys(assets)) {
      if (!key.startsWith(path)) continue;
      const rest = key.slice(path.length);
      if (rest.includes("/")) dirs.add(rest.split("/")[0] + "/");
      else files.push(rest);
    }
    for (const entry of [...dirs, ...files]) panel.append(fileLink(path + entry, entry));
  } else {
    save.download = path.split("/").pop();
    if (data.url) {
      save.href = data.url;
      if (path.endsWith(".png")) {
        const image = node("img");
        image.src = data.url;
        image.alt = path;
        panel.append(image);
      } else {
        panel.append(node("p", "GLB  ·  " + Math.round(data.size / 1024) + " KiB"));
      }
    } else {
      downloadUrl = URL.createObjectURL(new Blob([data.text], {type: "text/plain;charset=utf-8"}));
      save.href = downloadUrl;
      const pre = node("pre");
      pre.append(node("code", data.text));
      panel.append(pre);
      codeBlock(pre, path.split(".").pop());
    }
  }
  panel.scrollTop = 0;
  if (!viewer.open) viewer.showModal();
}
function getIndex() {
  if (searchIndex.has(lang)) return searchIndex.get(lang);
  const entries = [];
  const template = document.createElement("template");
  for (const name of chapters) {
    const path = lang + "/" + name;
    template.innerHTML = book.pages[path].html;
    let entry;
    for (const el of template.content.children) {
      if (/^H[123]$/.test(el.tagName)) {
        const sub = el.tagName !== "H1";
        entry = {title: words[name] + (sub ? "  /  " + el.textContent : ""),
                 path: path + (sub ? "/" + el.id : ""), text: ""};
        entries.push(entry);
      } else if (entry) {
        entry.text += " " + el.textContent.replace(/\s+/g, " ");
      }
    }
  }
  searchIndex.set(lang, entries);
  return entries;
}
function emphasize(target, text, term) {
  const i = term ? text.toLowerCase().indexOf(term) : -1;
  if (i < 0) target.textContent = text;
  else target.append(text.slice(0, i), node("mark", text.slice(i, i + term.length)), text.slice(i + term.length));
}
function selectResult(i, scroll = false) {
  if (!matches.length) return;
  selection = (i + matches.length) % matches.length;
  matches.forEach((item, index) => item.classList.toggle("selected", index === selection));
  if (scroll) matches[selection].scrollIntoView({block: "nearest"});
}
function search() {
  results.replaceChildren();
  matches = [];
  const term = query.value.toLowerCase().trim();
  const found = getIndex().map(item => ({...item, heading: item.title.toLowerCase().includes(term),
    index: item.text.toLowerCase().indexOf(term)})).filter(item =>
      term ? item.heading || item.index >= 0 : item.path.split("/").length === 2);
  found.sort((a, b) => Number(b.heading) - Number(a.heading));
  for (const item of found) {
    const result = link("", item.path);
    const label = node("strong");
    emphasize(label, item.title, term);
    result.append(label);
    if (term && item.text.length) {
      const start = Math.max(0, item.index - 35);
      const end = start + 130;
      const summary = node("span");
      emphasize(summary, (start ? "…" : "") + item.text.slice(start, end) +
        (end < item.text.length ? "…" : ""), term);
      result.append(summary);
    }
    const i = matches.length;
    result.onpointermove = () => selectResult(i);
    matches.push(result);
    results.append(result);
  }
  if (!matches.length) results.append(node("p", words.empty));
  results.scrollTop = 0;
  selectResult(0);
}
function openSearch() {
  closeMenu();
  query.value = "";
  search();
  finder.showModal();
  query.focus();
}
query.oninput = search;
query.onkeydown = event => {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    selectResult(selection + (event.key === "ArrowDown" ? 1 : -1), true);
  }
  if (event.key === "Enter" && matches[selection]) matches[selection].click();
};
$("#search").onclick = openSearch;
$("#menu").onclick = () => {
  if (document.body.classList.contains("open")) return closeMenu();
  document.body.classList.add("open");
  $("#menu").setAttribute("aria-expanded", "true");
  $("#shade").hidden = false;
  $("#nav a[aria-current]").scrollIntoView({block: "nearest"});
};
$("#shade").onclick = closeMenu;
for (const dialog of [finder, viewer]) {
  dialog.querySelector(".close").onclick = () => dialog.close();
  dialog.onclick = event => { if (event.target === dialog) dialog.close(); };
}
viewer.onclose = releaseDownload;
document.addEventListener("keydown", event => {
  if (event.key === "Escape") closeMenu();
  if (event.key === "/" && !event.ctrlKey && !event.metaKey && !event.altKey && !finder.open && !viewer.open) {
    event.preventDefault();
    openSearch();
  }
});
document.addEventListener("click", event => {
  const anchor = event.target.closest("a");
  if (!anchor) return;
  if (anchor.dataset.file) {
    event.preventDefault();
    openFile(anchor.dataset.file);
    return;
  }
  if (anchor.hash && anchor.getAttribute("href")?.startsWith("#") && !event.metaKey && !event.ctrlKey) {
    closeMenu();
    finder.close();
    if (anchor.hash === location.hash) {
      event.preventDefault();
      route();
    }
  }
});
if ("scrollRestoration" in history) history.scrollRestoration = "manual";
window.addEventListener("hashchange", route);
window.addEventListener("scroll", sectionTracker, {passive: true});
window.addEventListener("resize", () => { if (innerWidth > 840) closeMenu(); });
route();
