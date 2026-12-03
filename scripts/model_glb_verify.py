"""Disposable integration check for the real CLI, HTTP worker and MCP transport.

Usage: python scripts/model_glb_verify.py <built executable> <Blender 5 executable> <isolated web dir>
"""
import argparse
import base64
import contextlib
import io
import json
import os
import queue
import shutil
import sqlite3
import struct
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path


TRIANGLE = b'v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n'
NOTICE = 'Model fixture author — CC BY\nSecond line'


def require(pred, value):
    if not pred:
        raise AssertionError(value)


def inspect_glb(raw):
    magic, version, declared, n, chunk = struct.unpack_from('<4sIII4s', raw)
    require((magic, version, declared, chunk) == (b'glTF', 2, len(raw), b'JSON'), 'bad GLB envelope')
    doc = json.loads(raw[20:20+n])
    size, name = struct.unpack_from('<I4s', raw, 20+n)
    require(name == b'BIN\0' and size == len(raw) - 28 - n, 'bad GLB BIN chunk')
    require(len(doc['buffers']) == 1 and 'uri' not in doc['buffers'][0], doc['buffers'])
    binary = memoryview(raw)[28+n:]
    declared = doc['buffers'][0]['byteLength']
    require(0 <= len(binary) - declared <= 3, 'GLB buffer length or padding')
    views = doc['bufferViews']
    for view in views:
        start = view.get('byteOffset', 0)
        require(view['buffer'] == 0 and 0 <= start < start+view['byteLength'] <= declared, view)
    def walk(value):
        if isinstance(value, dict):
            require('uri' not in value, value.get('uri'))
            for k, child in value.items():
                if k != 'extras':
                    walk(child)
        elif isinstance(value, list):
            for child in value:
                walk(child)
    walk(doc)
    positions = [doc['accessors'][p['attributes']['POSITION']]['count']
                 for m in doc['meshes'] for p in m['primitives']]
    require(positions and all(n >= 3 for n in positions), positions)
    for image in doc.get('images', []):
        view = views[image['bufferView']]
        start = view.get('byteOffset', 0)
        signature = bytes(binary[start:start+12])
        prefixes = (b'\x89PNG\r\n\x1a\n', b'\xff\xd8\xff', b'RIFF', b'\xabKTX 20\xbb\r\n\x1a\n')
        require(signature.startswith(prefixes), image)
    return doc


