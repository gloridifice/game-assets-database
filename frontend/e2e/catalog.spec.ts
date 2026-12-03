import type { Locator, Page } from "@playwright/test";
import { cp, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "./fixtures";

async function openCatalog(page: Page) {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text());
  });
  page.on("response", (response) => {
    if (new URL(response.url()).pathname.startsWith("/api/") && response.status() >= 400) {
      errors.push(`${response.status()} ${response.url()}`);
    }
  });

  await page.goto("/");
  await expect(page.getByText("2 项资产", { exact: true })).toBeVisible();
  return errors;
}

test("搜索按名称筛选，清除筛选后恢复全部资产", async ({ page }) => {
  const errors = await openCatalog(page);
  const search = page.getByRole("textbox", { name: "搜索资产" });
  const texture = page.getByRole("button", { name: "查看 Tidal Caustics", exact: true });
  const shader = page.getByRole("button", { name: "查看 Tidal Water", exact: true });

  await search.fill("Caustics");
  await expect(page.getByText("1 项资产", { exact: true })).toBeVisible();
  await expect(texture).toBeVisible();
  await expect(shader).toHaveCount(0);

  await search.fill("unmatchedcatalogentry");
  await expect(page.getByRole("heading", { name: "没有符合条件的资产" })).toBeVisible();
  await page.getByRole("button", { name: "清除筛选", exact: true }).click();
  await expect(search).toHaveValue("");
  await expect(texture).toBeVisible();
  await expect(shader).toBeVisible();
  expect(errors).toEqual([]);
});

test('类型栏按可用宽度展开，收起时保留已选类型', async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto('/');
  const bar = page.getByRole('group', { name: '资产类型' });
  const other = bar.getByRole('button', { name: '其他', exact: true });
  await expect(other).toBeVisible();
  await expect(bar.getByRole('button', { name: '更多' })).toHaveCount(0);
  await page.setViewportSize({ width: 320, height: 800 });
  await bar.getByRole('button', { name: '更多' }).click();
  await bar.getByRole('button', { name: /^其他\s*\d+$/ }).click();
  await expect(other).toHaveAttribute('aria-expanded', 'false');
  await page.setViewportSize({ width: 1600, height: 900 });
  await expect(other).toHaveAttribute('aria-pressed', 'true');
  await expect(bar.getByRole('button', { name: '音频', exact: true })).toBeVisible();
});

test("资产详情展示文件和关联，并可关闭返回列表", async ({ page }) => {
  const errors = await openCatalog(page);
  const texture = page.getByRole("button", { name: "查看 Tidal Caustics", exact: true });
  await texture.click();

  const details = page.getByRole("complementary", { name: "资产详情" });
  await expect(details.getByRole("heading", { name: "Tidal Caustics", exact: true })).toBeVisible();
  await details.getByRole("tab", { name: "文件" }).click();
  await expect(details.getByRole("link", { name: /Tidal Caustics\.png/ })).toBeVisible();

  const relations = page.waitForResponse(/\/api\/assets\/\d+\/relations$/);
  await details.getByRole("tab", { name: "关联" }).click();
  expect((await relations).status()).toBe(200);
  await expect(details.getByText("暂无已识别的依赖或引用")).toBeVisible();

  await details.getByRole("button", { name: "关闭资产详情" }).click();
  await expect(details).toHaveCount(0);
  await expect(texture).toBeVisible();
  expect(errors).toEqual([]);
});

