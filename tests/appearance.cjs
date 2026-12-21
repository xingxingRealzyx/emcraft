// Run from the repository root after cargo build --release. The browser uses
// local assets only. Supply EMCRAFT_CHROMIUM to test a specific Chromium.
"use strict";
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { spawnSync } = require("node:child_process");
const root = path.resolve(__dirname, "..");
const output = path.resolve(root, "target/appearance");
const cli = process.env.EMCRAFT_CLI || path.resolve(root, "target/release/emcraft");
const fixture = fs.readFileSync(path.resolve(root, "examples/guarded-patch-report.json"), "utf8");
fs.mkdirSync(output, { recursive: true });

async function check(browser) {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
    colorScheme: "dark",
  });
  const errors = [],
    sent = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });
  page.setDefaultTimeout(6000);
  await page.exposeFunction("hostRequest", ({ action, id, text }) => {
    sent.push(action);
    if (action === "pcbExample") return { id, ok: true, text: fixture };
    assert.ok(["solve", "validate"].includes(action), action);
    const result = spawnSync(cli, [action, "-"], {
      input: text,
      encoding: "utf8",
      maxBuffer: 8 << 20,
    });
    if (result.error) throw result.error;
    return {
      id,
      ok: result.status === 0,
      text: result.status === 0 ? result.stdout : result.stderr,
    };
  });
  await page.addInitScript(() => {
    window.webkit = {
      messageHandlers: {
        emcraft: {
          postMessage(request) {
            if (request.id) window.hostRequest(request).then(window.emcraftReceive);
          },
        },
      },
    };
    window.canvasLabels = {};
    const paint = CanvasRenderingContext2D.prototype.fillText;
    CanvasRenderingContext2D.prototype.fillText = function (value, ...args) {
      if (this.canvas.id) (window.canvasLabels[this.canvas.id] ??= []).push(value);
      paint.call(this, value, ...args);
    };
  });
  const click = (selector) => page.locator(selector).click();
  const value = (selector) => page.locator(selector).inputValue();
  const text = (selector) => page.locator(selector).textContent();
  const screenshot = (name) => page.screenshot({ path: path.join(output, "em-" + name + ".png") });
  const ready = () => page.waitForSelector("#switch-pcb:enabled");
  const profile = (lang, theme) =>
    page.waitForSelector('html[lang="' + lang + '"][data-theme="' + theme + '"]');
  const switchTo = async (lang, theme) => {
    await click("#appearanceOpen");
    if (lang) await click('[data-appearance-language="' + lang + '"]');
    if (theme) await click('[data-appearance-theme="' + theme + '"]');
    await click("#appearanceClose");
  };
  const verify = async (en = true) => {
    const result = await page.evaluate(() => {
      const widths = [],
        labels = [];
      for (const el of document.body.querySelectorAll("*")) {
        if (el.closest("#appearanceDialog,#appearanceOpen,[translate=no]")) continue;
        const fragments = Array.from(el.childNodes)
          .filter((n) => n.nodeType === 3)
          .map((n) => n.data);
        const label = [
          el.title,
          el.getAttribute("aria-label"),
          el.getAttribute("placeholder"),
          ...fragments,
        ].join(" ");
        if (/\p{Script=Han}/u.test(label)) labels.push([el.id || el.tagName, label.trim()]);
        if (
          el.clientWidth &&
          el.scrollWidth > el.clientWidth + 1 &&
          !el.matches("input,select,#fixture-path span,#state,#pcb-badge,#field-status")
        ) {
          widths.push([el.id || el.tagName, el.scrollWidth - el.clientWidth]);
        }
      }
      return { widths, labels, width: document.body.scrollWidth, viewport: window.innerWidth };
    });
    assert.equal(result.width, result.viewport);
    assert.deepEqual(result.widths, []);
    if (en) assert.deepEqual(result.labels, []);
    assert.deepEqual(errors, []);
  };
  const snapshot = () =>
    page.evaluate(() => ({
      model: read(),
      dirty: dirty(),
      marker: marker?.mhz,
      probe: $("near-xy").textContent,
      plane: $("near-plane").value,
      kind: $("near-kind").value,
      active: document.querySelector('#pcb-views button[aria-pressed="true"]')?.id,
      sameReport: report === window.reportBefore,
    }));

  await page.goto(pathToFileURL(path.resolve(root, "ui/index.html")).href);
  await ready();
  await profile("zh-CN", "dark");
  assert.deepEqual(sent, ["solve"]);
  await page.emulateMedia({ colorScheme: "light" });
  await profile("zh-CN", "light");
  await screenshot("dipole-light-zh");
  await page.press("#curve", "ArrowRight");
  assert.match(await text("#badge"), /2455/);
  await page.evaluate(() => {
    window.reportBefore = report;
    window.canvasLabels = {};
  });
  const first = await snapshot();
  await click("#appearanceOpen");
  assert.equal(await page.getAttribute('[data-appearance-theme="system"]', "aria-pressed"), "true");
  await click('[data-appearance-language="en"]');
  await click('[data-appearance-theme="dark"]');
  await profile("en", "dark");
  assert.equal(await text("#appearanceTitle"), "Appearance & Language");
  await screenshot("dialog-dark-en");
  await click("#appearanceClose");
  assert.deepEqual(await snapshot(), first);
  assert.equal(await value("#name"), "2.45 GHz dipole");
  assert.equal(await page.getAttribute("#name", "aria-label"), "Project name");
  assert.ok((await page.evaluate(() => canvasLabels.pattern)).includes("Relative power"));
  assert.ok((await page.evaluate(() => canvasLabels.curve)).includes("Frequency (MHz)"));
  assert.deepEqual(sent, ["solve"]);
  await verify();
  await page.reload();
  await ready();
  await profile("en", "dark");
  await verify();
  await page.emulateMedia({ colorScheme: "dark" });
  await switchTo(null, "light");
  await profile("en", "light");
  await switchTo(null, "system");
  await profile("en", "dark");

  // A native open request waits behind the dynamically mounted modal, then
  // re-enters the host path once. Project text matching a UI key stays literal.
  const external = { ...first.model, name: "工程名称" };
  await click("#appearanceOpen");
  await page.evaluate((model) => window.emcraftOpen(JSON.stringify(model)), external);
  assert.notEqual(await value("#name"), external.name);
  await click("#appearanceClose");
  await page.waitForFunction(
    (name) => document.getElementById("name").value === name,
    external.name,
  );
  await ready();
  assert.deepEqual(sent, ["solve", "solve", "solve"]);
  await switchTo("zh", "light");
  await switchTo("en", "dark");
  assert.equal(await value("#name"), external.name);
  assert.equal((await snapshot()).dirty, false);
  await page.fill("#length_mm", "0.8");
  await click('[data-command="solve"]');
  await ready();
  assert.match(await text("#state"), /96/);
  await verify();
  await switchTo("zh", "system");
  assert.match(await text("#state"), /细线/);
  await switchTo("en");
  await page.fill("#name", "我的工程");
  const edited = await snapshot();
  await switchTo("zh", "system");
  assert.equal(await value("#name"), "我的工程");
  assert.match(await text("#state"), /参数有改动/);
  assert.deepEqual(await snapshot(), edited);
  page.once("dialog", (dialog) => dialog.accept());
  await click("#switch-pcb");
  await page.waitForSelector("body.pcb");
  await ready();
  await verify(false);
  await screenshot("board-dark-zh");
  await switchTo("en");
  await verify();
  await click("#view-near");
  await page.selectOption("#near-plane", "1");
  await page.selectOption("#near-kind", "h_a_m");
  await page.press("#near-field", "ArrowLeft");
  await page.evaluate(() => {
    window.reportBefore = report;
  });
  const before = await snapshot();
  assert.ok(before.probe.length);
  const solved = sent.length;
  await switchTo("zh", "light");
  await switchTo("en", "dark");
  assert.deepEqual(await snapshot(), before);
  await screenshot("near-dark-en");

  for (const size of [
    { width: 1440, height: 900 },
    { width: 1024, height: 700 },
  ]) {
    await page.setViewportSize(size);
    for (const id of ["view-board", "view-near", "view-far", "view-mesh"]) {
      await click("#" + id);
      await verify();
      if (id === "view-board") await screenshot("board-" + size.width + "-en");
    }
    await click("#precision-open");
    await page.fill('#precision input[name="passes"]', "5");
    await page.evaluate(() => window.openCraftAppearance());
    await click('[data-appearance-language="zh"]');
    await click('[data-appearance-language="en"]');
    await click("#appearanceClose");
    assert.equal(await value('#precision input[name="passes"]'), "5");
    await click("#precision-reset");
    for (const tab of ["settings", "reference", "port", "iterations", "results"]) {
      await click("#precision-" + tab);
      await verify();
    }
    assert.match(await text("#acceptance-notes"), /No external reference/);
    await screenshot("acceptance-" + size.width + "-en");
    await click("#precision-close");
    for (const id of ["stack", "coax", "components", "diagnostics"]) {
      await click("#" + id + "-open");
      await verify();
      if (id === "components") {
        await click("#add-component");
        await page.fill('#component-list input[name="name"]', "工程名称");
        await page.evaluate(() => window.openCraftAppearance());
        await click('[data-appearance-language="zh"]');
        await click('[data-appearance-language="en"]');
        await click("#appearanceClose");
        assert.equal(await value('#component-list input[name="name"]'), "工程名称");
      }
      if (id === "stack") {
        await click("#add-dielectric");
        await click("#stack-materials");
        await click("#add-lamina");
      }
      await verify();
      await click("#" + id + "-close");
    }
    await switchTo("zh", "light");
    await verify(false);
    await switchTo("en", "dark");
    await verify();
  }
  assert.equal(sent.length, solved);
  assert.deepEqual(await page.evaluate(() => read()), before.model);
  await click("#switch-dipole");
  await ready();
  await switchTo("zh", "system");
  await switchTo("en", "dark");
  assert.equal(await value("#name"), "2.45 GHz dipole");
  await verify();
  assert.equal(
    await page.evaluate(() => emT("工程名称 穿过馈电端口")),
    "工程名称 crosses the feed port",
  );
  assert.equal(
    await page.evaluate(() => emT("Touchstone 第 12 行，频率缺失或不是有限数值")),
    "Touchstone line 12, Frequency missing or non-finite",
  );
  await click('[data-command="new"]');
  await ready();
  assert.equal(await value("#name"), "Untitled dipole");
  await verify();
  console.log("EMCraft appearance passed, solver requests:", sent.join(", "));
}
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.EMCRAFT_CHROMIUM });
  try {
    await check(browser);
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