def fixture(root, blender):
    texture = Path(__file__).resolve().parents[1] / 'examples' / 'Harbor' / 'Tidal Caustics.png'
    shutil.copyfile(texture, root / 'shared.png')
    (root/'source.obj').write_bytes(TRIANGLE)
    (root/'broken.obj').write_text('v 0 0 0\n', encoding='ascii')
    (root/'outside.obj').write_bytes(b'mtllib ../outside.mtl\n' + TRIANGLE)
    (root.parent/'outside.mtl').write_text('newmtl leaked\nKd 0 1 0\n', encoding='ascii')
    (root/'missing.obj').write_bytes(b'mtllib missing.mtl\n' + TRIANGLE)
    (root/'unsupported.stl').write_text('solid empty\nendsolid empty\n', encoding='ascii')
    positions = struct.pack('<9f', 0,0,0, 1,0,0, 0,1,0)
    uvs = struct.pack('<6f', 0,0, 1,0, 0,1)
    (root/'fixture.bin').write_bytes(positions + uvs)
    document = {
        'asset': {'version':'2.0'}, 'scene':0, 'scenes':[{'nodes':[0]}], 'nodes':[{'mesh':0, 'translation':[2,3,4]}],
        'meshes':[{'primitives':[{'attributes':{'POSITION':0, 'TEXCOORD_0':1}, 'material':0}]}],
        'textures':[{'source':0}], 'images':[{'uri':'shared.png'}],
        'materials':[{'pbrMetallicRoughness':{'baseColorTexture':{'index':0}}}],
        'accessors':[{'bufferView':0,'count':3,'componentType':5126,'type':'VEC3','min':[0,0,0],'max':[1,1,0]},
                     {'bufferView':1,'count':3,'componentType':5126,'type':'VEC2'}],
        'bufferViews':[{'buffer':0,'byteLength':36},{'buffer':0,'byteOffset':36,'byteLength':24}],
        'buffers':[{'uri':'fixture.bin','byteLength':60}],
    }
    (root/'fixture.gltf').write_text(json.dumps(document), encoding='ascii')
    negative = json.loads(json.dumps(document))
    negative['images'][0]['uri'] = 'https://127.0.0.1:1/unreachable.png'
    (root/'network.gltf').write_text(json.dumps(negative), encoding='ascii')
    negative['images'][0]['uri'] = '%2e%2e/shared.png'
    shutil.copyfile(texture, root.parent / 'shared.png')
    (root/'escape.gltf').write_text(json.dumps(negative), encoding='ascii')
    native = Path(__file__).resolve().parents[1] / 'examples' / 'Harbor' / 'Channel Buoy.glb'
    native_bytes = native.read_bytes()
    (root/'native.glb').write_bytes(native_bytes)
    json_size = int.from_bytes(native_bytes[12:16], 'little')
    unsafe = json.loads(native_bytes[20:20+json_size])
    unsafe.setdefault('images', []).append({'uri':'file:///unregistered.png'})
    unsafe_json = json.dumps(unsafe).encode('ascii')
    unsafe_json += b' ' * (-len(unsafe_json) % 4)
    payload = native_bytes[20+json_size:]
    (root/'unsafe-native.glb').write_bytes(struct.pack('<4sIII4s', b'glTF', 2, 20+len(unsafe_json)+len(payload), len(unsafe_json), b'JSON') + unsafe_json + payload)
    # FBX and Blend are written by Blender, not synthetic bytes with made-up signatures.
    script = root.parent/'create.py'
    script.write_text('''import bpy, sys
from pathlib import Path
root = Path(sys.argv[-1])
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.mesh.primitive_cube_add()
obj = bpy.context.object
obj.location.x = 2
obj.rotation_euler.z = 0.1
obj.keyframe_insert(data_path='rotation_euler',frame=1)
obj.rotation_euler.z = 0.5
obj.keyframe_insert(data_path='rotation_euler',frame=10)
material = bpy.data.materials.new('Fixture texture')
material.use_nodes = True
obj.data.materials.append(material)
texture = material.node_tree.nodes.new('ShaderNodeTexImage')
texture.image = bpy.data.images.load(str(root/'shared.png'))
material.node_tree.links.new(texture.outputs['Color'], material.node_tree.nodes.get('Principled BSDF').inputs['Base Color'])
bpy.ops.export_scene.fbx(filepath=str(root/'created.fbx'), path_mode='COPY', embed_textures=True)
texture.image.filepath = '//shared.png'
bpy.ops.wm.save_as_mainfile(filepath=str(root/'created.blend'),compress=True)
''', encoding='ascii')
    child = subprocess.run([blender,'-b','--factory-startup','--disable-autoexec','--python-exit-code','1','-t','2','--python',script,'--',root], text=True, capture_output=True, timeout=90)
    require(child.returncode == 0, child.stdout + child.stderr)
    return document


class HTTP:
    def __init__(self, base):
        self.base = base

    def send(self, path, body=None, method=None, status=200, raw=False):
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(self.base+path, data, {'Content-Type':'application/json'}, method=method)
        try:
            response = urllib.request.urlopen(req, timeout=15)
        except urllib.error.HTTPError as error:
            response = error
        with response:
            body = response.read()
            require(response.status == status, (path, response.status, body[:300]))
            return body if raw else json.loads(body) if body else None

    def glb(self, aid, state=None):
        until = time.monotonic() + 40
        while True:
            result = self.send(f'/api/assets/{aid}/model-glb/status')
            if state is None or result['state'] == state:
                return result
            require(time.monotonic() < until, (aid,state,result))
            time.sleep(.25)

    def thumbnail(self, aid, previous=None):
        until = time.monotonic() + 40
        while True:
            asset = self.send(f'/api/assets/{aid}')
            url = asset['preview_url']
            if url and url != previous:
                image = self.send(url, raw=True)
                require(image[:4] == b'RIFF' and image[8:12] == b'WEBP', (aid, url, image[:12]))
                return url, image
            require(asset['metadata'].get('model_thumbnail') != 'failed' and time.monotonic() < until,
                    ('thumbnail not generated', aid, url, previous))
            time.sleep(.25)


@contextlib.contextmanager
def server(binary, env):
    with subprocess.Popen([binary,'serve'], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, encoding='utf-8', errors='replace') as server:
        lines = queue.Queue()
        logs = []
        def read():
            for line in server.stderr:
                logs.append(line)
                lines.put(line)
        thread = threading.Thread(target=read, daemon=True)
        thread.start()
        try:
            start = time.monotonic()
            while True:
                line = lines.get(timeout=max(.1,15 - (time.monotonic() - start)))
                if 'listening at http://' in line:
                    break
            yield HTTP(line.split('listening at ')[1].strip())
        except BaseException:
            print(''.join(logs))
            raise
        finally:
            server.terminate()
            server.wait(timeout=15)


