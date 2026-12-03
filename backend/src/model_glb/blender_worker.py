"""Private Blender subprocess protocol. One request at a time, no source writes."""
import base64
import json
import os
import re
import shlex
import shutil
import stat
import struct
import sys
import urllib.parse
from pathlib import Path

import bpy
from _blendfile_header import BlendFileHeader, BlendHeaderError, BlockHeader
from bpy_extras import image_utils

MAX_BYTES = 256 * 1024 * 1024
IMAGES = {'.png', '.jpg', '.jpeg', '.webp', '.bmp', '.tga', '.tif', '.tiff', '.dds', '.exr', '.hdr', '.ktx2'}
RESERVED = re.compile(r'(?i)^(con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])(?:\.|$)')


def require(condition, message):
    if not condition:
        raise ValueError(message)


class Inputs:
    def __init__(self, path, root):
        self.path = Path(path)
        self.root = Path(root)
        self.files = {}
        self.size = 0
        self.add(self.path)

    def add(self, path):
        require(path.is_relative_to(self.root), 'Input is outside the registered root')
        # Reject reparse points (including junctions), special files and hard links.
        # Check each component before opening any bytes, not just the final path.
        for p in (path, *path.parents):
            info = p.lstat()
            require(not (stat.S_ISLNK(info.st_mode) or getattr(info, 'st_file_attributes', 0) & 0x400),
                    f'Linked input path: {p.name}')
        info = path.stat()
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, f'Not an ordinary input file: {path.name}')
        if str(path) not in self.files:
            self.size += info.st_size
            require(self.size <= MAX_BYTES and len(self.files) < 512, 'Model inputs exceed conversion limits')
            self.files[str(path)] = [str(path), info.st_size, info.st_mtime_ns]
        return path

    def reference(self, base, ref, suffixes=None):
        ref = ref.replace('\\', '/')
        require(ref and not ref.startswith('/') and not any(ord(ch) < 32 or ch in ':<>|?*"' for ch in ref),
                f'Absolute or invalid input reference: {ref[:180]}')
        for part in ref.split('/'):
            require(part in ('', '.', '..') or (not RESERVED.match(part) and not part.endswith((' ', '.'))),
                    f'Invalid local input reference: {ref[:180]}')
        path = Path(os.path.abspath(base / ref))
        require(suffixes is None or path.suffix.lower() in suffixes, f'Unsupported dependency type: {path.name}')
        try:
            return self.add(path)
        except FileNotFoundError as e:
            raise ValueError(f'Missing dependency: {ref[:180]}') from e


def uri_bytes(uri, inputs, suffixes=None):
    require(isinstance(uri, str), 'Invalid glTF URI')
    if uri.startswith('data:'):
        head, _, encoded = uri.partition(',')
        require(head.endswith(';base64'), 'Invalid embedded glTF URI')
        return head[5:-7], base64.b64decode(encoded, validate=True)
    parts = urllib.parse.urlsplit(uri)
    require(not (parts.scheme or parts.netloc or parts.query or parts.fragment), f'Non-local glTF URI: {uri[:180]}')
    path = inputs.reference(inputs.path.parent, urllib.parse.unquote(parts.path, errors='strict'), suffixes)
    return path.suffix.lower(), path.read_bytes()


def mime_type(data):
    if data.startswith(b'\x89PNG\r\n\x1a\n'):
        return 'image/png'
    if data.startswith(b'\xff\xd8\xff'):
        return 'image/jpeg'
    if data[:4] == b'RIFF' and data[8:12] == b'WEBP':
        return 'image/webp'
    if data.startswith(b'\xabKTX 20\xbb\r\n\x1a\n'):
        return 'image/ktx2'
    raise ValueError('Expected PNG, JPEG, WebP or KTX2 glTF image')


def pack_gltf(inputs, output):
    # Repack, don't re-export: this preserves animation, skinning, hierarchy,
    # transforms and extension data without converting floating-point values.
    data = json.loads(inputs.path.read_bytes())
    require(data['asset']['version'] == '2.0', 'Expected glTF 2.0')
    joined = bytearray()

    def append(blob):
        joined.extend(b'\0' * (-len(joined) % 4))
        offset = len(joined)
        require(offset + len(blob) <= MAX_BYTES, 'GLB buffer exceeds conversion limit')
        joined.extend(blob)
        return offset

    buffers = []
    for buffer in data['buffers']:
        _, blob = uri_bytes(buffer['uri'], inputs, {'.bin', '.buffer', '.buf', '.dat'})
        require(len(blob) == buffer['byteLength'], 'glTF buffer does not match declared length')
        buffers.append((append(blob), len(blob)))

    def relocate(view):
        buf, start, size = view['buffer'], view.get('byteOffset', 0), view['byteLength']
        require(all(type(i) is int and i >= 0 for i in (buf, start, size)) and buf < len(buffers)
                and start + size <= buffers[buf][1], 'Invalid glTF buffer view')
        view.update(buffer=0, byteOffset=buffers[buf][0] + start)

    views = data.setdefault('bufferViews', [])
    for view in views:
        relocate(view)
        for key in ('EXT_meshopt_compression', 'KHR_meshopt_compression'):
            if key in view.get('extensions', {}):
                relocate(view['extensions'][key])
    for image in data.get('images', []):
        if 'uri' in image:
            _, blob = uri_bytes(image.pop('uri'), inputs, IMAGES)
            image.update(mimeType=mime_type(blob), bufferView=len(views))
            views.append(dict(buffer=0, byteOffset=append(blob), byteLength=len(blob)))
    data['buffers'] = [dict(byteLength=len(joined))]
    document = json.dumps(data, ensure_ascii=True, separators=(',', ':'), allow_nan=False).encode('ascii')
    document += b' ' * (-len(document) % 4)
    joined.extend(b'\0' * (-len(joined) % 4))
    with output.open('xb') as f:
        f.write(struct.pack('<4sIII4s', b'glTF', 2, 28 + len(document) + len(joined), len(document), b'JSON'))
        f.write(document)
        f.write(struct.pack('<I4s', len(joined), b'BIN\0'))
        f.write(joined)


