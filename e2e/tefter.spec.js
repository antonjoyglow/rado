import { test, expect } from "@playwright/test";
import { open, calls, setFail, settle, emit } from "./harness.js";
import { snapshot, tefter, todo } from "./fixtures.js";

/** Wed 2 Dec: `a` carried over from Monday, done `b`; `c` tomorrow; nothing later. */
const planned = () => tefter({
  today: [todo({ id: "a", text: "Call the bank", carriedFrom: "2026-11-30" }), todo({ id: "b", text: "Water the plants", done: true })],
  tomorrow: [todo({ id: "c", text: "Book the dentist", note: "after 10" })],
});

async function openTefter(page, view = planned()) {
  await open(page, snapshot({ tefter: view }));
  await page.locator("#tab-tefter").click();
}

const changes = async (page) => (await calls(page, "change_tefter")).map((c) => c.args.change);

test("the Tefter tab counts today's open to-dos and lists each day", async ({ page }) => {
  await openTefter(page);
  await expect(page.locator("#tab-tefter .n")).toHaveText("1");
  await expect(page.locator(".tefter-day").nth(0).locator("h2")).toHaveText("Today1 of 2 done");
  await expect(page.locator(".tefter-day").nth(0).locator(".tefter-from")).toHaveText("from Mon");
  await expect(page.locator(".tefter-day").nth(0).locator(".tefter-item").nth(1)).toHaveAttribute("data-done", "true");
  await expect(page.locator(".tefter-day").nth(1).locator(".tefter-memo")).toHaveValue("after 10");
  await expect(page.locator(".tefter-day").nth(2)).toContainText("Nothing planned.");
});

test("Enter adds to Today and Tomorrow adds to tomorrow, and the field is ready for the next one", async ({ page }) => {
  await openTefter(page);
  const text = page.getByLabel("New to-do");
  await text.fill("Pick up the parcel");
  await page.getByLabel("Note", { exact: true }).fill("before 11");
  await text.press("Enter");
  await settle(page, "change_tefter");
  await expect(text).toHaveValue("");
  await expect(text).toBeFocused();
  await text.fill("Renew the passport");
  await page.locator(".tefter-days button", { hasText: "Tomorrow" }).click();
  await settle(page, "change_tefter");
  expect(await changes(page)).toEqual([
    { kind: "add", text: "Pick up the parcel", note: "before 11", bucket: "today" },
    { kind: "add", text: "Renew the passport", note: "", bucket: "tomorrow" },
  ]);
});

test("a refused add keeps the text and shows Rado's reason", async ({ page }) => {
  await openTefter(page);
  await setFail(page, "change_tefter", "Write the to-do first");
  await page.getByLabel("New to-do").fill("   ");
  await page.getByLabel("New to-do").press("Enter");
  await expect(page.locator(".status .failed")).toHaveText("Write the to-do first");
});

test("tick, move, edit and delete each send one change", async ({ page }) => {
  await openTefter(page);
  await page.getByLabel("Done: Call the bank").check();
  await page.locator(".tefter-day").nth(1).locator(".tefter-move", { hasText: "Today" }).click();
  const title = page.locator(".tefter-day").nth(0).locator(".tefter-title").first();
  await title.fill("Call the bank about the card");
  await title.press("Enter");
  await page.getByLabel("Delete Water the plants").click();
  await settle(page, "change_tefter");
  expect(await changes(page)).toEqual([
    { kind: "done", id: "a", done: true },
    { kind: "move", id: "c", bucket: "today" },
    { kind: "edit", id: "a", text: "Call the bank about the card", note: "" },
    { kind: "delete", id: "b" },
  ]);
});

test("a snapshot keeps a title being typed and updates the rest of the list", async ({ page }) => {
  await openTefter(page);
  const title = page.locator(".tefter-title").first();
  await title.fill("Call the bank, half typed");
  // Ticked on the device meanwhile.
  await emit(page, "snapshot", snapshot({ tefter: tefter({
    today: [todo({ id: "a", text: "Call the bank", done: true }), todo({ id: "b", text: "Water the plants, again" })],
  }) }));
  await expect(title).toHaveValue("Call the bank, half typed");
  await expect(page.getByLabel("Done: Call the bank")).toBeChecked();
  await expect(page.locator(".tefter-title").nth(1)).toHaveValue("Water the plants, again");
  await page.getByLabel("New to-do").focus();
  await settle(page, "change_tefter");
  expect(await changes(page)).toEqual([{ kind: "edit", id: "a", text: "Call the bank, half typed", note: "" }]);
});

test("a field left in focus doesn't hold back the next snapshot", async ({ page }) => {
  await openTefter(page);
  await page.locator(".tefter-title").first().focus();
  await emit(page, "snapshot", snapshot({ tefter: tefter({ today: [todo({ id: "a", text: "Call the bank", done: true })] }) }));
  await expect(page.getByLabel("Done: Call the bank")).toBeChecked();
  await expect(page.locator(".tefter-item")).toHaveCount(1);
});

test("a refused edit puts back what Rado has", async ({ page }) => {
  await openTefter(page);
  await setFail(page, "change_tefter", "Write the to-do first");
  const title = page.locator(".tefter-title").first();
  await title.fill("");
  await emit(page, "snapshot", snapshot({ tefter: planned() }));
  await title.press("Enter");
  await expect(title).toHaveValue("Call the bank");
});

test("a row removed above keeps the row being typed in", async ({ page }) => {
  await openTefter(page, tefter({ today: [todo({ id: "a", text: "First" }), todo({ id: "b", text: "Second" }), todo({ id: "c", text: "Third" })] }));
  const third = page.locator(".tefter-title").nth(2);
  await third.focus();
  await emit(page, "snapshot", snapshot({ tefter: tefter({ today: [todo({ id: "a", text: "First" }), todo({ id: "c", text: "Third" })] }) }));
  await expect(page.locator(".tefter-title")).toHaveCount(2);
  await expect(page.locator(".tefter-title").nth(1)).toBeFocused();
});

test("a snapshot between press and release keeps the pressed button", async ({ page }) => {
  await openTefter(page);
  const remove = page.getByLabel("Delete Water the plants");
  await remove.hover();
  await page.mouse.down();
  await emit(page, "snapshot", snapshot({ tefter: planned() }));
  await page.mouse.up();
  await settle(page, "change_tefter");
  expect(await changes(page)).toEqual([{ kind: "delete", id: "b" }]);
});
