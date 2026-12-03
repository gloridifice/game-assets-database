import { access, copyFile, rename } from "node:fs/promises";
import { expect, test } from "./fixtures";

for (const legacy of [true, false]) {
  test(`collection trash explains ${legacy ? "an outdated backend" : "a stale selection"}`, async ({ page, mockApi }) => {
    test.skip(!mockApi, "Exercises the browser against two distinct HTTP 404 responses");
    await page.route(/\/api\/collections\?/, route => route.fulfill({
      json: [{ id: 1, name: "Harbor", count: 0, tags: [], cover_count: 0, primary_cover_id: null }],
    }));
    await page.route("**/api/trash/move", route => route.fulfill({
      status: 404, json: { error: legacy ? "未找到该资源" : "Record not found" },
    }));
    await page.route("**/api/trash", route => route.fulfill({ status: legacy ? 404 : 200 }));

    await page.goto("/#collections");
    await page.getByRole("button", { name: "多选合集", exact: true }).click();
    const pick = page.getByRole("button", { name: "选择合集 Harbor", exact: true });
    await pick.click();
    await page.getByRole("button", { name: "回收", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "移到回收站" });
    await dialog.getByRole("button", { name: "确认移入" }).click();
    await expect(dialog.getByRole("alert")).toHaveText(legacy
      ? "当前后端不支持回收站。请更新并重启后端，然后刷新页面。"
      : "部分选中记录已不在库中，本次未移动任何记录。请刷新页面后重新选择。");
    await dialog.getByRole("button", { name: "返回多选" }).click();
    await expect(pick).toHaveAttribute("aria-pressed", "true");
  });
}