test("合集卡片主封面随排序更新，成员检索和返回不离开合集流程", async ({ page, mockApi }) => {
  test.skip(mockApi, "覆盖真实上传、索引选图与 SQLite 持久化");
  const errors = await openCatalog(page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("资产合集").click();
  await button("新建合集").click();
  await page.getByLabel("合集名称").fill("Harbor boards");
  await page.getByLabel("合集标签", { exact: true }).fill("coast");
  await page.getByLabel('许可证类型').selectOption('Proprietary');
  await page.getByRole('combobox', {name:'商用授权',exact:true}).selectOption('yes');
  await page.getByLabel('声明原文').fill('© Harbor boards · Art team');
  await button("保存合集").click();
  const card = button("进入合集 Harbor boards");
  await expect(card).toContainText("0 项资产");
  await page.getByLabel("搜索合集").fill("boards");
  await page.getByLabel("按合集标签筛选").selectOption("coast");
  await page.getByLabel('按使用权限筛选').selectOption('personal');
  await expect(card).toHaveCount(0);
  await page.getByLabel('按使用权限筛选').selectOption('commercial');
  await card.click();
  const license = page.getByRole('region', { name: '许可证与声明' });
  const statement = license.getByText('© Harbor boards · Art team', { exact: true });
  const showStatement = license.getByRole('button', { name: '查看完整声明' });
  await expect(license.getByText('可以商用', { exact: true })).toBeVisible();
  await expect(license.getByRole('link', { name: '下载合集及声明' })).toBeVisible();
  await expect(statement).toBeHidden();
  await showStatement.press('Enter');
  await expect(statement).toBeVisible();
  await expect(license.getByRole('button', { name: '复制声明' })).toBeVisible();
  await license.getByRole('button', { name: '收起声明' }).press('Space');
  await expect(statement).toBeHidden();
  await expect(showStatement).toBeFocused();
  const sample = fileURLToPath(new URL("../../examples/Harbor/Saltwood Boards_Normal.png", import.meta.url));
  await page.getByLabel("选择封面文件").setInputFiles(sample);
  await expect(button("查看封面 1：Saltwood Boards_Normal.png")).toBeVisible();
  await button("从库内选图").click();
  await page.getByRole("dialog").getByRole("button", { name: /Tidal Caustics/ }).click();
  await expect(page.getByRole("heading", { name: "还没有成员资产" })).toBeVisible();
  await button("查看封面 2：Tidal Caustics.png").click();
  await button("前移封面").click();
  await expect(page.getByRole("dialog", { name: "封面 1 / 2" })).toBeVisible();
  const primary = await page.getByRole("img", { name: "Tidal Caustics.png" }).getAttribute("src");
  await button("下一张").click();
  await expect(page.getByRole("img", { name: "Saltwood Boards_Normal.png" })).toBeVisible();
  await page.keyboard.press("Escape");
  await button("添加成员").click();
  await page.getByRole("dialog").getByRole("button", { name: /Tidal Water/ }).click();
  await button('查看 Tidal Water').click();
  const inspector=page.getByRole('complementary',{name:'资产详情'});
  await inspector.getByRole('button',{name:'编辑',exact:true}).click();
  await inspector.getByLabel('授权来源合集').selectOption('Harbor boards');
  await inspector.getByRole('button',{name:'保存',exact:true}).click();
  await expect(inspector.getByText('© Harbor boards · Art team')).toBeVisible();
  const download=page.waitForEvent('download');
  await inspector.getByRole('link',{name:'下载资产及声明'}).click();
  expect((await download).suggestedFilename()).toMatch(/\.zip$/);
  await inspector.getByRole('button',{name:'关闭资产详情'}).click();
  await page.getByLabel("搜索资产").fill("Caustics");
  await expect(page.getByRole("heading", { name: "没有符合条件的资产" })).toBeVisible();
  await button("清除筛选").click();
  await expect(button("查看 Tidal Water")).toBeVisible();
  await expect(button("查看 Tidal Caustics")).toHaveCount(0);
  await page.goBack();
  await expect(card).toContainText("1 项资产");
  await expect(card).toContainText("2 张封面");
  await expect(card.locator("img")).toHaveAttribute("src", primary!);
  await expect(page.getByLabel("搜索合集")).toHaveValue("boards");
  await expect(page.getByLabel("按合集标签筛选")).toHaveValue("coast");
  await card.click();
  await page.reload();
  await button("查看封面 1：Tidal Caustics.png").click();
  await button("移除封面").click();
  await expect(button("查看封面 1：Saltwood Boards_Normal.png")).toBeVisible();
  await button("返回合集选择页").click();
  await expect(card).toBeVisible();
  expect(errors).toEqual([]);
});

test("窄屏用 Escape 逐层关闭原图和详情，焦点回到原资产", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const errors = await openCatalog(page);
  const texture = page.getByRole("button", { name: "查看 Tidal Caustics", exact: true });
  await texture.click();
  const details = page.getByRole("dialog", { name: "资产详情", exact: true });
  const zoom = details.getByRole("button", { name: "查看原图" });
  await zoom.click();
  const original = page.getByRole("dialog", { name: "Tidal Caustics", exact: true });
  await expect(original.getByRole("img", { name: "Tidal Caustics" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(original).toHaveCount(0);
  await expect(zoom).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(details).toHaveCount(0);
  await expect(texture).toBeFocused();
  expect(errors).toEqual([]);
});

const widthOf = (card: Locator) => card.evaluate((el) => el.getBoundingClientRect().width);

test("拖动或用键盘调整侧栏，刷新和切换到窄屏后仍记住宽度", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 850 });
  await openCatalog(page);
  const sidebar = page.getByRole("complementary", { name: "工作区导航" });
  const handle = page.getByRole("separator", { name: "调整导航栏宽度" });
  const initial = await widthOf(sidebar);
  const { x, y, width, height } = (await handle.boundingBox())!;
  await page.mouse.move(x + width / 2, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + width / 2 + 72, y + height / 2, { steps: 5 });
  await expect.poll(() => widthOf(sidebar)).toBeGreaterThan(initial);
  await page.mouse.up();
  const dragged = await widthOf(sidebar);
  await page.reload();
  await expect.poll(() => widthOf(sidebar)).toBeCloseTo(dragged);
  await handle.press("ArrowLeft");
  await expect.poll(() => widthOf(sidebar)).toBeLessThan(dragged);
  const adjusted = await widthOf(sidebar);

  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "打开导航" }).click();
  await expect(page.getByRole("dialog", { name: "工作区导航" })).toBeVisible();
  await expect(handle).toHaveCount(0);
  await page.setViewportSize({ width: 1400, height: 850 });
  await page.reload();
  await expect.poll(() => widthOf(sidebar)).toBeCloseTo(adjusted);
});

