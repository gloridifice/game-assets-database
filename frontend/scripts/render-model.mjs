// JSON lines on stdin/stdout. A fresh sandboxed context per asset; reuse only Chromium.
import { chromium } from 'playwright-core';
import { createInterface } from 'node:readline';
const [bundle, server] = process.argv.slice(2);
// Synthetic secure origin enables WebGPU. Requests are still fulfilled locally.
const origin = 'https://model.invalid';
const browser = await chromium.launch({channel: process.platform === 'win32' ? 'chrome' : undefined,
  executablePath:process.env.GAME_DATABASE_CHROME_PATH || undefined, chromiumSandbox:true, args:['--enable-unsafe-swiftshader']});
process.stdin.on('end', () => void browser.close());
for await (const line of createInterface({input:process.stdin})) {
  const request = JSON.parse(line);
  const {id, derivative} = typeof request === 'number' ? {id: request, derivative: false} : request;
  const context = await browser.newContext({serviceWorkers:'block'});
  try {
    const page = await context.newPage();
    let budget = 128 * 1024 * 1024;
    await context.route('**/*', async route => {
      try {
        const u = new URL(route.request().url());
        if (u.origin !== origin) return await route.abort();
        if (u.pathname === '/') return await route.fulfill({contentType:'text/html',body:'<!doctype html><title>Model preview</title>'});
        if (!u.pathname.startsWith('/model/')) return await route.abort();
        const main = u.pathname === '/model/main';
        if (derivative && !main) return await route.abort(); // A converted GLB is self-contained.
        const source = derivative ? 'model-glb' : main ? 'file' : 'file?path='+encodeURIComponent(decodeURIComponent(u.pathname.slice(7)));
        const response = await fetch(`${server}/api/assets/${id}/${source}`, {redirect:'error', signal:AbortSignal.timeout(10000)});
        const n = Number(response.headers.get('content-length') ?? NaN);
        if (!response.ok || !Number.isSafeInteger(n) || n <= 0 || (budget -= n) < 0) { await response.body?.cancel(); return await route.abort(); }
        await route.fulfill({body:Buffer.from(await response.arrayBuffer()),contentType:'application/octet-stream'});
      } catch { await route.abort().catch(()=>{}); }
    });
    await page.goto(origin); await page.addScriptTag({path:bundle});
    const image = await page.evaluate(() => window.renderThumbnail());
    console.log(JSON.stringify({image}));
  } catch (e) { console.log(JSON.stringify({error:String(e).slice(0,500)})); }
  finally { await context.close(); }
}
await browser.close();