MAP = {'map_ka', 'map_kd', 'map_ks', 'map_ns', 'map_d', 'map_bump', 'bump', 'disp', 'decal', 'refl',
       'norm', 'map_ke', 'map_pr', 'map_pm', 'map_ps', 'map_pcr', 'map_pc', 'map_aniso', 'map_anisor'}
MTL_FIELDS = {'newmtl', 'ka', 'kd', 'ks', 'ke', 'tf', 'ns', 'ni', 'd', 'tr', 'illum', 'pr', 'pm', 'ps', 'pc', 'pcr', 'aniso', 'anisor'}


def material_map(value):
    tokens = shlex.split(value.replace('\\', '/'), comments=True)
    fixed = {'-blendu': 1, '-blendv': 1, '-boost': 1, '-mm': 2, '-texres': 1,
             '-clamp': 1, '-bm': 1, '-imfchan': 1, '-type': 1, '-colorspace': 1, '-cc': 1}
    i = 0
    while i < len(tokens) and tokens[i].startswith('-'):
        flag = tokens[i].lower()
        i += 1
        if flag in fixed:
            i += fixed[flag]
        elif flag in ('-o', '-s', '-t'):
            for _ in range(3):
                try:
                    float(tokens[i])
                except (ValueError, IndexError):
                    break
                i += 1
        else:
            raise ValueError(f'Unsupported MTL map option: {flag}')
    require(i < len(tokens), 'Missing MTL map file')
    return ' '.join(tokens[:i]), ' '.join(tokens[i:])


def stage_obj(inputs, stage):
    seq = 0

    def stage_mtl(ref):
        nonlocal seq
        source = inputs.reference(inputs.path.parent, ref, {'.mtl'})
        seq += 1
        leaf = f'material-{seq}.mtl'
        with source.open(encoding='utf-8-sig', errors='strict') as src, (stage / leaf).open('x', encoding='utf-8') as out:
            for line in src:
                fields = line.split('#', 1)[0].split(None, 1)
                if not fields:
                    continue
                directive, *tail = fields
                kind = directive.lower()
                if kind in MAP:
                    require(tail and not tail[0].strip().endswith('\\'), 'Invalid MTL map directive')
                    options, ref = material_map(tail[0])
                    tex = inputs.reference(source.parent, ref, IMAGES)
                    seq += 1
                    name = f'texture-{seq}{tex.suffix.lower()}'
                    shutil.copyfile(tex, stage / name)
                    out.write(f'{directive} {options} {name}\n')
                elif kind in MTL_FIELDS:
                    out.write(line.rstrip('\r\n') + '\n')
        return leaf

    obj = stage / 'source.obj'
    with inputs.path.open(encoding='utf-8-sig', errors='strict') as src, obj.open('x', encoding='utf-8') as out:
        for line in src:
            fields = line.split('#', 1)[0].split(None, 1)
            if not fields:
                continue
            kind = fields[0].lower()
            require(not fields[-1].strip().endswith('\\'), 'OBJ line continuation is not supported')
            if kind == 'mtllib':
                require(len(fields) == 2, 'Missing OBJ material library')
                ref = fields[1].strip().strip('"')
                # The standard allows a list; many exporters use filenames with spaces.
                try:
                    names = [stage_mtl(ref)]
                except ValueError as e:
                    names = shlex.split(fields[1].replace('\\', '/'))
                    if len(names) <= 1 or not str(e).startswith('Missing dependency:'):
                        raise e
                    names = [stage_mtl(name) for name in names]
                for name in names:
                    out.write(f'mtllib {name}\n')
            elif kind in {'v', 'vn', 'vt', 'vp', 'f', 'l', 'p', 'o', 'g', 's', 'usemtl', 'curv', 'curv2',
                          'cstype', 'deg', 'parm', 'end', 'surf', 'trim', 'hole', 'scrv', 'sp', 'con'}:
                out.write(' '.join(fields).rstrip() + '\n')
    return obj