test("右侧浮动工具只保留回到顶部，卡片直接显示简介", async ({ page, mockApi }) => {
  test.skip(!mockApi, "使用带有简介的普通卡片和插画卡片夹具");
  await page.setViewportSize({ width: 390, height: 440 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openCatalog(page);
  const toolbar = page.getByRole("group", { name: "列表工具" });
  const top = toolbar.getByRole("button", { name: "回到顶部" });
  const illustration = page.getByText("Repeating ripple light texture.", { exact: true });
  const regular = page.getByText("Shallow-water shader for the harbor.", { exact: true });
  await expect(toolbar.getByRole("button")).toHaveCount(1);
  await expect(illustration).toBeVisible();
  await expect(regular).toBeVisible();
  await page.getByRole("button", { name: "放大预览" }).click();
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(100);
  await expect(toolbar).toBeInViewport({ ratio: 1 });
  await top.click();
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBe(0);

  const search = page.getByRole("textbox", { name: "搜索资产" });
  await search.fill("Caustics");
  await expect(regular).toHaveCount(0);
  await expect(illustration).toBeVisible();
  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(illustration).toBeVisible();

  await page.getByRole("button", { name: "打开导航" }).click();
  await page.getByRole("button", { name: "资产合集", exact: true }).click();
  await expect(top).toBeVisible();
  await expect(toolbar.getByRole("button")).toHaveCount(1);
});

test("窄屏预览网格通过键盘缩放，列表视图不显示尺寸按钮", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 800 });
  await openCatalog(page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const card = button("查看 Tidal Caustics");
  await expect(card).toBeVisible();
  const initialWidth = await widthOf(card);
  const larger = button("放大预览");
  const smaller = button("缩小预览");
  await expect(smaller).toBeDisabled();
  await larger.focus();
  await larger.press("Enter");
  await expect.poll(() => widthOf(card)).toBeGreaterThan(initialWidth);
  await expect(larger).toBeDisabled();

  await button("列表视图").click();
  await expect(larger).toBeHidden();
  await expect(smaller).toBeHidden();
  await button("网格视图").click();
  await expect(larger).toBeDisabled();
  await smaller.click();
  await expect.poll(() => widthOf(card)).toBeCloseTo(initialWidth);
});