test("collection picking keeps keyboard picks across filters and copies only ordered names and IDs", async ({ page, context, catalogURL, request, mockApi }) => {
  test.skip(mockApi, "Uses isolated collection records and a real clipboard");
  await page.setViewportSize({ width: 360, height: 760 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: catalogURL });
  const create = async (name: string) => {
    const response = await request.post("/api/collections", { data: { name, license: { type: "CC0-1.0" } } });
    expect(response.ok()).toBeTruthy();
    return (await response.json()).id as number;
  };
  const alpha = await create("Pick Alpha");
  const beta = await create("Pick Beta");
  await page.goto("/#collections");
  const search = page.getByRole("textbox", { name: "搜索合集" });
  await search.fill("Pick ");
  const card = page.getByRole("button", { name: "进入合集 Pick Alpha", exact: true });
  await expect(card).toBeVisible();
  await expect(page.getByRole("button", { name: /^进入合集 / })).toHaveCount(2);
  await expect(card).not.toContainText("CC0");
  const picker = page.getByRole("button", { name: "多选合集", exact: true });
  await picker.press("Enter");
  const copy = page.getByRole("button", { name: "复制", exact: true });
  const recycle = page.getByRole("button", { name: "回收", exact: true });
  await expect(copy).toBeDisabled();
  await expect(recycle).toBeDisabled();
  const cancel = page.getByRole("button", { name: "取消", exact: true });
  const [copyBox, recycleBox, cancelBox] = await Promise.all([copy, recycle, cancel].map(button => button.boundingBox()));
  expect(copyBox!.y).toBeCloseTo(recycleBox!.y, 0);
  expect(recycleBox!.y).toBeCloseTo(cancelBox!.y, 0);
  expect(copyBox!.x).toBeGreaterThanOrEqual(0);
  expect(cancelBox!.x + cancelBox!.width).toBeLessThanOrEqual(360);
  const chooseAlpha = page.getByRole("button", { name: "选择合集 Pick Alpha", exact: true });
  await expect(chooseAlpha).toBeFocused();
  const chooseBeta = page.getByRole("button", { name: "选择合集 Pick Beta", exact: true });
  await page.keyboard.press("Tab");
  await expect(chooseBeta).toBeFocused();
  await page.keyboard.press("Space");
  await expect(chooseBeta).toHaveAttribute("aria-pressed", "true");
  await search.fill("Alpha");
  await expect(chooseBeta).toHaveCount(0);
  await chooseAlpha.press("Enter");
  await expect(chooseAlpha).toHaveAttribute("aria-pressed", "true");
  await copy.click();
  await expect(page.getByRole("status").getByText("已复制 2 个合集")).toBeVisible();
  const clipboard = await page.evaluate(() => navigator.clipboard.readText());
  expect(clipboard.replace(/\r\n/g, "\n")).toBe(`Pick Beta（ID: ${beta}）\nPick Alpha（ID: ${alpha}）`);
  await expect(chooseAlpha).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await expect(picker).toBeFocused();
  await expect(card).not.toHaveAttribute("aria-pressed", /.+/);
  await card.press("Enter");
  await expect(page.getByRole("heading", { name: "Pick Alpha" })).toBeVisible();
  await expect(page.getByRole("region", { name: "许可证与声明" }).getByText("CC0-1.0")).toBeVisible();
  await expect(picker).toHaveCount(0);

  await page.getByRole("button", { name: "返回合集选择页" }).click();
  await picker.click();
  await expect(chooseAlpha).toHaveAttribute("aria-pressed", "false");
  await chooseAlpha.click();
  await search.fill("Beta");
  await chooseBeta.click();
  await recycle.click();
  await page.getByRole("dialog", { name: "移到回收站" }).getByRole("button", { name: "确认移入" }).click();
  await expect(page.getByText("已将 2 个合集移到回收站")).toBeVisible();
  await search.fill("Pick ");
  await expect(page.getByText("没有匹配的合集")).toBeVisible();
  await page.getByRole("button", { name: "打开导航" }).click();
  await page.getByRole("button", { name: "回收站", exact: true }).click();
  await expect(page.getByRole("button", { name: "还原 Pick Beta", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "还原 Pick Alpha", exact: true }).click();
  await expect(page.getByText("已还原「Pick Alpha」")).toBeVisible();
});

test("asset trash previews the actual original and cannot permanently delete it by default", async ({ page, request, mockApi }) => {
  test.skip(mockApi || process.platform !== "win32", "Verifies real Windows purge against a disposable original");
  const data = await (await request.post("/api/search", {data: { q: "Tidal Water" }})).json();
  const { id, path } = data.items[0];
  await page.goto("/");
  await page.getByRole("button", { name: "查看 Tidal Water", exact: true }).click();
  const inspector = page.getByRole("complementary", { name: "资产详情" });
  await expect(inspector.getByRole("button", { name: /永久删除/ })).toHaveCount(0);
  await inspector.getByRole("button", { name: "移到回收站", exact: true }).click();
  await page.getByRole("dialog", { name: "移到回收站？" }).getByRole("button", { name: "确认移入" }).click();
  await expect(page.getByRole("button", { name: "查看 Tidal Water", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "回收站", exact: true }).click();
  await page.getByRole("button", { name: "永久删除 Tidal Water", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "永久删除：检查影响范围" });
  await expect(dialog.getByRole("button", { name: "确认永久删除" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "生成预览" }).click();
  await expect(dialog.getByText(path, { exact: true })).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: "也永久删除列出的索引原件" })).not.toBeChecked();
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  expect((await (await request.get("/api/trash")).json()).items.map((item: {id: number}) => item.id)).toContain(id);
  await page.getByRole("button", { name: "永久删除 Tidal Water", exact: true }).click();
  await dialog.getByRole("button", { name: "生成预览" }).click();
  await expect(dialog.getByText("索引原件 · 将保留")).toBeVisible();
  expect(path).toMatch(/[\\/]asset-atlas-e2e-[^\\/]+[\\/]assets[\\/]Tidal Water\.gdshader$/);
  await rename(path, `${path}.fixture-replaced`);
  await copyFile(`${path}.fixture-replaced`, path);
  const confirm = dialog.getByRole("button", { name: "确认永久删除" });
  await confirm.click();
  await expect(dialog.getByRole("alert")).toContainText("preview is stale");
  await expect(confirm).toBeDisabled();
  await dialog.getByRole("button", { name: "刷新预览" }).click();
  await expect(dialog.getByRole("checkbox", { name: "也永久删除列出的索引原件" })).not.toBeChecked();
  await confirm.click();
  await expect(page.getByText("已永久删除选中的记录")).toBeVisible();
  await expect(page.getByRole("button", { name: "永久删除 Tidal Water", exact: true })).toHaveCount(0);
  await access(path);
});
