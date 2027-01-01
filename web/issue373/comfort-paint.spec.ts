import { expect } from "@playwright/test";
import { MODES, open, record, state, test, typeUnlabelled } from "../e2e/comfort-geometry";
import { measurePaint } from "../e2e/comfort-paint";

const CONTROLS = [
  { text: "fixed underlined pass", verdict: "pass", min: 20.9, max: 21.1 },
  { text: "fixed simple pass", verdict: "pass", min: 20.9, max: 21.1 },
  { text: "fixed gradient pass", verdict: "pass", min: 4.5, max: 5 },
  { text: "fixed gradient fail", verdict: "fail", min: 1, max: 1.01 },
  { text: "fixed group opacity pass", verdict: "pass", min: 5, max: 6 },
  { text: "fixed group opacity fail", verdict: "fail", min: 3.8, max: 4.1 },
  { text: "fixed parent fixed inherited child", verdict: "pass", min: 20.9, max: 21.1 },
  { text: "fixed inherited child", verdict: "pass", min: 20.9, max: 21.1 },
] as const;

const UNSUPPORTED = [
  { text: "fixed gradient glyph", reason: "gradient-text-unsupported" },
  { text: "fixed filtered text", reason: "paint-filter-unsupported" },
  { text: "fixed transparent text", reason: "transparent-foreground" },
] as const;

async function calibrate(page: Parameters<typeof measurePaint>[0]) {
  await page.locator("main").evaluate((main) => {
    const fixture = document.createElement("section");
    fixture.setAttribute("data-paint-controls", "");
    fixture.innerHTML = `
      <div style="background:#fff;color:#000;text-decoration:underline #000 2px">fixed underlined pass</div>
      <div style="background:#fff;color:#000">fixed simple pass</div>
      <div style="width:max-content;padding:0 2px;background:linear-gradient(90deg,#fff 0%,#767676 calc(100% - 4px));color:#000">fixed gradient pass</div>
      <div style="width:max-content;padding:0 2px;background:linear-gradient(90deg,#fff 0%,#000 calc(100% - 4px));color:#000">fixed gradient fail</div>
      <div style="background:#000"><div style="opacity:.5;background:#000;color:#fff">fixed group opacity pass</div></div>
      <div style="background:#fff"><div style="opacity:.5;background:#fff;color:#000">fixed group opacity fail</div></div>
      <div style="background:#fff;color:#000">fixed parent <span>fixed inherited child</span></div>
      <div style="background:linear-gradient(#000,#333);background-clip:text;color:transparent">fixed gradient glyph</div>
      <div style="filter:brightness(0);background:#000;color:#fff">fixed filtered text</div>
      <div style="background:#fff;color:transparent">fixed transparent text</div>`;
    main.append(fixture);
  });
  try {
    const measured = await measurePaint(page, "[data-paint-controls]");
    expect(measured).toHaveLength(CONTROLS.length + UNSUPPORTED.length);
    for (const control of CONTROLS) {
      const actual = measured.find((item) => item.text === control.text);
      expect(actual, control.text).toBeDefined();
      expect(actual?.verdict, `${control.text}: ${JSON.stringify(actual)}`).toBe(control.verdict);
      expect(actual?.samples ?? 0, JSON.stringify(actual)).toBeGreaterThan(0);
      expect(actual?.ratio ?? 0, JSON.stringify(actual)).toBeGreaterThanOrEqual(control.min);
      expect(actual?.ratio ?? Infinity, JSON.stringify(actual)).toBeLessThanOrEqual(control.max);
    }
    for (const control of UNSUPPORTED) {
      expect(measured.find((item) => item.text === control.text), control.text).toMatchObject({
        verdict: "unknown", ratio: null, samples: 0, reason: control.reason,
      });
    }
    return measured;
  } finally {
    await page.locator("[data-paint-controls]").evaluate((fixture) => fixture.remove());
  }
}

for (const mode of MODES) {
  test(`paint resolves actual and fixed compositions (${mode.id})`, async ({ page, proof }, info) => {
    await open(page, proof);
    const before = state();
    proof.measured = true;
    for (const phase of ["complete", "unknown"]) {
      if (phase === "unknown") await typeUnlabelled(page);
      const send = page.getByRole("button", { name: /^Send to Slack/ });
      await expect(send).toBeDisabled();
      const sendText = (await send.innerText()).trim();
      const controls = await calibrate(page);
      // Typing scrolls to the editor. Start each full-page scan with the tab bar at its own position.
      await page.evaluate(() => window.scrollTo({ top: 0, behavior: "instant" }));
      const measured = await measurePaint(page, ".app");
      record(info, `${phase}-paint.json`, { controls, measured });
      expect(measured.length).toBeGreaterThan(20);
      const disabledSend = measured.filter((item) => item.disabledButton && item.text === sendText);
      expect(disabledSend, "the native disabled Send button is in the denominator").toHaveLength(1);
      const tabs = await page.locator("header .tabs a").allTextContents();
      expect(tabs).toEqual(expect.arrayContaining(["Today", "Practice"]));
      expect(measured.map((item) => item.text)).toEqual(expect.arrayContaining(tabs));
      expect(controls.filter((item) => item.gradientAncestor).map((item) => item.text))
        .toEqual(expect.arrayContaining(["fixed gradient pass", "fixed gradient fail"]));
      expect(measured.filter((item) => item.verdict === "unknown"), "no unsupported composition becomes a pass").toEqual([]);
      expect(measured.filter((item) => item.verdict === "fail"), "every measured text composition meets 4.5:1").toEqual([]);
      expect(state(), "read-only paint measurement changed synthetic state").toEqual(before);
      await page.screenshot({ path: info.outputPath(`${mode.id}-${phase}-paint.png`), fullPage: true });
    }
    // The scan above must be able to fail: put grey text on a grey button.
    await page.locator("main button:visible:not(:disabled)").filter({ hasText: /\S/ }).first().evaluate((button) => {
      (button as HTMLElement).style.setProperty("color", "#777", "important");
      (button as HTMLElement).style.setProperty("background", "#888", "important");
    });
    expect((await measurePaint(page)).filter((item) => item.verdict === "fail"), "low contrast fails the paint check").not.toEqual([]);
  });
}