test("四类预览网格分别记住尺寸，不同合集共用成员尺寸", async ({ page, mockApi }) => {
  test.skip(mockApi, "用真实目录和两个合集检验跨页面的尺寸偏好");
  await page.setViewportSize({ width: 1600, height: 900 });
  const assets = await page.request.post("/api/search", { data: { q: "Caustics" } });
  expect(assets.ok()).toBeTruthy();
  const [{ id }] = (await assets.json()).items;
  expect((await page.request.patch(`/api/assets/${id}`, { data: { favorite: true } })).ok()).toBeTruthy();
  for (const name of ["Grid sizing A", "Grid sizing B"]) {
    const created = await page.request.post("/api/collections", { data: { name } });
    expect(created.ok()).toBeTruthy();
    const collection = await created.json();
    expect((await page.request.put(`/api/collections/${collection.id}/members/${id}`)).ok()).toBeTruthy();
  }

  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const asset = button("查看 Tidal Caustics");
  const shader = button("查看 Tidal Water");
  const collection = (id: string) => button(`进入合集 Grid sizing ${id}`);
  const favoritesNav = page.getByRole("button", { name: /^我的收藏/ });
  const libraryNav = page.getByRole("button", { name: /^全部资产/ });
  const larger = button("放大预览");
  const smaller = button("缩小预览");
  const enlargeToMax = async () => {
    for (let step = 0; step < 10 && await larger.isEnabled(); step++) await larger.click();
    await expect(larger).toBeDisabled();
  };
  await page.goto("/");
  await expect(asset).toBeVisible();
  const defaultAssetWidth = await widthOf(asset);
  await enlargeToMax();
  const libraryWidth = await widthOf(asset);
  expect(libraryWidth).toBeGreaterThan(defaultAssetWidth);
  // The largest setting stays at one column even when a wider window opens up.
  await page.setViewportSize({ width: 2000, height: 900 });
  await expect.poll(() => widthOf(asset)).toBeGreaterThan(libraryWidth);
  await expect.poll(async () => Math.abs((await asset.boundingBox())!.x - (await shader.boundingBox())!.x)).toBeLessThan(1);
  await page.setViewportSize({ width: 1600, height: 900 });

  await favoritesNav.click();
  await expect.poll(() => widthOf(asset)).toBeCloseTo(defaultAssetWidth);
  await smaller.click();
  await expect.poll(() => widthOf(asset)).toBeLessThan(defaultAssetWidth);
  const favoritesWidth = await widthOf(asset);

  await button("资产合集").click();
  await expect(collection("A")).toBeVisible();
  const defaultCollectionWidth = await widthOf(collection("A"));
  await enlargeToMax();
  const directoryWidth = await widthOf(collection("A"));
  expect(directoryWidth).toBeGreaterThan(defaultCollectionWidth);
  expect((await collection("B").boundingBox())!.y).toBeGreaterThan((await collection("A").boundingBox())!.y);
  await collection("A").click();
  await expect(asset).toBeVisible();
  const defaultMemberWidth = await widthOf(asset);
  await smaller.click();
  await expect.poll(() => widthOf(asset)).toBeLessThan(defaultMemberWidth);
  const memberWidth = await widthOf(asset);

  await button("返回合集选择页").click();
  await expect.poll(() => widthOf(collection("A"))).toBeCloseTo(directoryWidth);
  await collection("B").click();
  await expect.poll(() => widthOf(asset)).toBeCloseTo(memberWidth);
  await page.reload();
  await expect.poll(() => widthOf(asset)).toBeCloseTo(memberWidth);
  await button("资产合集").click();
  await expect.poll(() => widthOf(collection("A"))).toBeCloseTo(directoryWidth);
  await favoritesNav.click();
  await expect.poll(() => widthOf(asset)).toBeCloseTo(favoritesWidth);
  await libraryNav.click();
  await expect.poll(() => widthOf(asset)).toBeCloseTo(libraryWidth);
});

