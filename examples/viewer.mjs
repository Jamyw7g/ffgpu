// Embedded in the offline image and scene viewers. Translate UI labels
// only. User files, source text, shader names and device errors stay intact.
export function viewerLanguage(catalog) {
  const chinese = new Map(catalog.trim().split(/\r?\n/).map(line => line.split("\t")));
  const initial = document.documentElement.lang;
  const button = document.getElementById("language");
  const bindings = new Map();
  const attributes = new Map();
  let zh;
  const translate = key => zh ? chinese.get(key) ?? key : key;
  function text(node, key, suffix = "") {
    bindings.set(node, [key, suffix]);
    node.textContent = translate(key) + suffix;
  }
  function attribute(node, name, key) {
    if (!attributes.has(node)) attributes.set(node, new Map());
    attributes.get(node).set(name, key);
    node.setAttribute(name, translate(key));
  }
  function refresh() {
    zh = location.hash === "#zh" || (location.hash !== "#en" && initial === "zh-Hans");
    document.documentElement.lang = zh ? "zh-Hans" : "en";
    button.lang = zh ? "en" : "zh-Hans";
    button.textContent = zh ? "English" : chinese.get("Simplified Chinese");
    for (const [node, [key, suffix]] of bindings) node.textContent = translate(key) + suffix;
    for (const [node, attrs] of attributes) {
      for (const [name, key] of attrs) node.setAttribute(name, translate(key));
    }
    for (const a of document.querySelectorAll("nav a")) a.hash = zh ? "zh" : "en";
  }
  for (const el of document.querySelectorAll("[data-label]")) text(el, el.textContent);
  for (const name of ["aria-label", "alt"]) {
    for (const el of document.querySelectorAll("[" + name + "]")) attribute(el, name, el.getAttribute(name));
  }
  button.onclick = () => { location.hash = zh ? "en" : "zh"; };
  addEventListener("hashchange", refresh);
  refresh();
  return {text, attribute};
}
