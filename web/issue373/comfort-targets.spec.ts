import { expect } from "@playwright/test";
import { MODES, geometry, open, preserveFold, record, state, test } from "../e2e/comfort-geometry";

for (const mode of MODES) {
    test(`comfort targets preserves complete and unknown PM geometry (${mode.id})`, async ({ page, proof }, info) => {
      const ready = await open(page, proof);
      expect(ready.labels).toHaveLength(15);
      const before = state();
      proof.measured = true;
      await preserveFold(page);
      expect(state(), "fold controls changed synthetic state").toEqual(before);
      for (const phase of ["complete", "unknown"]) {
        if (phase === "unknown") await page.getByLabel("PM update", { exact: true }).fill("an unlabelled nonblank paragraph");
        const measured = await geometry(page);
        record(info, `${phase}-geometry.json`, measured);
        await page.locator("main summary").first().scrollIntoViewIfNeeded();
        await page.screenshot({ path: info.outputPath(`${mode.id}-${phase}.png`) });
        expect.soft(measured.reducedMotion).toBe(true);
        expect.soft(measured.small).toEqual([]);
        expect.soft(measured.sideways).toBe(false);
        expect.soft(measured.targets).toEqual([]);
        expect(measured.controls.length).toBeGreaterThan(28);
        expect(measured.controls.some((c) => c.disabled)).toBe(true);
        expect(state(), "read-only geometry changed synthetic state").toEqual(before);
      }
      // The checks above must be able to fail: shrink one button and its text.
      await page.locator("main button:visible").filter({ hasText: /\S/ }).first().evaluate((button) => {
        for (const [name, value] of [["min-height", "0"], ["height", "20px"], ["padding", "0"], ["font-size", "10px"]])
          (button as HTMLElement).style.setProperty(name, value, "important");
      });
      const broken = await geometry(page);
      expect(broken.targets, "a shrunk button fails the target check").not.toEqual([]);
      expect(broken.small, "tiny text fails the text size check").not.toEqual([]);
      // Restore the clean editor before close; a dirty blur would save by design.
      await page.getByLabel("PM update", { exact: true }).fill(ready.kept);
    });
}