test("合集瀑布流保留封面比例并按最短列排列，键盘仍按合集顺序移动", async ({ page, mockApi }) => {
  test.skip(mockApi, "用真实合集和上传封面验证目录布局");
  await page.setViewportSize({ width: 1300, height: 900 });
  await openCatalog(page);
  for (const [label, x, y] of [["A", 200, 300], ["B", 300, 150], ["C", 200, 200]] as const) {
    const record = await page.request.post("/api/collections", { data: { name: `Masonry ${label}` } });
    expect(record.ok()).toBeTruthy();
    const { id } = await record.json();
    const encoded = await page.evaluate(([width, height]) => {
      const canvas = Object.assign(document.createElement("canvas"), { width, height });
      canvas.getContext("2d")!.fillRect(0, 0, width, height);
      return canvas.toDataURL("image/png").split(",")[1];
    }, [x, y]);
    const cover = await page.request.post(`/api/collections/${id}/covers?name=cover.png`, {
      data: Buffer.from(encoded, "base64"), headers: { "Content-Type": "image/png" },
    });
    expect(cover.ok()).toBeTruthy();
  }
  await page.goto("/#collections");
  await page.evaluate(() => localStorage.setItem("collection-card-size", "440"));
  await page.reload();
  await page.getByRole("textbox", { name: "搜索合集" }).fill("Masonry");
  const card = (name: string) => page.getByRole("button", { name: `进入合集 Masonry ${name}`, exact: true });
  const [a, b, c] = [card("A"), card("B"), card("C")];
  const ratio = async (card: Locator) => {
    const box = (await card.locator("img").boundingBox())!;
    return box.width / box.height;
  };
  await expect.poll(() => ratio(a)).toBeCloseTo(0.8, 1); // Tall covers are capped, without cropping.
  await expect.poll(() => ratio(b)).toBeCloseTo(2, 1);
  await expect.poll(() => ratio(c)).toBeCloseTo(1, 1);
  await expect.poll(async () => {
    const [first, second, third] = await Promise.all([a, b, c].map(x => x.boundingBox()));
    return Math.abs(first!.y - second!.y) < 1 && second!.x > first!.x &&
      Math.abs(third!.x - second!.x) < 1 && third!.y >= second!.y + second!.height && third!.y < first!.y + first!.height;
  }).toBeTruthy();
  await a.focus();
  await page.keyboard.press("Tab");
  await expect(b).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(c).toBeFocused();
  await page.setViewportSize({ width: 390, height: 840 });
  await expect.poll(async () => {
    const [first, second, third] = await Promise.all([a, b, c].map(x => x.boundingBox()));
    return Math.abs(first!.x - second!.x) < 1 && Math.abs(first!.x - third!.x) < 1 &&
      second!.y >= first!.y + first!.height && third!.y >= second!.y + second!.height;
  }).toBeTruthy();
});

test("窄屏导入弹窗无需横向滚动即可选择文件和提交", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 800 });
  await openCatalog(page);
  await page.getByRole("button", { name: "导入资产", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "导入资产" });

  for (const [mode, submit] of [["选择文件", "导入文件"], ["合集包", "导入合集"]]) {
    await dialog.getByRole("button", { name: mode, exact: true }).click();
    await expect(dialog.locator('input[type="file"]')).toBeInViewport({ ratio: 1 });
    await expect(dialog.getByRole("button", { name: submit, exact: true })).toBeInViewport({ ratio: 1 });
  }
});

