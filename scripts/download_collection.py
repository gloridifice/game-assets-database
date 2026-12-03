"""Save a collection ZIP from the Asset Atlas stdio MCP server (Python 3)."""
import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import sys


def download(server, env, collection_id, dest):
    # Keep one MCP connection for the lifetime of the cursor. Never replace an existing file.
    with subprocess.Popen([str(server), 'mcp'], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding='utf-8') as proc:
        seq = 0

        def rpc(method, params):
            nonlocal seq
            seq += 1
            proc.stdin.write(json.dumps(dict(jsonrpc='2.0', id=seq, method=method, params=params)) + '\n')
            proc.stdin.flush()
            while line := proc.stdout.readline():
                response = json.loads(line)
                if response.get('id') != seq:
                    continue
                if 'error' in response:
                    raise RuntimeError(response['error']['message'])
                return response['result']
            raise RuntimeError('MCP server closed the connection')

        try:
            rpc('initialize', dict(protocolVersion='2025-11-25', capabilities={},
                                   clientInfo=dict(name='collection-downloader', version='1')))
            proc.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
            proc.stdin.flush()
            args = dict(collection_id=collection_id, chunk_bytes=196608)
            stream = dest.open('xb')
            try:
                with stream:
                    while True:
                        result = rpc('tools/call', dict(name='download_collection', arguments=args))
                        if result.get('isError'):
                            raise RuntimeError(result['content'][0]['text'])
                        chunk = result['structuredContent']
                        if stream.tell() != chunk['offset'] or chunk['collection_id'] != collection_id:
                            raise ValueError('Unexpected collection or byte offset')
                        stream.write(base64.b64decode(chunk['data'], validate=True))
                        if chunk['next_cursor'] is None:
                            if stream.tell() != chunk['total_bytes']:
                                raise ValueError('Incomplete ZIP download')
                            return stream.tell()
                        args['cursor'] = chunk['next_cursor']
            except BaseException:
                dest.unlink(missing_ok=True)
                raise
        finally:
            proc.stdin.close()


def main():
    repo = Path(__file__).resolve().parents[1]
    exe = 'game-database.exe' if os.name == 'nt' else 'game-database'
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('collection_id', type=int)
    parser.add_argument('output', type=Path, help='New client-side ZIP path (parent must exist)')
    parser.add_argument('--server', type=Path, default=repo / 'target' / 'release' / exe)
    parser.add_argument('--data-dir', type=Path, default=Path(os.environ.get('GAME_DATABASE_DATA_DIR', repo / 'data')))
    args = parser.parse_args()
    env = {**os.environ, 'GAME_DATABASE_DATA_DIR': str(args.data_dir.resolve())}
    env.pop('GAME_DATABASE_MCP_IMPORT_ROOTS', None)  # Only the read-only server is needed.
    size = download(args.server.resolve(), env, args.collection_id, args.output)
    print(f'Saved {args.output.resolve()} ({size:,} bytes)')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, KeyError, RuntimeError) as exc:
        sys.exit(str(exc))