class MCP:
    def __init__(self, proc):
        self.proc = proc
        self.rpc('initialize', {'protocolVersion':'2025-11-25'})

    def rpc(self, method, params):
        self.proc.stdin.write(json.dumps(dict(jsonrpc='2.0', id=1, method=method, params=params))+'\n')
        self.proc.stdin.flush()
        return json.loads(self.proc.stdout.readline())['result']

    def call(self, tool, args, success=True):
        r = self.rpc('tools/call', {'name':tool,'arguments':args})
        require(bool(r.get('isError')) != success, r)
        return r['structuredContent'] if success else r['content'][0]['text']

    def download(self, asset=False, fmt=None, check_cursor=False, **args):
        tool = 'download_asset' if asset else 'download_collection'
        if fmt:
            args['model_format'] = fmt
        args['chunk_bytes'] = 768
        part = self.call(tool,args)
        if check_cursor:
            mismatch = dict(args, cursor=part['next_cursor'], model_format='original')
            require('model_format differs' in self.call(tool,mismatch,False), mismatch)
        output = bytearray()
        while True:
            require(len(output) == part['offset'], part['offset'])
            output.extend(base64.b64decode(part['data'], validate=True))
            if not part['next_cursor']:
                break
            part = self.call(tool, dict(args, cursor=part['next_cursor']))
        require(len(output) == part['total_bytes'], part['total_bytes'])
        return zipfile.ZipFile(io.BytesIO(output))