test("导入清单包后直接打开合集，而非索引任务页", async ({ page, mockApi }, info) => {
  test.skip(mockApi, "验证真实清单导入响应与合集导航");
  const errors = await openCatalog(page);
  const folder = info.outputPath("Harbor-selection");
  await cp(fileURLToPath(new URL("../../examples/Harbor-selection/", import.meta.url)), folder, { recursive: true });
  await page.getByRole("button", { name: "导入资产", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "导入资产" });
  await dialog.getByRole("button", { name: "合集包" }).click();
  await dialog.getByLabel("合集包来源").selectOption("local");
  await dialog.getByLabel("合集包绝对路径").fill(folder);
  await dialog.getByRole("button", { name: "导入合集" }).click();
  await expect(page.getByRole("heading", { name: "Harbor selection", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "查看 harbor", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "查看封面 1：cover.png" })).toBeVisible();
  expect(errors).toEqual([]);
});

test('模型转换失败显示原因，用户重试后从 GLB 打开预览', async ({ page, mockApi }, info) => {
  test.skip(mockApi || !process.env.GAME_DATABASE_BLENDER, 'Requires the real Blender converter');
  const folder = info.outputPath('model-retry');
  await mkdir(folder, { recursive: true });
  const source = join(folder, 'Retry Cube.obj');
  await writeFile(source, 'v 0 0 0\n');
  const importSource = async () => {
    const response = await page.request.post('/api/import/path', { data: { path: source } });
    expect(response.ok()).toBeTruthy();
  };
  await importSource();
  await page.goto('/#library?query=' + encodeURIComponent(JSON.stringify({ q: 'Retry Cube' })));
  await page.getByRole('button', { name: '查看 Retry Cube', exact: true }).click();
  const panel = page.getByRole('region', { name: '模型预览' });
  await expect(panel.getByText('导入时转换失败')).toBeVisible({ timeout: 25000 });
  await expect(panel.getByRole('alert')).toContainText(/GLB/);
  await writeFile(source, 'v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n');
  await importSource();
  const retryResponse = page.waitForResponse(r => r.url().endsWith('/model-glb/retry') && r.status() === 204);
  const glbResponse = page.waitForResponse(r => /\/model-glb\?/.test(r.url()) && r.ok());
  await panel.getByRole('button', { name: '重试转换' }).click();
  await retryResponse;
  expect((await glbResponse).headers()['content-type']).toBe('model/gltf-binary');
  await expect(panel.locator('canvas')).toBeVisible();
  await expect(panel.getByText(/个网格.*三角面/)).toBeVisible();
  await expect(panel.getByText('导入时转换失败')).toHaveCount(0);
});

