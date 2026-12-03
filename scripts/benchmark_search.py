"""Run after cargo build --release. Requires Python 3 with SQLite FTS5 support."""

import argparse
import json
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
CASES = [
    ("Browse", "", "updated", 200),
    ("Keyword / 20% match", "tree", "relevance", 200),
    ("Keyword / 80% match", "stone", "relevance", 200),
    ("Type, rating and tag", "type:model rating:>=4 tag:forest", "updated", 500),
    ("Multiple tags", "(tag:forest OR tag:coast) AND tag:environment AND NOT tag:deprecated AND rating:>=4", "updated", 500),
    ("No matches", "(tag:forest OR tag:coast) AND tag:absent", "updated", 500),
]


def seed(directory):
    with sqlite3.connect(directory / "catalog.sqlite3") as db:
        db.executescript((ROOT / "backend/src/store/schema.sql").read_text("utf-8"))
        db.executescript("""
            WITH RECURSIVE n(i) AS (
                SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<100000
            )
            INSERT INTO assets(name,kind,path,rating)
            SELECT (CASE WHEN i%5=0 THEN 'Pine tree ' ELSE 'Stone ' END)||i,
                CASE WHEN i%7 IN (0,1) THEN 'model' ELSE 'texture' END,
                'assets/'||i,i%6 FROM n;
            INSERT INTO tags(name) VALUES ('biome:forest/trees'),('biome:coast/rocks'),
                ('usage:environment'),('style:lowpoly'),('state:deprecated');
            INSERT INTO asset_tags(asset_id,tag) SELECT id,
                CASE WHEN id%5=0 THEN 'biome:forest/trees' ELSE 'biome:coast/rocks' END FROM assets;
            INSERT INTO asset_tags SELECT id,'usage:environment','manual' FROM assets WHERE id%2=1;
            INSERT INTO asset_tags SELECT id,'style:lowpoly','manual' FROM assets WHERE id%3=0;
            INSERT INTO asset_tags SELECT id,'state:deprecated','manual' FROM assets WHERE id%11=0;
        """)
    db.close()


def call(process, method, params):
    request = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
    process.stdin.write(json.dumps(request) + "\n")
    process.stdin.flush()
    response = json.loads(process.stdout.readline())
    if "error" in response:
        raise RuntimeError(response["error"])
    result = response["result"]
    if result.get("isError"):
        raise RuntimeError(result["content"])
    return result


def measure(process, label, tool, arguments, target_ms):
    durations = []
    for index in range(21):
        start = time.perf_counter()
        result = call(process, "tools/call", {"name": tool, "arguments": arguments})
        if index:  # One warm-up, then 20 timed requests including JSON transport.
            durations.append((time.perf_counter() - start) * 1000)
    p95 = sorted(durations)[18]
    count = result["structuredContent"].get("total", 1)
    status = "pass" if p95 < target_ms else "over"
    print(f"{label:<22} {count:>7} {statistics.median(durations):>8.1f} {p95:>8.1f}"
          f" {target_ms:>8} {status:>6}", flush=True)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    binary = ROOT / "target/release" / ("game-database.exe" if os.name == "nt" else "game-database")
    cli.add_argument("--binary", type=Path, default=binary)
    cli.add_argument("--temp-dir", type=Path, help="Parent directory for the disposable catalog")
    args = cli.parse_args()
    if not args.binary.is_file():
        cli.error(f"Missing executable {args.binary}. Run cargo build --release first.")
    with tempfile.TemporaryDirectory(prefix="catalog-bench-", dir=args.temp_dir) as tmp:
        directory = Path(tmp).resolve()
        seed(directory)
        with subprocess.Popen(
            [str(args.binary.resolve()), "mcp"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf8",
            env={**os.environ, "GAME_DATABASE_DATA_DIR": str(directory)},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        ) as process:
            try:
                call(process, "initialize", {"protocolVersion": "2025-11-25",
                     "clientInfo": {"name": "search-benchmark", "version": "1"}, "capabilities": {}})
                process.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
                print("Scenario               Matches   P50 ms   P95 ms   Target   P95")
                for label, query, order, target in CASES:
                    measure(process, label, "search_assets", {"query": query, "sort": order, "limit": 24}, target)
                measure(process, "Asset detail", "get_asset", {"asset_id": 85233}, 100)
            finally:
                process.stdin.close()


if __name__ == "__main__":
    main()
