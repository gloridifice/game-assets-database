import type { Page } from "@playwright/test";
import { stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Asset } from "../src/types";

export const mockCatalogOrigin = "http://asset-atlas.test";
const dist = resolve(process.env.GAME_DATABASE_WEB_DIR || fileURLToPath(new URL("../dist/", import.meta.url)));
const samples = fileURLToPath(new URL("../../examples/Harbor/", import.meta.url));

export async function mockCatalog(page: Page): Promise<void> {
  const entries = [
    { id: 1, name: "Tidal Caustics", kind: "texture", format: "png", preview_url: "/api/assets/1/file", description: "Repeating ripple light texture." },
    { id: 2, name: "Tidal Water", kind: "shader", format: "gdshader", preview_url: null, description: "Shallow-water shader for the harbor." },
  ];
  const assets: Asset[] = await Promise.all(entries.map(async (entry) => {
    const path = join(samples, entry.name + "." + entry.format);
    const file = await stat(path);
    return {
      ...entry, path, size_bytes: file.size, created_at: file.mtimeMs, updated_at: file.mtimeMs,
      tags: [], collections: [], favorite: false, metadata: {}, rating: null,
    };
  }));
  const texture = assets[0];

  await page.route("**/*", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    if (url.origin === mockCatalogOrigin) {
      if (request.method() === "POST" && path === "/api/search") {
        const { q = "", page = 1, page_size = 36 } = request.postDataJSON();
        const matches = assets.filter((asset) => asset.name.toLowerCase().includes(q.toLowerCase()));
        const items = matches.slice((page - 1) * page_size, page * page_size);
        return route.fulfill({ json: { items, total: matches.length, page, page_size } });
      }
      if (request.method() === "GET") {
        switch (path) {
          case "/":
            return route.fulfill({ path: join(dist, "index.html"), contentType: "text/html; charset=utf-8" });
          case "/api/stats":
            return route.fulfill({ json: { total: assets.length, favorites: 0, types: { texture: 1, shader: 1 } } });
          case "/api/roots":
          case "/api/saved-queries":
          case "/api/tags":
          case "/api/collections":
          case "/api/assets/1/relations":
            return route.fulfill({ json: [] });
          case "/api/assets/1/file":
            return route.fulfill({ path: texture.path, contentType: "image/png" });
          case "/api/assets/1/files": {
            const name = texture.name + "." + texture.format;
            return route.fulfill({ json: [{ name, relative_path: name, role: "primary", size_bytes: texture.size_bytes }] });
          }
        }
        if (/^\/assets\/[\w.-]+\.(?:js|css)$/.test(path)) {
          return route.fulfill({ path: join(dist, path.slice(1)) });
        }
      }
    }
    await route.abort();
    throw new Error(`Unexpected mock catalog request: ${request.method()} ${request.url()}`);
  });
}