@contextlib.contextmanager
def mcp(binary, env):
    with subprocess.Popen([binary,'mcp'], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf-8') as proc:
        try:
            yield MCP(proc)
        finally:
            proc.stdin.close()
            proc.wait(timeout=15)


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    for name in ('binary','blender','web'):
        arg.add_argument(name, type=Path)
    args = arg.parse_args()
    binary, blender, web = (getattr(args,n).resolve(strict=True) for n in ('binary','blender','web'))
    with tempfile.TemporaryDirectory(prefix='atlas-glb-verify-') as tmp:
        tmp = Path(tmp)
        root, data = tmp/'source', tmp/'catalog'
        root.mkdir()
        document = fixture(root, blender)
        originals = {p.name:p.read_bytes() for p in root.iterdir()}
        env = dict(os.environ, GAME_DATABASE_DATA_DIR=str(data), GAME_DATABASE_WEB_DIR=str(web),
                   GAME_DATABASE_BLENDER=str(blender), GAME_DATABASE_MCP_IMPORT_ROOTS=str(tmp), GAME_DATABASE_ADDR='127.0.0.1:0')
        subprocess.run([binary,'index',root],env=env,check=True,timeout=60)
        # Index-only process queues durable work, but never runs Blender.
        with contextlib.closing(sqlite3.connect(data/'catalog.sqlite3')) as db:
            ids = dict(db.execute('SELECT name,id FROM assets WHERE kind=\'model\' AND name<>\'created\''))
            queued = set(db.execute("SELECT a.name,a.format FROM model_glb_derivatives d JOIN assets a ON a.id=d.asset_id WHERE d.state='pending'"))
            require({name for name, fmt in queued} == (set(ids) - {'unsupported'}) | {'created'}
                    and {fmt for name, fmt in queued if name=='created'} == {'blend','fbx'}, queued)
        with server(binary, env) as http:
            for name in ('source','fixture','native'):
                http.glb(ids[name], 'ready')
                model = http.send(f'/api/assets/{ids[name]}/model-glb',raw=True)
                value = inspect_glb(model)
                if name == 'native':
                    require(model == originals['native.glb'], 'GLB was needlessly replaced')
                if name == 'fixture':
                    require(value['nodes'] == document['nodes'] and value['materials'] == document['materials'], 'repacker changed transforms/materials')
            with contextlib.closing(sqlite3.connect(data/'catalog.sqlite3')) as db:
                models = dict(db.execute("SELECT format,id FROM assets WHERE name='created'"))
            for fmt, aid in models.items():
                http.glb(aid,'ready')
                doc = inspect_glb(http.send(f'/api/assets/{aid}/model-glb',raw=True))
                require(doc.get('animations') and doc.get('images'), f'{fmt} lost animation or textures')
            for name, cause in [('broken','GLB'),('outside','outside'),('missing','Missing dependency'),('network','Non-local'),('escape','outside'),('unsafe-native','external URI')]:
                result = http.glb(ids[name],'failed')
                require(cause.lower() in result['error'].lower(), result)
            require(http.glb(ids['unsupported'])['state'] == 'unavailable','unexpected STL conversion')
            source_id = ids['source']
            url, image = http.thumbnail(source_id)
            for aid in (*models.values(), ids['native'], ids['fixture']):
                http.thumbnail(aid)
            require(not http.send(f'/api/assets/{ids["outside"]}')['preview_url'], 'failed OBJ got a preview')
            (root/'source.obj').write_bytes(TRIANGLE.replace(b'v 1 0 0', b'v 4 0 0'))
            http.send('/api/import/path',{'path':str(root)})
            require(http.thumbnail(source_id, previous=url)[1] != image, 'OBJ thumbnail kept the previous geometry')
            (root/'source.obj').write_bytes(originals['source.obj'])
            fid = ids['fixture']
            before = http.glb(fid)['revision']
            (root/'fixture.bin').write_bytes(struct.pack('<f', 3) + originals['fixture.bin'][4:])
            http.send('/api/import/path',{'path':str(root)})
            http.glb(fid,'ready')
            require(http.glb(fid)['revision'] != before,'registered buffer change did not refresh derived GLB')
            (root/'fixture.bin').write_bytes(originals['fixture.bin'])
            (root/'broken.obj').write_bytes(TRIANGLE)
            http.send('/api/import/path',{'path':str(root)})
            http.glb(fid,'ready')
            require(http.glb(ids['broken'])['state'] == 'failed', 'a changed primary retried the failed record')
        # An explicit history pass after restart must leave prior failed states alone.
        hist = tmp/'history'
        subprocess.run([binary,'model-glb-backfill',data,hist,'--pilot'],env=env,check=True,timeout=90)
        subprocess.run([binary,'model-glb-backfill',data,hist],env=env,check=True,timeout=90)
        require(not (hist/'events.jsonl').read_text(encoding='utf-8').strip(),'history retried terminal rows')
        with server(binary, env) as http, mcp(binary, env) as client:
            require(http.glb(ids['broken'])['state'] == 'failed', 'restart retried a failed record')
            http.send(f'/api/assets/{ids["broken"]}/model-glb/retry',method='POST',status=204)
            http.glb(ids['broken'],'ready')
            shape = client.call('get_asset', {'asset_id':fid})
            require(shape['model_glb']['state'] == 'ready', shape)
            with urllib.request.urlopen(urllib.request.Request(http.base+'/api/import/file?name=uploaded.obj', TRIANGLE, method='POST'), timeout=15) as result:
                uploaded_id = json.load(result)['id']
            http.glb(uploaded_id, 'ready')
            require(http.send(f'/api/assets/{uploaded_id}/file',raw=True) == TRIANGLE, 'uploaded primary changed')
            single = tmp/'single-root'
            single.mkdir()
            for name in ('fixture.gltf','fixture.bin','shared.png'):
                shutil.copyfile(root/name,single/name)
            single_id = client.call('import_asset_path',{'path':str(single/'fixture.gltf')})['asset_ids'][0]
            revision = http.glb(single_id,'ready')['revision']
            (single/'fixture.bin').write_bytes(struct.pack('<f', 2) + originals['fixture.bin'][4:])
            until = time.monotonic() + 20
            while True:
                next_revision = http.glb(single_id).get('revision')
                if next_revision and next_revision != revision:
                    break
                require(time.monotonic() < until, 'single-file dependency did not auto-refresh')
                time.sleep(.25)
            # Path, metadata and licenses are assembled by MCP, independent of HTTP.
            pack = tmp/'package'
            pack.mkdir()
            for name in ('fixture.gltf','fixture.bin','shared.png'):
                shutil.copyfile(root/name, pack/name)
            http.send('/api/import/path',{'path':str(pack)})  # Register dependency bytes without making the buffer a member.
            (pack/'meta.import.json').write_text(json.dumps({'name':'GLB verification','license':{'type':'CC-BY-4.0','statement':NOTICE},'assets':[{'path':name} for name in ('fixture.gltf','shared.png')]}),encoding='utf-8')
            cid = client.call('import_collection_package',{'path':str(pack)})['collection_id']
            members = client.call('search_assets',{'query':{'collection_id':cid}})['items']
            mid = next(a['id'] for a in members if a['kind']=='model')
            http.glb(mid,'ready')
            with client.download(collection_id=cid) as archive:
                require(archive.read('fixture.gltf') == originals['fixture.gltf'], 'default collection changed original')
                require(archive.read('fixture.bin') == originals['fixture.bin'], 'default collection lost buffer')
            with client.download(collection_id=cid,fmt='glb',check_cursor=True) as archive:
                expected = {'meta.import.json','collection.json','ATTRIBUTIONS.txt','fixture.glb','shared.png'}
                require(set(archive.namelist()) == expected, archive.namelist())
                require(archive.read('shared.png') == originals['shared.png'], 'shared texture was dropped')
                exported = archive.read('fixture.glb')
                inspect_glb(exported)
                manifest = json.loads(archive.read('meta.import.json'))
                require({a['path'] for a in manifest['assets']} == {'fixture.glb','shared.png'}, manifest)
                attribution = archive.read('ATTRIBUTIONS.txt').decode()
                require(NOTICE in attribution and 'fixture.glb' in attribution and 'fixture.gltf' not in attribution, attribution)
                inventory = next(m for m in json.loads(archive.read('collection.json'))['members'] if m['id']==mid)
                require(inventory['format']=='glb' and inventory['files'][0]['size_bytes']==len(exported) and len(inventory['files'][0]['checksum'])==64, inventory)
            with client.download(asset=True,asset_id=mid) as original, client.download(asset=True,asset_id=mid,fmt='glb') as converted:
                require(original.read('fixture.gltf') == originals['fixture.gltf'] and converted.read('fixture.glb') == exported, 'asset variant selection')
            unavailable = client.call('download_asset',{'asset_id':ids['outside'],'model_format':'glb'},False)
            require(str(ids['outside']) in unavailable and 'outside' in unavailable,unavailable)
            failed_collection = client.call('import_collection', {'name':'Unavailable models','members':[{'asset_id':ids[name]} for name in ('outside','missing')]})['collection_id']
            unavailable = client.call('download_collection', {'collection_id':failed_collection,'model_format':'glb'}, False)
            require(all(f'#{ids[name]} {name}' in unavailable for name in ('outside','missing')), unavailable)
            (pack/'FIXTURE.obj').write_bytes(TRIANGLE)
            (pack/'meta.import.json').write_text(json.dumps({'name':'GLB verification','assets':[{'path':'FIXTURE.obj'}]}),encoding='utf-8')
            client.call('import_collection_package',{'path':str(pack)})
            opts = {'collection_id':cid,'model_format':'glb'}
            mid2 = next(a['id'] for a in client.call('search_assets',{'query':{'collection_id':cid}})['items'] if a['format']=='obj')
            http.glb(mid2, 'ready')
            require('collision' in client.call('download_collection',opts,False).lower(), 'same stem did not collide')
            source_id = ids['source']
            glb = http.send(f'/api/assets/{source_id}/model-glb',raw=True)
            selection = {'assets':[source_id], 'collections':[]}
            active = client.call('download_asset',{'asset_id':source_id,'model_format':'glb','chunk_bytes':1})
            http.send('/api/trash/move',selection,status=204)
            http.send(f'/api/assets/{source_id}/model-glb',status=404)
            require('no longer active' in client.call('download_asset',{'asset_id':source_id,'model_format':'glb','cursor':active['next_cursor']},False), 'trash did not retire snapshot')
            http.send('/api/trash/restore',selection,status=204)
            require(http.send(f'/api/assets/{source_id}/model-glb',raw=True)==glb, 'restored artifact changed')
            http.send('/api/trash/move',selection,status=204)
            preview = http.send('/api/trash/purge/preview',selection)
            managed = [f for f in preview['files'] if f['action']=='managed' and f['path'].endswith('.glb')]
            require(len(managed)==1 and Path(managed[0]['path']).is_file(), preview)
            http.send('/api/trash/purge',{'selection':selection,'token':preview['token']},status=204)
            require(not Path(managed[0]['path']).exists(), 'purge did not remove the derivative')
            require((root/'source.obj').read_bytes() == originals['source.obj'], 'purge touched an indexed original')
        for name, before in originals.items():
            if name != 'broken.obj':
                require((root/name).read_bytes() == before, f'source changed: {name}')
        print('PASS: CLI queue, real FBX/Blend animation, OBJ and glTF dependencies, native GLB byte reuse, denied/missing dependencies, refresh/terminal/restart/retry, MCP ZIPs and cursor, trash/restore/purge')


if __name__ == '__main__':
    main()
