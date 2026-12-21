// Translate the presentation layer only. Solver inputs, option values, host
// messages and serialized projects always use the original data.
(() => {
  "use strict";
  const catalog = window.emEnglish;
  const english = () => document.documentElement.lang === "en";
  const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const keys = Object.keys(catalog).sort((a, b) => b.length - a.length);
  // The solver returns complete diagnostics with interpolated measurements.
  // Match them before the shorter terms used for composed labels and legends.
  const diagnostics = keys
    .filter((k) => k.includes("{"))
    .map((key) => ({
      pattern: new RegExp(
        "^" +
          key
            .split(/{[^}]*}/)
            .map(escape)
            .join("(.+?)") +
          "$",
      ),
      fields: key.match(/{[^}]*}/g),
      format: catalog[key],
    }));
  const phrases = new RegExp(
    keys
      .filter((k) => !k.includes("{"))
      .map(escape)
      .join("|"),
    "gu",
  );
  const han = /\p{Script=Han}/u;

  function translate(source) {
    if (!source || !english() || !han.test(source)) return source;
    const text = source.trim();
    if (Object.hasOwn(catalog, text)) return source.replace(text, () => catalog[text]);
    for (const { pattern, fields, format } of diagnostics) {
      const groups = text.match(pattern);
      if (!groups) continue;
      // Component names can be arbitrary, including localized UI terms.
      return format.replace(/\$(\d)/g, (_, i) => {
        const value = groups[i];
        return ["{e}", "{why}", "{label}"].includes(fields[i - 1]) ? translate(value) : value;
      });
    }
    return source
      .replace(phrases, (key, i) => {
        const before = source[i - 1],
          after = source[i + key.length];
        const left = before && /[\p{Script=Han}\d]/u.test(before) && !/^[，。]/.test(key);
        const right = after && /[\p{Script=Han}\d]/u.test(after);
        return (left ? " " : "") + catalog[key] + (right ? " " : "");
      })
      .replace(/[、，]/g, ", ")
      .replace(/。/g, ". ")
      .replace(/ +([,.])/g, "$1")
      .replace(/ {2,}/g, " ");
  }
  window.emT = translate;

  let palette = {};
  window.emColor = (key) =>
    (palette[key] ??= getComputedStyle(document.documentElement)
      .getPropertyValue("--" + key)
      .trim());

  // Keep a reversible source for each live label. This also handles report
  // fragments and dialogs created after startup, without rebuilding a form,
  // invalidating the solution or losing focus, selection or a draft.
  const originals = new WeakMap();
  window.emSource = (node, attr = "") =>
    originals.get(node)?.[attr]?.source ?? (attr ? node.getAttribute(attr) : node.data);
  const attributes = ["title", "aria-label", "aria-valuetext", "placeholder"];
  const excluded = "#appearanceDialog,#appearanceOpen,script,style,[translate=no]";
  function render(node, attr = "", formatter) {
    const value = attr ? node.getAttribute(attr) : node.data;
    if (value == null) return;
    const labels = originals.get(node) || {};
    const previous = labels[attr];
    const unchanged = previous && previous.display === value;
    const source = unchanged ? previous.source : value;
    const format = formatter || (unchanged && previous.format);
    if (!format && !han.test(source)) {
      delete labels[attr];
      return;
    }
    const display = format ? format() : translate(source);
    labels[attr] = { source, display, format };
    originals.set(node, labels);
    if (value === display) return;
    if (attr) node.setAttribute(attr, display);
    else node.data = display;
  }
  window.emLayerName = (layer) => (layer.rectangular ? translate(layer.name) : layer.name);

  // Use explicit formatters for labels that combine localized text with
  // literal values (file names, layer names, user-defined references).
  window.emLabel = (element, format, attr) => {
    if (attr) {
      element.setAttribute(attr, format());
      render(element, attr, format);
    } else {
      element.textContent = format();
      if (element.firstChild) render(element.firstChild, "", format);
    }
  };
  function visit(node) {
    if (node.nodeType === Node.TEXT_NODE) {
      render(node);
    } else if (node.nodeType === Node.ELEMENT_NODE && !node.matches(excluded)) {
      for (const attr of attributes) if (node.hasAttribute(attr)) render(node, attr);
      for (const child of node.childNodes) visit(child);
    }
  }
  visit(document.body);
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      const node = record.target;
      const parent = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
      if (!parent?.isConnected || parent.closest(excluded)) continue;
      if (record.type === "childList") {
        for (const child of record.addedNodes) if (child.isConnected) visit(child);
      } else render(node, record.attributeName || "");
    }
  });
  observer.observe(document.body, {
    subtree: true,
    characterData: true,
    childList: true,
    attributeFilter: attributes,
  });
  window.addEventListener("appearancechange", () => {
    palette = {};
    visit(document.body);
  });
})();
