import type { Page } from "@playwright/test";
import { VIEWS } from "../src/router";

export const MENU = "History, tools and settings";

// Opens a view the way the user does (US-124): a tab, the menu, or a detail link on its tab's page.
export async function openView(page: Page, label: string): Promise<void> {
  const view = VIEWS.find((v) => v.label === label);
  if (!view) throw new Error(`no view named ${label}`);
  const link = (nav: string, name: string) => page.getByRole("navigation", { name: nav }).getByRole("link", { name, exact: true });
  if ("tab" in view) return link("Views", view.tab).click();
  if ("menu" in view) {
    const toggle = page.getByRole("button", { name: MENU });
    if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
    return link("Views", label).click();
  }
  const home = VIEWS.find((v) => v.id === view.home)!;
  const tab = "tab" in home ? home.tab : home.label;
  await link("Views", tab).click();
  if ("unlisted" in view) {
    if (view.id === "workday") {
      const plan = page.locator('details[data-section="plan"]');
      if (!(await plan.evaluate(el => el.hasAttribute("open")))) await plan.locator("summary").first().click();
    }
    return page.locator(`main a[href="#/${view.id}"]`).first().click();
  }
  await link(`More in ${tab}`, label).click();
}