test('合集按类型浏览，可试听、跳转进度并在模型卡片内预览', async ({ page, mockApi }, info) => {
  test.skip(mockApi, '使用真实文件、媒体播放和每组独立的成员查询');
  const folder = info.outputPath('mixed-media');
  await mkdir(folder, { recursive: true });
  for (const name of ['Channel Buoy.glb', 'Harbor Bell.wav']) {
    await cp(fileURLToPath(new URL('../../examples/Harbor/' + name, import.meta.url)), join(folder, name));
  }
  await cp(join(folder, 'Harbor Bell.wav'), join(folder, 'Second.wav'));
  const assets = ['Channel Buoy.glb', 'Harbor Bell.wav', 'Second.wav'];
  for (const [width, height] of [[16,256],[128,128]]) {
    const png = await page.evaluate(([w,h]) => {
      const c = document.createElement('canvas'); c.width=w; c.height=h;
      const ctx=c.getContext('2d')!; ctx.fillRect(0,0,1,h); return c.toDataURL().split(',')[1];
    },[width,height]);
    const name=`${width}x${height}.png`; assets.push(name); await writeFile(join(folder,name),Buffer.from(png,'base64'));
  }
  await writeFile(join(folder,'meta.import.json'), JSON.stringify({name:'Mixed media',assets:assets.map(path => ({path}))}));
  const imported=await page.request.post('/api/import/package/path',{data:{path:folder}});
  expect(imported.ok()).toBeTruthy();
  const cid=(await imported.json()).collection_id;
  await page.goto('/#collections?query='+encodeURIComponent(JSON.stringify({collection_id:cid})));
  const textures=page.getByRole('region',{name:'纹理成员'});
  const img=(name:string)=>textures.locator('article').filter({has:page.getByRole('button',{name:'查看 '+name,exact:true})}).locator('img');
  await expect(img('16x256')).toHaveCSS('image-rendering','pixelated');
  await expect.poll(()=>img('16x256').evaluate(el=>(el as HTMLImageElement).naturalWidth)).toBe(16);
  await expect(img('128x128')).not.toHaveCSS('image-rendering','pixelated');
  const audio=page.getByRole('region',{name:'音频成员'});
  await audio.getByRole('button',{name:'播放 Harbor Bell'}).click();
  await expect(audio.getByRole('button',{name:'暂停 Harbor Bell'})).toBeVisible();
  await audio.getByRole('button',{name:'播放 Second'}).click();
  await expect(audio.getByRole('button',{name:'播放 Harbor Bell'})).toBeVisible();
  await audio.getByRole('button',{name:'暂停 Second'}).click();
  const slider=audio.getByRole('slider',{name:'播放进度 Second'});
  await slider.focus(); await slider.press('End');
  await expect.poll(()=>slider.inputValue().then(Number)).toBeGreaterThan(0.5);
  const models=page.getByRole('region',{name:'模型成员'});
  const thumb=models.locator('article img').first();
  await expect(thumb).toBeVisible({timeout:25000});
  await expect.poll(()=>thumb.evaluate(el=>(el as HTMLImageElement).naturalWidth)).toBe(384);
  const image=await page.request.get((await thumb.getAttribute('src'))!);
  expect(image.headers()['content-type']).toBe('image/webp');
  expect((await image.body()).subarray(8,12).toString()).toBe('WEBP');
  const modelFile=page.waitForResponse(r=>/\/api\/assets\/\d+\/model-glb\?/.test(r.url()) && r.ok());
  await models.getByRole('button',{name:'预览模型 Channel Buoy'}).click();
  await modelFile; await expect(models.locator('canvas')).toBeVisible();
  await expect(page.getByRole('complementary',{name:'资产详情'})).toHaveCount(0);
  await models.getByRole('button',{name:'关闭预览 Channel Buoy'}).click();
  await expect(models.locator('canvas')).toHaveCount(0);

  await page.goto('/#library?query='+encodeURIComponent(JSON.stringify({q:'Harbor Bell'})));
  const button=(name:string)=>page.getByRole('button',{name, exact:true});
  await button('播放 Harbor Bell').click();
  await expect(button('暂停 Harbor Bell')).toBeVisible();
  await button('多选 Harbor Bell').click();
  await expect(button('取消选择 Harbor Bell')).toHaveAttribute('aria-pressed','true');
  await button('收藏 Harbor Bell').click();
  await expect(button('取消收藏 Harbor Bell')).toBeVisible();
  await page.goto('/#favorites');
  await button('列表视图').click();
  await expect(page.getByRole('slider',{name:'播放进度 Harbor Bell'})).toBeVisible();
  await button('查看 Harbor Bell').click();
  const inspector=page.getByRole('complementary',{name:'资产详情'});
  await inspector.getByRole('button',{name:'播放 Harbor Bell'}).click();
  await expect(inspector.getByRole('button',{name:'暂停 Harbor Bell'})).toBeVisible();
});
