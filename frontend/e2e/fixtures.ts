import { test as base, expect } from "@playwright/test";
import { spawn, type ChildProcessByStdio } from "node:child_process";
import { access, copyFile, mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import type { Readable } from "node:stream";
import { fileURLToPath } from "node:url";
import { mockCatalog, mockCatalogOrigin } from "./mock-catalog";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const web = resolve(process.env.GAME_DATABASE_WEB_DIR || join(repo, "frontend", "dist"));
const target = resolve(process.env.CARGO_TARGET_DIR || join(repo, "target"));
const backend = join(target, "debug", process.platform === "win32" ? "game-database.exe" : "game-database");
const samples = ["Tidal Caustics.png", "Tidal Water.gdshader"];

function listeningURL(server: ChildProcessByStdio<null, null, Readable>): Promise<string> {
  return new Promise((ready, fail) => {
    const lines = createInterface({ input: server.stderr });
    let diagnostic = "";
    const timeout = setTimeout(() => fail(new Error(`Backend startup timed out.\n${diagnostic}`)), 15_000);
    server.once("error", fail);
    lines.on("line", (line: string) => {
      diagnostic = (diagnostic + line + "\n").slice(-4000);
      const address = /^Game Database listening at (http:\/\/127\.0\.0\.1:\d+)$/.exec(line);
      if (address) {
        clearTimeout(timeout);
        ready(address[1]);
      }
    });
    lines.once("close", () => {
      clearTimeout(timeout);
      fail(new Error(`Backend closed before reporting its address.\n${diagnostic}`));
    });
  });
}

export type CatalogOptions = { mockApi: boolean; catalogSample: 'harbor' | 'single-original' };

export const test = base.extend<{}, CatalogOptions & { catalogURL: string }>({
  mockApi: [false, { option: true, scope: "worker" }],
  catalogSample: ['harbor', { option: true, scope: 'worker' }],
  catalogURL: [async ({ mockApi, catalogSample }, use) => {
    if (mockApi) {
      await use(mockCatalogOrigin);
      return;
    }
    await access(join(web, "index.html"));
    await access(backend);
    const directory = await mkdtemp(join(tmpdir(), "asset-atlas-e2e-"));
    try {
      const assets = join(directory, "assets");
      await mkdir(assets);
      const selectedSamples = catalogSample === 'harbor' ? samples : samples.slice(0, 1);
      for (const file of selectedSamples) {
        await copyFile(join(repo, "examples", "Harbor", file), join(assets, file));
      }
      const server = spawn(backend, ["serve"], {
        cwd: repo,
        env: { ...process.env, GAME_DATABASE_ADDR: "127.0.0.1:0",
          GAME_DATABASE_DATA_DIR: join(directory, "data"), GAME_DATABASE_WEB_DIR: web },
        stdio: ["ignore", "ignore", "pipe"],
        windowsHide: true,
      });
      const closed = new Promise<void>((done) => server.once("close", () => done()));
      try {
        const url = await listeningURL(server);
        const response = await fetch(new URL("/api/import/path", url), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ path: assets }),
          signal: AbortSignal.timeout(15_000),
        });
        if (!response.ok) throw new Error(`Fixture import returned ${response.status}: ${await response.text()}`);
        const imported = await response.json();
        expect(imported.errors).toEqual([]);
        expect(imported.total).toBe(selectedSamples.length);
        await use(url);
      } finally {
        server.kill();
        await closed;
      }
    } finally {
      await rm(directory, { recursive: true, force: true, maxRetries: 3 });
    }
  }, { scope: "worker" }],
  baseURL: async ({ catalogURL }, use) => { await use(catalogURL); },
  page: async ({ page, mockApi }, use) => {
    if (mockApi) await mockCatalog(page);
    await use(page);
  },
});

export { expect };
