"""Join historical replay traces to the held-out reference, without network access."""
import argparse
from collections import Counter
import csv
import html
import json
from pathlib import Path
import re


def read(path):
    return json.loads(path.read_text(encoding='utf-8-sig'))


def category(name):
    for prefixes, kind in [
        (('Skills',), '主动技能'), (('Passive',), '被动技能'),
        (('Buf', 'BattleKeywords', 'EGOgift'), '状态与饰品'),
        (('StoryData',), '剧情'), (('BattleSpeech', 'PersonalityVoice'), '语音与气泡'),
    ]:
        if name.startswith(prefixes):
            return kind
    return '界面与其他'


def index(folder):
    data = {}
    for path in sorted(folder.rglob('*.json')):
        doc = read(path)
        for row in doc['rows']:
            key = (doc['file'].replace('\\', '/'), row['label'])
            if key in data:
                raise ValueError(f'Duplicate identity {key}')
            data[key] = row
    return data


def report(args):
    fixture = args.fixture
    plan = read(fixture/'input'/'plan.json')
    gold = read(fixture/'reference.json')
    state = fixture/'input'/'state'
    metrics = read(state/'metrics.json')
    current = index(state/'trace')
    baseline = index(args.baseline) if args.baseline else {}
    notes = read(args.notes) if args.notes else {}
    ids = {(g['file'], g['label']) for g in gold}
    if set(current) != ids or len(ids) != len(gold) or len(ids) != plan['count']:
        raise ValueError('Missing or unexpected translations')
    out = args.output
    out.mkdir(parents=True, exist_ok=True)
    stats = {}
    table = []
    e = html.escape
    records = []
    for i, g in enumerate(gold, 1):
        k = (g['file'], g['label'])
        row = current[k]
        prev = baseline.get(k, {})
        if row['kr'] != g['kr'] or prev.get('kr', g['kr']) != g['kr']:
            raise ValueError(f'Source mismatch {k}')
        kind = category(g['file'])
        usable = bool(re.search(r'[\u3400-\u9fff]', g['ref']))
        warnings = ' · '.join(row['issues']) or ('' if row['cn'].strip() else '缺少译文')
        same = g['ref'] == row['cn']
        label = ('同文' if same else '不同') if usable else '未计入'
        for group in ['合计', kind]:
            score = stats.setdefault(group, Counter())
            score['total'] += 1
            score['passed'] += int(not warnings)
            score['comparable'] += int(usable)
            score['same'] += int(same and usable)
        marker = '待复核' if warnings else '通过'
        note = notes.get(str(i), '')
        values = [str(i), kind, g['file'], g['label'], row['kr'], row['en'], row['jp'],
                  prev.get('cn',''), row['cn'], g['ref'], row['method'], marker, warnings, label,
                  json.dumps(row.get('hints',{}), ensure_ascii=False), note]
        records.append(values)
        head = f'<a id="r{i}" href="#r{i}">#{i:03d}</a>　{kind}'
        path = e(g['file']) + '<br>' + e(g['label'])
        source = e(row['kr']) + '<details><summary>英日原文与命中术语</summary>' + e(
            '\n'.join((row['en'], row['jp'], values[-2]))) + '</details>'
        check = f'<small class="warn">{e(warnings)}</small>' if warnings else '<small>结构通过</small>'
        before = f"<td>{e(prev.get('cn',''))}</td>" if baseline else ''
        table.append(f'''<tr data-type="{kind}" data-check="{marker}" data-match="{label}" data-method="{e(row['method'])}" data-note="{'已点评' if note else ''}">
<td>{head}<small>{path}</small><b>{e(row['method'])} · {label}</b></td><td>{source}</td>{before}<td>{e(row['cn'])}{check}</td><td>{e(g['ref'])}</td><td>{e(note)}</td></tr>''')

    def cell(v):
        return "'" + v if v.lstrip().startswith(('=','+','-','@')) else v
    with (out/'comparison.csv').open('w', encoding='utf-8-sig', newline='') as f:
        writer = csv.writer(f)
        writer.writerow(['序号','分类','文件','字段路径','韩文','英文','日文',args.baseline_label,
                         'Neo 0.4','零协参考','来源','结构校验','问题','措辞对照','命中术语','抽查'])
        writer.writerows([[cell(v) for v in row] for row in records])

    def fraction(a, n):
        return f'{a}/{n} · {a*100/n:.1f}%' if n else '—'
    def select(key, title, values):
        items = ''.join(f'<option>{e(v)}</option>' for v in values)
        return f'<select data-key="{key}"><option value="">{e(title)}</option>{items}</select>'
    totals = ''.join(f'''<tr><th>{k}</th><td>{s['total']}</td>
<td>{fraction(s['passed'],s['total'])}</td><td>{fraction(s['same'],s['comparable'])}</td></tr>'''
                     for k, s in stats.items())
    filters = (select('type','全部类型',list(stats)[1:]) +
               select('check','全部校验',['通过','待复核']) +
               select('match','全部措辞',['同文','不同','未计入']) +
               select('method','全部来源', sorted(set(r[10] for r in records))) +
               select('note','全部条目',['已点评']))
    previous = f'<th>{e(args.baseline_label)}</th>' if baseline else ''
    page = '''<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Neo · 历史翻译对照</title><style>
*{box-sizing:border-box}body{margin:0;background:#f7f7f6;color:#1c1c1c;font:14px/1.7 "Microsoft YaHei UI",sans-serif}main{padding:30px 3vw 60px;max-width:1900px;margin:auto}header{border-top:4px solid;padding-top:15px;font-size:12px;letter-spacing:.08em}h1{font-size:clamp(23px,3vw,40px);margin:10px 0}h2{font-size:19px}p{max-width:1150px}table{background:white;width:100%;border:1px solid #ddd;border-spacing:0;border-radius:8px;overflow-wrap:anywhere}td,th{padding:12px;text-align:left;vertical-align:top;border-bottom:1px solid #ddd;font-variant-numeric:tabular-nums}thead th{color:white;background:#171717;position:sticky;top:0;z-index:2}td{white-space:pre-wrap}td+td{border-left:1px solid #eee}a{color:inherit;scroll-margin:60px}tr:hover,tr:has(:target){background:#f4f3eb}small,summary,footer{display:block;color:#656565;font-size:12px;margin:9px 0}summary,button{cursor:pointer}.warn{color:#97250a}details{font-size:13px}nav{display:flex;gap:8px;flex-wrap:wrap;margin:15px 0}input,button,select{font:inherit;padding:7px 11px;background:white;border-radius:6px;border:1px solid #ccc}input{flex:1;min-width:240px}button{background:#191919;color:white}.scroll{overflow:auto;max-height:76vh}#full{table-layout:fixed;min-width:1200px}#full td:first-child small{font:12px/1.4 Consolas,monospace}#full td:first-child b{font-size:12px}footer{overflow-wrap:anywhere}@media print{nav{display:none}.scroll{max-height:none;overflow:visible}#full{min-width:0}td,th{font-size:9px;padding:3px}tr{break-inside:avoid}}</style>'''
    page += f'''<main><header>LCTA TOOLBOX NEO　/　0.4.0　/　DEEPSEEK V4.1 FLASH</header><h1>{e(args.title)}</h1>
<p>{plan['date']} · {plan['raw'][:8]} → {plan['ref_date']} · {plan['ref'][:8]}　/　{len(plan['selection'])} 份文件　/　{metrics['calls']} 次响应　/　{metrics['elapsed']:.1f} 秒</p>
<p>{e(args.description)}</p>
<table><thead><tr><th>内容</th><th>字段</th><th>当前结构校验通过</th><th>当前与零协逐字相同</th></tr></thead><tbody>{totals}</tbody></table>
<p>仅当参考文本包含汉字时计算逐字一致率。结构检查和文本相同都无法代替语义复核。序号可用于定位原文，点开英日原文可查看命中术语。空白点评表示没有单独标注。含游戏剧情。</p>
<h2>逐条对照　<span id="count">{len(records)} / {len(records)}</span></h2>
<nav><input placeholder="搜索技能 ID、文件或任一语种">{filters}<button>重置</button></nav>
<div class="scroll"><table id="full"><thead><tr><th>编号与位置</th><th>韩文</th>{previous}<th>Neo 0.4</th><th>零协参考</th><th>抽查点评</th></tr></thead><tbody>{''.join(table)}</tbody></table></div>
<footer>快照 {plan['raw']}　/　参考 {plan['ref']}。游戏原文归 Project Moon，中文参考归 Localize Limbus Company（零协会），按 CC BY-NC-SA 4.0 使用。本地评测，不含密钥。</footer></main>'''
    page += '''<script>
const q=document.querySelector('input'),s=[...document.querySelectorAll('select')],rows=[...document.querySelectorAll('#full tbody tr')],texts=rows.map(t=>t.textContent.toLowerCase());
function filter(){let n=0;rows.forEach((row,i)=>{row.hidden=!s.every(a=>!a.value||row.dataset[a.dataset.key]===a.value)||!texts[i].includes(q.value.trim().toLowerCase());if(!row.hidden)n++});document.getElementById('count').textContent=n+' / '+rows.length}
s.forEach(a=>a.onchange=filter);q.oninput=filter;document.querySelector('button').onclick=()=>{q.value='';s.forEach(a=>a.selectedIndex=0);filter()};
</script></html>'''
    (out/'comparison.html').write_text(page, encoding='utf-8')
    (out/'summary.json').write_text(json.dumps(dict(stats=stats, metrics=metrics, raw=plan['raw'],
        ref=plan['ref'], seed=plan['seed']), ensure_ascii=False, indent=2), encoding='utf-8')
    print('Fields', len(records), 'notes',len(notes), 'files',len(plan['selection']))


if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('fixture', type=Path)
    ap.add_argument('output', type=Path)
    ap.add_argument('--baseline',type=Path)
    ap.add_argument('--baseline-label', default='前次译文')
    ap.add_argument('--notes',type=Path)
    ap.add_argument('--title', default='历史翻译对照')
    ap.add_argument('--description', default='独立配置，冷启动翻译记忆。')
    report(ap.parse_args())
