"""Online backup and independent verification for an additive model-GLB backfill.

Usage: python scripts/model_glb_inventory.py before|pilot|after DATA_DIR PROGRESS_DIR
Writes only to PROGRESS_DIR. Run 'before' once and retain the verified backup.
"""
import argparse
import contextlib
import hashlib
import json
import shutil
import sqlite3
import time
from collections import Counter, defaultdict
from pathlib import Path

from model_glb_verify import inspect_glb, require


FORMATS = ('blend', 'fbx', 'gltf', 'obj')
CATALOG_TABLES = ('assets', 'asset_files', 'scan_refs', 'relations', 'collection_members',
                  'asset_licenses', 'collection_licenses', 'license_sources', 'asset_tags')


def readonly(path):
    return sqlite3.connect(path.resolve(strict=True).as_uri()+'?mode=ro', uri=True, timeout=30)


def write(path, value):
    temp = path.with_suffix('.tmp')
    temp.write_text(json.dumps(value, ensure_ascii=False, indent=2)+'\n', encoding='utf-8')
    temp.replace(path)


def hashed(items):
    digest = hashlib.sha256()
    count = 0
    for item in items:
        digest.update((json.dumps(item, ensure_ascii=True, separators=(',',':'))+'\n').encode('ascii'))
        count += 1
    return {'rows':count,'sha256':digest.hexdigest()}


def file_sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()


def check(db):
    require(db.execute('PRAGMA integrity_check').fetchall()==[('ok',)], 'SQLite integrity_check failed')
    require(db.execute('PRAGMA foreign_key_check').fetchone() is None, 'Foreign key check failed')


def inventory(db):
    separate = 'name NOT IN (\'model_glb_derivatives\',\'model_glb_queue\')'
    schema = hashed(db.execute(f"SELECT type,name,tbl_name,sql FROM sqlite_master WHERE {separate} ORDER BY name"))
    view = 'active_assets' if db.execute("SELECT 1 FROM sqlite_master WHERE name='active_assets'").fetchone() else 'assets'
    counts = dict(db.execute(f"SELECT format,count(*) FROM {view} WHERE kind='model' AND format IN ('glb','gltf','obj','fbx','blend') GROUP BY format"))
    tables = {}
    for table in CATALOG_TABLES:
        if db.execute('SELECT 1 FROM sqlite_master WHERE name=?',(table,)).fetchone():
            # Include path, authoring metadata, membership, attribution, registration and checksums.
            width = len(db.execute(f'SELECT * FROM {table} LIMIT 0').description)
            cols = ','.join(map(str,range(1,width+1)))
            tables[table] = hashed(db.execute(f'SELECT * FROM {table} ORDER BY {cols}'))
    paths = {Path(p) for (p,) in db.execute(f"SELECT path FROM {view} WHERE kind='model' AND format IN ('glb','gltf','obj','fbx','blend')")}
    for root, relative, single in db.execute(f"SELECT r.path,f.relative_path,r.single_file FROM asset_files f JOIN index_sources r ON f.root_id=r.id JOIN {view} a ON a.id=f.asset_id WHERE a.kind='model' AND a.format IN ('glb','gltf','obj','fbx','blend') AND f.missing=0"):
        base = Path(root)
        paths.add((base.parent if single else base) / relative)
    files = {}
    missing = []
    for path in sorted(paths, key=str):
        if path.is_file():
            files[str(path)] = [path.stat().st_size, file_sha(path)]
        else:
            missing.append(str(path))
    return {'schema':schema,'user_version':db.execute('PRAGMA user_version').fetchone()[0], 'counts':counts,
            'tables':tables,'source_files':files,'missing_source_files':missing}


