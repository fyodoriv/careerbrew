import type { Page } from "@playwright/test";
import axe from "axe-core";

type Rect = { x: number; y: number; width: number; height: number };
type Restore = { id: number; style: string | null };
type Target = {
  identity: Pick<PaintRecord, "id" | "text" | "disabledButton" | "gradientAncestor">;
  color: string;
  rects: Rect[];
  groups: { id: number; opacity: number }[];
  unsupported?: string;
};
type Preparation = { targets: Target[]; groups: number; restore: Restore[] };
export type PaintRecord = {
  id: string;
  text: string;
  disabledButton: boolean;
  gradientAncestor: boolean;
  verdict: "pass" | "fail" | "unknown";
  ratio: number | null;
  samples: number;
  reason?: string;
  detail?: string;
};

type AxeColor = {
  red: number;
  green: number;
  blue: number;
  alpha: number;
  parseString(value: string): AxeColor;
};
type AxeColorConstructor = new (red?: number, green?: number, blue?: number, alpha?: number) => AxeColor;
type AxeWindow = {
  axe: {
    commons: {
      color: {
        Color: AxeColorConstructor;
        getContrast(background: AxeColor, foreground: AxeColor): number | null;
      };
    };
  };
};

// Measure the browser's actual paint, not a CSS-only estimate. Captures and
// temporary styles have browser-page scope and are restored before this returns.
export async function measurePaint(page: Page, scope = "main"): Promise<PaintRecord[]> {
  await page.evaluate(axe.source);
  const prepared = await page.evaluate((scopeSelector): Preparation => {
    const root = document.querySelector<HTMLElement>(scopeSelector);
    if (!root) throw new Error(`BLOCKED: paint scope missing: ${scopeSelector}`);
    const candidates = [root, ...root.querySelectorAll<HTMLElement>("*")];
    const targets: Target[] = [];
    const restore: Restore[] = [];
    const groups: HTMLElement[] = [];
    const affected = new Set<HTMLElement>();
    const ownText = (element: HTMLElement) => [...element.childNodes].some((node) =>
      node.nodeType === Node.TEXT_NODE && Boolean(node.textContent?.trim()));
    const textColor = (element: HTMLElement) => {
      const style = getComputedStyle(element);
      const fill = style.getPropertyValue("-webkit-text-fill-color");
      return fill && fill !== "currentcolor" ? fill : style.color;
    };
    const elements = candidates.filter((element) =>
      ownText(element) && element.getClientRects().length > 0
      && getComputedStyle(element).visibility === "visible"
      && !element.closest(".sr-only,[hidden],[aria-hidden=true]")
      && !element.closest("textarea,code"));
    for (const element of elements) {
      affected.add(element);
      for (let group: HTMLElement | null = element; group && group !== root.parentElement; group = group.parentElement) {
        const opacity = Number(getComputedStyle(group).opacity);
        if (opacity < 1) {
          if (!groups.includes(group)) groups.push(group);
          affected.add(group);
        }
      }
    }
    [...affected].forEach((element, id) => {
      element.setAttribute("data-paint-restore", String(id));
      restore.push({ id, style: element.getAttribute("style") });
    });
    for (const [id, element] of elements.entries()) {
      const rects: Rect[] = [];
      for (const node of element.childNodes) {
        if (node.nodeType !== Node.TEXT_NODE || !node.textContent?.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        for (const rect of range.getClientRects()) {
          if (rect.width > 0 && rect.height > 0) {
            rects.push({ x: rect.x + scrollX, y: rect.y + scrollY, width: rect.width, height: rect.height });
          }
        }
      }
      const targetGroups = groups.map((group, id) => ({ group, id })).filter(({ group }) => group === element || group.contains(element));
      targetGroups.sort((a, b) => Number(a.group.contains(b.group)) - Number(b.group.contains(a.group)));
      let gradientAncestor = false;
      let unsupported: string | undefined;
      for (let ancestor: HTMLElement | null = element; ancestor; ancestor = ancestor.parentElement) {
        const style = getComputedStyle(ancestor);
        gradientAncestor ||= style.backgroundImage.includes("gradient(");
        if (style.backgroundClip.split(", ").includes("text")) unsupported ??= "gradient-text-unsupported";
        if (style.filter !== "none" || style.backdropFilter !== "none") unsupported ??= "paint-filter-unsupported";
        if (style.mixBlendMode !== "normal" || style.maskImage !== "none") unsupported ??= "paint-compositing-unsupported";
        if (!root.contains(ancestor) && Number(style.opacity) < 1) unsupported ??= "opacity-outside-scope";
      }
      if (getComputedStyle(element).textShadow !== "none") unsupported ??= "text-shadow-unsupported";
      if (targetGroups.length > 1) unsupported ??= "nested-opacity-unsupported";
      targets.push({
        identity: {
          id: `paint-${id}`,
          text: element.textContent?.trim() ?? "",
          disabledButton: element.closest("button:disabled") !== null,
          gradientAncestor,
        },
        color: textColor(element),
        rects,
        groups: targetGroups.map(({ id }) => ({ id, opacity: Number(getComputedStyle(groups[id]).opacity) })),
        unsupported,
      });
    }
    // Read all authored colors before changing inherited text fill. Leave color
    // in place so currentColor backgrounds, borders and icons keep their paint.
    elements.forEach((element, id) => {
      element.setAttribute("data-paint-target", String(id));
      element.style.setProperty("-webkit-text-fill-color", "transparent", "important");
      // An underline belongs to the foreground too. Its pixels can fall inside the text range.
      element.style.setProperty("text-decoration-color", "transparent", "important");
      element.style.setProperty("text-shadow", "none", "important");
    });
    groups.forEach((group, id) => group.setAttribute("data-paint-group", String(id)));
    return { targets, groups: groups.length, restore };
  }, scope);

  const captures: { image: string; layout: { id: string; rects: Rect[] }[] }[] = [];
  try {
    if (prepared.targets.length > 0) {
      const capture = async () => {
        const image = (await page.screenshot({ fullPage: true, animations: "disabled", scale: "css" })).toString("base64");
        const layout = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>("[data-paint-target]")].map((element) => {
          const rects: Rect[] = [];
          for (const node of element.childNodes) {
            if (node.nodeType !== Node.TEXT_NODE || !node.textContent?.trim()) continue;
            const range = document.createRange();
            range.selectNodeContents(node);
            for (const rect of range.getClientRects()) rects.push({ x: rect.x + scrollX, y: rect.y + scrollY, width: rect.width, height: rect.height });
          }
          return { id: `paint-${element.getAttribute("data-paint-target")}`, rects };
        }));
        const expected = prepared.targets.map(({ identity: { id }, rects }) => ({ id, rects }));
        const valid = layout.length === expected.length && layout.every((item, index) =>
          item.id === expected[index].id && item.rects.length === expected[index].rects.length && item.rects.every((rect, n) =>
            rect.width === expected[index].rects[n].width && rect.height === expected[index].rects[n].height));
        if (!valid) throw new Error("BLOCKED: paint target identity or dimensions changed during capture");
        return { image, layout };
      };
      captures.push(await capture());
      for (let id = 0; id < prepared.groups; id++) {
        const group = page.locator(`[data-paint-group="${id}"]`);
        const style = await group.evaluate((element: HTMLElement) => {
          const style = element.getAttribute("style");
          element.style.setProperty("visibility", "hidden", "important");
          return style;
        });
        captures.push(await capture());
        // The final cleanup below restores every original inline style. Keep the
        // group hidden only for its own backdrop capture.
        await group.evaluate((element, style) => {
          if (style === null) element.removeAttribute("style");
          else element.setAttribute("style", style);
        }, style);
      }
    }
  } finally {
    await page.evaluate((items: Restore[]) => {
      for (const item of items) {
        const element = document.querySelector<HTMLElement>(`[data-paint-restore="${item.id}"]`);
        if (!element) continue;
        if (item.style === null) element.removeAttribute("style");
        else element.setAttribute("style", item.style);
      }
      document.querySelectorAll("[data-paint-target],[data-paint-group],[data-paint-restore]").forEach((element) => {
        element.removeAttribute("data-paint-target");
        element.removeAttribute("data-paint-group");
        element.removeAttribute("data-paint-restore");
      });
    }, prepared.restore);
  }
  if (prepared.targets.length === 0) return [];

  return page.evaluate(async ({ targets, captures }): Promise<PaintRecord[]> => {
    const { Color, getContrast } = (window as unknown as AxeWindow).axe.commons.color;
    const decode = async (encoded: string) => {
      const bytes = Uint8Array.from(atob(encoded), (char) => char.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) throw new Error("BLOCKED: browser canvas decoder unavailable");
      context.drawImage(bitmap, 0, 0);
      const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height);
      bitmap.close();
      return pixels;
    };
    const decoded = [] as ImageData[];
    for (const capture of captures) decoded.push(await decode(capture.image));
    const width = Math.max(...decoded.map((image) => image.width));
    const height = Math.max(...decoded.map((image) => image.height));
    for (const [index, image] of decoded.entries()) {
      if (image.width === width && image.height === height) continue;
      // Normalize to the union of all captures. Missing pixels remain transparent
      // and fail the existing availability checks instead of becoming a pass.
      const data = new Uint8ClampedArray(width * height * 4);
      for (let y = 0; y < image.height; y++) {
        const start = y * image.width * 4;
        data.set(image.data.subarray(start, start + image.width * 4), y * width * 4);
      }
      decoded[index] = new ImageData(data, width, height);
    }
    const pixel = (image: ImageData, x: number, y: number): AxeColor | null => {
      const px = Math.floor(x), py = Math.floor(y);
      if (px < 0 || py < 0 || px >= image.width || py >= image.height) return null;
      const offset = (py * image.width + px) * 4;
      return new Color(image.data[offset], image.data[offset + 1], image.data[offset + 2], image.data[offset + 3] / 255);
    };
    return targets.map((target): PaintRecord => {
      let samples = 0;
      const unknown = (reason: string): PaintRecord => ({
        ...target.identity, verdict: "unknown", ratio: null, samples, reason,
      });
      if (target.unsupported) return unknown(target.unsupported);
      let foreground: AxeColor;
      try {
        foreground = new Color().parseString(target.color);
      } catch {
        return unknown("foreground-color-parse");
      }
      if (foreground.alpha === 0) return unknown("transparent-foreground");
      if (foreground.alpha !== 1 && target.groups.length > 0) {
        return unknown("translucent-group-unsupported");
      }
      let worst: number | null = null;
      let detail: string | undefined;
      for (const [rectIndex] of target.rects.entries()) {
        const rect = captures[0].layout.find((item) => item.id === target.identity.id)?.rects[rectIndex];
        if (!rect) return unknown("base-target-unavailable");
        for (let y = rect.y; y < rect.y + rect.height; y += 1) {
          for (let x = rect.x; x < rect.x + rect.width; x += 1) {
            const background = pixel(decoded[0], x, y);
            if (!background || background.alpha !== 1) {
              const detail = JSON.stringify({ x, y, rect, width: decoded[0].width, height: decoded[0].height, rgba: background ? [background.red, background.green, background.blue, background.alpha] : null });
              return unknown(`background-unavailable:${detail}`);
            }
            let effective = new Color(foreground.red, foreground.green, foreground.blue, foreground.alpha);
            for (const group of target.groups) {
              const captured = captures[group.id + 1].layout.find((item) => item.id === target.identity.id)?.rects[rectIndex];
              if (!captured) return unknown("opacity-target-unavailable");
              const backdrop = pixel(decoded[group.id + 1], x + captured.x - rect.x, y + captured.y - rect.y);
              if (!backdrop || backdrop.alpha !== 1) {
                return unknown("opacity-backdrop-unavailable");
              }
              effective = new Color(
                effective.red * group.opacity + backdrop.red * (1 - group.opacity),
                effective.green * group.opacity + backdrop.green * (1 - group.opacity),
                effective.blue * group.opacity + backdrop.blue * (1 - group.opacity),
              );
            }
            const ratio = getContrast(background, effective);
            if (ratio === null || !Number.isFinite(ratio)) {
              return unknown("contrast-unavailable");
            }
            if (worst === null || ratio < worst) {
              worst = ratio;
              detail = JSON.stringify({
                x, y, target: target.color,
                background: [background.red, background.green, background.blue, background.alpha],
                effective: [effective.red, effective.green, effective.blue, effective.alpha],
              });
            }
            samples += 1;
          }
        }
      }
      if (worst === null || samples === 0) {
        return unknown("no-text-pixels");
      }
      return { ...target.identity, verdict: worst >= 4.5 ? "pass" : "fail", ratio: worst, samples, detail };
    });
  }, { targets: prepared.targets, captures });
}