def load_fbx(inputs, stage):
    original_loader = image_utils.load_image
    staged = stage / 'source.fbx'
    shutil.copyfile(inputs.path, staged)
    rejected = {}

    def load_image(name, dirname, *args, **kwargs):
        # The FBX addon joins RelativeFilename to the source directory before calling us.
        # Strip only THAT prefix. Never open an absolute reference or search disk for it.
        # A placeholder can still receive embedded bytes from the FBX Video record.
        try:
            prefix = str(stage) + os.sep
            relative = name[len(prefix):] if name.startswith(prefix) else name
            source = inputs.reference(inputs.path.parent, relative, IMAGES)
            leaf = f'fbx-{len(list(stage.iterdir()))}{source.suffix.lower()}'
            shutil.copyfile(source, stage / leaf)
            return bpy.data.images.load(str(stage / leaf), check_existing=False)
        except (ValueError, OSError, RuntimeError) as e:
            image = bpy.data.images.new('Embedded FBX image', width=1, height=1)
            # Keep has_data false so Blender can populate this from its Video record.
            image.source = 'FILE'
            image.filepath_raw = str(stage / 'unavailable-image')
            rejected[image] = str(e)
            return image

    image_utils.load_image = load_image
    try:
        require('FINISHED' in bpy.ops.import_scene.fbx(filepath=str(staged), use_image_search=False, use_custom_props=False), 'FBX import did not finish')
    finally:
        image_utils.load_image = original_loader
    for image, reason in rejected.items():
        require(image.packed_file is not None, reason)


def open_blend(inputs, stage, expanded):
    # Inspect before opening: following a linked .blend is not permitted, even
    # during Blender's native file read. Reject other external resource block types
    # and modifier/node trees capable of eagerly reading caches during evaluation.
    payload = expanded or inputs.path
    with payload.open('rb') as f:
        header = BlendFileHeader(f).create_block_header_struct()
        length = payload.stat().st_size
        while True:
            block = BlockHeader(f, header)
            if block.code == b'ENDB':
                break
            require(0 <= block.size <= length - f.tell(), 'Invalid .blend block size')
            require(block.code not in {b'LI', b'ID', b'CF', b'VO', b'MC', b'SO', b'VF', b'NT'},
                    f'Unsupported linked/cached .blend data: {block.code!r}')
            f.seek(block.size, 1)
    staged = stage / 'source.blend'
    if expanded:
        expanded.replace(staged)
    else:
        shutil.copyfile(inputs.path, staged)
    require('FINISHED' in bpy.ops.wm.open_mainfile(filepath=str(staged), load_ui=False, use_scripts=False), 'Blend import did not finish')
    require(not any(o.modifiers for o in bpy.data.objects), 'Blend modifiers require an isolated converter')
    for image in bpy.data.images:
        if image.source in {'FILE', 'TILED', 'SEQUENCE', 'MOVIE'} and not image.packed_file:
            require(image.source == 'FILE' and image.filepath.startswith('//'), 'Blend references an unsupported external image source')
            source = inputs.reference(inputs.path.parent, image.filepath[2:], IMAGES)
            leaf = stage / f'blend-{len(list(stage.iterdir()))}{source.suffix.lower()}'
            shutil.copyfile(source, leaf)
            image.filepath = str(leaf)
            image.reload()
            require(all(size > 0 for size in image.size) and image.has_data, f'Cannot read Blend texture: {source.name}')
            image.pack()


def export(output):
    require('FINISHED' in bpy.ops.export_scene.gltf(filepath=str(output), export_format='GLB',
            export_animations=True, export_skins=True, export_extras=False), 'GLB export did not finish')


def run(req):
    output = Path(req['output'])
    if req.get('probe'):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        # Exercise the native import and vendor exporter, not just presence of an executable.
        fixture = output.with_name('probe.obj')
        fixture.write_text('v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n', encoding='ascii')
        require('FINISHED' in bpy.ops.wm.obj_import(filepath=str(fixture)), 'OBJ import preflight failed')
        require(callable(bpy.ops.import_scene.fbx), 'FBX importer missing')
        export(output)
        return []
    inputs = Inputs(req['path'], req['root'])
    kind = req['format']
    if kind == 'gltf':
        pack_gltf(inputs, output)
    else:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        stage = output.parent / 'input'
        stage.mkdir()
        if kind == 'obj':
            require('FINISHED' in bpy.ops.wm.obj_import(filepath=str(stage_obj(inputs, stage))), 'OBJ import did not finish')
        elif kind == 'fbx':
            load_fbx(inputs, stage)
        elif kind == 'blend':
            open_blend(inputs, stage, Path(req['expanded']) if req.get('expanded') else None)
        else:
            raise ValueError('Unsupported model format')
        export(output)
    return list(inputs.files.values())


def reply(value):
    print('ATLAS_GLB ' + json.dumps(value, ensure_ascii=True), flush=True)


reply({'version': bpy.app.version_string})
for line in sys.stdin.buffer:
    try:
        reply({'inputs': run(json.loads(line))})
    except (OSError, ValueError, RuntimeError, TypeError, KeyError, IndexError, struct.error, BlendHeaderError) as error:
        reply({'error': str(error)[:1500] or type(error).__name__,
               'operational': isinstance(error, OSError) and error.errno in {13, 28, 122}})