def samples(db, data, progress):
    plan = json.loads((progress/'plan.json').read_text(encoding='utf-8'))
    candidate = {entry['id']:entry for entry in plan['candidates']}
    pilot = progress/'pilot.json'
    chosen = set(json.loads(pilot.read_text(encoding='utf-8'))['ids']) if pilot.is_file() else set()
    rows = db.execute('SELECT d.asset_id,a.format,d.state,d.file_key,d.size_bytes,d.error FROM model_glb_derivatives d JOIN assets a ON a.id=d.asset_id ORDER BY d.asset_id').fetchall()
    by_format = defaultdict(list)
    errors = []
    counts = {fmt:Counter(total=sum(c['format']==fmt for c in candidate.values())) for fmt in FORMATS}
    for aid, fmt, state, key, size, error in rows:
        if aid not in candidate:
            continue
        counts[fmt][state] += 1
        if state=='failed':
            errors.append({'id':aid,'format':fmt,'name':candidate[aid]['name'],'error':error})
        if state=='ready':
            require(key and '/' not in key and '\\' not in key and key.startswith(f'{aid}-'), (aid,key))
            path = data/'model-glb'/key
            require(path.is_file() and path.stat().st_size==size,(aid,path,size))
            with path.open('rb') as f:
                h = f.read(12)
                require(h[:8]==b'glTF\x02\0\0\0' and int.from_bytes(h[8:],'little')==size, (aid,'GLB header'))
            by_format[fmt].append((aid,path))
    result = []
    for fmt, values in by_format.items():
        idx = {0, len(values)//4, len(values)//2, 3*len(values)//4,len(values)-1}
        for i,(aid,path) in enumerate(values):
            if i not in idx and aid not in chosen:
                continue
            payload = path.read_bytes()
            doc = inspect_glb(payload)
            result.append({'id':aid,'format':fmt,'path':str(path),'sha256':hashlib.sha256(payload).hexdigest(),
                           'size':len(payload),'meshes':len(doc['meshes']),'embedded_images':len(doc.get('images',[])),
                           'animations':len(doc.get('animations',[]))})
    for fmt, count in counts.items():
        count['not_recorded'] = count['total'] - sum(count[s] for s in ('ready','failed','pending','running'))
    return dict(counts=counts, samples=result, errors=errors)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('stage', choices=('before','pilot','after'))
    p.add_argument('data',type=Path)
    p.add_argument('progress',type=Path)
    args = p.parse_args()
    data = args.data.resolve(strict=True)
    progress = args.progress.resolve()
    require(not progress.is_relative_to(data),'Keep progress outside catalog')
    progress.mkdir(parents=True,exist_ok=True)
    backup = progress/'catalog-before.sqlite3'
    if args.stage=='before':
        require(not backup.exists(), 'Backup already exists; do not overwrite')
        free = shutil.disk_usage(data).free
        require(free >= 8 * 1024**3, 'Less than 8 GiB free; estimate output capacity before proceeding')
        with contextlib.closing(readonly(data/'catalog.sqlite3')) as src, contextlib.closing(sqlite3.connect(backup)) as dst:
            src.backup(dst,pages=512,sleep=.1)
            check(dst)
            before = inventory(dst)
        before.update(time=int(time.time()), free_bytes=free, backup_sha256=file_sha(backup), backup_size=backup.stat().st_size)
        write(progress/'inventory-before.json',before)
        print(json.dumps({k:v for k,v in before.items() if k != 'source_files'},indent=2))
    elif args.stage == 'pilot':
        with contextlib.closing(readonly(data/'catalog.sqlite3')) as db:
            db.execute('BEGIN')
            result = samples(db, data, progress)
        verified = {sample['format'] for sample in result['samples']}
        verdict = json.loads((progress/'pilot.json').read_text(encoding='utf-8'))
        require(set(verdict['formats']).issubset(verified), ('No verified sample for expected format', verdict, verified))
        write(progress/'pilot-validation.json', result)
        print(json.dumps(result, indent=2))
    else:
        before = json.loads((progress/'inventory-before.json').read_text(encoding='utf-8'))
        require(file_sha(backup)==before['backup_sha256'],'Backup file changed')
        with contextlib.closing(readonly(data/'catalog.sqlite3')) as db:
            db.execute('BEGIN')
            check(db)
            actual = inventory(db)
            result = samples(db,data,progress)
        keys = ('schema','user_version','counts','tables','source_files','missing_source_files')
        result.update(equal={k:before[k]==actual[k] for k in keys},time=int(time.time()))
        write(progress/'validation.json',result)
        print(json.dumps({k:v for k,v in result.items() if k != 'errors'},indent=2))
        require(all(result['equal'].values()), 'Catalog or source comparison differs; inspect validation.json')


if __name__ == '__main__':
    main()
