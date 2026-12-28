"""Prepare reproducible, isolated historical fixtures. Developer tool only.
Usage: python tools/history.py ARCHIVE NEW_DIRECTORY [--seed N | --fixed]
The online Rust test takes NEW_DIRECTORY/input. Gold stays outside that tree.
"""
from pathlib import Path, PurePosixPath
from concurrent.futures import ThreadPoolExecutor
from collections import Counter
import argparse
import io
import json
import random
import re
import subprocess
import zipfile

FIELDS = set(re.findall(r'"(\w+)"', (Path(__file__).resolve().parents[1] /
    'crates/translation/src/lib.rs').read_text(encoding='utf-8').split(
        'fn field(')[1].split('fn esc(')[0]))


def git(*args):
    return subprocess.check_output(['git', '-C', str(repo), *args])


def snapshot(commit, folders):
    with zipfile.ZipFile(io.BytesIO(git('archive', '--format=zip', commit, *folders))) as data:
        return {n: data.read(n) for n in data.namelist() if n.lower().endswith('.json')}


def extract(data):
    out = {}
    if not data:
        return out

    def walk(x, k):
        if isinstance(x, dict):
            for name, val in x.items():
                walk(val, k+'/'+name.replace('~', '~0').replace('/', '~1'))
        elif isinstance(x, list):
            seen = Counter()
            for i, val in enumerate(x):
                key = next(('='+json.dumps(val[f], ensure_ascii=False, separators=(',', ':'))
                            for f in ['id','level','key','coinIndex']
                            if isinstance(val, dict) and f in val), str(i))
                walk(val, k+'/'+key+(f'#{seen[key]}' if seen[key] else ''))
                seen[key] += 1
        elif isinstance(x, str) and x.strip() and next(
                (f for f in reversed(k.split('/')) if not f.isdigit()), '') in FIELDS:
            out[k] = x
    walk(json.loads(data.decode('utf-8-sig')), '')
    return out


def source_path(locale, path):
    p = PurePosixPath(path)
    if p.is_absolute() or '..' in p.parts or ':' in path or '\\' in path:
        raise ValueError(path)
    return str(p.with_name(locale+'_'+p.name))


def evaluate(raw, ref):
    changed = [n[3:] for n in git('diff','--no-renames','--diff-filter=AM',
               '--name-only',raw+'^',raw,'--','KR').decode().splitlines() if n.endswith('.json')]
    if not any(n.startswith("Skills") for n in changed):
        return None
    before = snapshot(raw+'^', ['KR'])
    now = snapshot(raw, ['KR','LLC_zh-CN'])
    after = snapshot(ref, ['KR','LLC_zh-CN'])
    rows = []
    selection = {}
    rejected = Counter()
    for f in changed:
        k, c = 'KR/'+f, 'LLC_zh-CN/'+f
        previous, current, known = extract(before.get(k)), extract(now.get(k)), extract(now.get(c))
        later, answer = extract(after.get(k)), extract(after.get(c))
        for key, text in current.items():
            if key in previous or key in known:
                continue
            if later.get(key) != text:
                rejected['changed'] += 1
            elif key not in answer:
                rejected['unavailable'] += 1
            else:
                rows.append(dict(file=f,label=key,kr=text,ref=answer[key]))
                selection.setdefault(source_path('KR', f), []).append(key)
    return selection, rows, rejected


def restore(raw, root):
    src = snapshot(raw, ['KR','JP','EN','LLC_zh-CN'])
    game = root / 'game'
    data = game / 'LimbusCompany_Data'
    lang = data / 'lang'
    lang.mkdir(parents=True)
    (game/'LimbusCompany.exe').touch()
    (lang/'config.json').write_text('{"lang":"LLC_zh-CN"}',encoding='utf-8')

    def put(n):
        locale, path = n.split('/',1)
        labeled = source_path(locale,path)
        target = (lang/n if locale == 'LLC_zh-CN' else
                  data/'Assets/Resources_moved/Localize'/locale.lower()/labeled)
        target.parent.mkdir(parents=True,exist_ok=True)
        with target.open('xb') as dest:
            dest.write(src[n])
    with ThreadPoolExecutor(max_workers=6) as pool:
        list(pool.map(put,src))


def prepare():
    history = git('log','--first-parent','--reverse','--format=%H|%as|%s').decode().splitlines()
    candidates = [i for i,line in enumerate(history) if i and 'Auto RAW Update' in line
                  and line.startswith('e1ef31bf') == args.fixed]
    seed = args.seed if args.seed is not None else random.SystemRandom().getrandbits(32)
    random.Random(seed).shuffle(candidates)
    print('Seed', seed, 'pool', len(candidates),flush=True)
    for i in candidates:
        raw, date, _ = history[i].split('|',2)
        later = next((h for h in history[i+1:] if 'Auto GTP Update' in h
                      or 'Auto Translation Sync' in h), None)
        if not later:
            continue
        ref, ref_date, _ = later.split('|',2)
        if not all(n in git('ls-tree','--name-only',raw).decode().splitlines()
                   for n in ['KR','EN','JP','LLC_zh-CN']):
            continue
        result = evaluate(raw,ref)
        if not result:
            continue
        selection, rows, rejected = result
        active = sum(r['file'].startswith('Skills') for r in rows)
        print(date,raw[:8],ref[:8],len(rows),'active',active,flush=True)
        if not args.fixed and not (60 <= len(rows) <= 600 and active >= 30 and len(rows)-active >= 20):
            continue
        plan = dict(seed=seed,raw=raw,ref=ref,date=date,ref_date=ref_date,selection=selection,
                    count=len(rows), excluded=rejected,archive=history[-1].split('|')[0])
        output.mkdir(parents=True,exist_ok=False)
        restore(raw,output/'input')
        (output/'input'/'plan.json').write_text(json.dumps(plan,ensure_ascii=False,indent=2),encoding='utf-8')
        (output/'reference.json').write_text(json.dumps(rows,ensure_ascii=False),encoding='utf-8')
        print('READY',date,'to',ref_date,len(selection),'files',len(rows),'fields',rejected,flush=True)
        return
    raise RuntimeError("No matching historical sample")


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('repository',type=Path)
    parser.add_argument('output',type=Path)
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument('--seed',type=int)
    choice.add_argument('--fixed',action='store_true')
    args = parser.parse_args()
    repo, output = args.repository, args.output
    prepare()
