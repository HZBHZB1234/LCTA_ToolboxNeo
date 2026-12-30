"""Read-only coverage checks for a local static-data snapshot and translation samples.

No network or game writes. Extracted JSON works with the Python standard library.
Reading a UnityFS bundle directly requires UnityPy.
"""

import argparse
import json
import re
import zipfile
from collections import Counter, defaultdict
from pathlib import Path


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def load_static(path, unity_version):
    if path.is_dir():
        files = path.rglob("*.json")
        entries = ((f.stem, read(f)) for f in files if relevant(f.stem))
    else:
        import UnityPy

        if unity_version:
            UnityPy.config.FALLBACK_UNITY_VERSION = unity_version
        bundle = UnityPy.load(str(path))
        assets = (o.read() for o in bundle.objects if o.type.name == "TextAsset")
        entries = ((t.m_Name, json.loads(t.m_Script.lstrip("\ufeff")))
                   for t in assets if relevant(t.m_Name))
    result = {}
    for name, doc in entries:
        if name in result and result[name] != doc:
            raise ValueError(f"Conflicting tables named {name}")
        result[name] = doc
    if "static-data-info" not in result:
        raise ValueError("Missing static-data-info. Select one static-data snapshot.")
    return result


def relevant(name):
    return name == "static-data-info" or any(
        key in name.lower() for key in ("choice-event", "skill", "ego-gift")
    )


def load_language(path):
    def wanted(f):
        return f.suffix.lower() == ".json" and (
            f.name.startswith(("BattleSpeechBubbleDlg", "Skills_personality", "ActionEvents"))
            or f.name.lower().startswith("egogift")
            or f.parent.name == "PersonalityVoiceDlg"
        )

    result = {}

    def add(f, doc):
        name = f.name if f.parent.name != "PersonalityVoiceDlg" else "voice/" + f.name
        if name in result:
            raise ValueError(f"Multiple copies of {name}. Select one language pack.")
        result[name] = doc["dataList"]

    if path.is_dir():
        for p in path.rglob("*.json"):
            if wanted(p):
                add(p, read(p))
    else:
        with zipfile.ZipFile(path) as z:
            for entry in z.infolist():
                p = Path(entry.filename.replace("\\", "/"))
                if wanted(p):
                    if entry.file_size > 32 * 1024 * 1024:
                        raise ValueError(f"Unexpectedly large input {p.name}")
                    add(p, json.loads(z.read(entry).decode("utf-8-sig")))
    if not result:
        raise ValueError("No supported language files found")
    return result


def records(lang, prefix):
    return [row for name, rows in lang.items() if name.startswith(prefix) for row in rows]


def samples(folder, prefix):
    files = sorted(folder.rglob(prefix + "*.json"))
    if not files:
        raise ValueError(f"No {prefix} files in {folder}")
    return [row for p in files for row in read(p)["dataList"]]


def objects(value):
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from objects(child)
    elif isinstance(value, list):
        for child in value:
            yield from objects(child)


def links(value):
    return [o["nextEventID"] for o in objects(value) if o.get("nextEventID", -1) > 0]


def audit_events(tables, groups, lang, sample):
    candidates = defaultdict(list)
    for file in groups["abnormality-event"]:
        for row in tables.get(file, {}).get("list", []):
            if row not in candidates[row["id"]]:
                candidates[row["id"]].append(row)
    nodes = {i: v[0] for i, v in candidates.items() if len(v) == 1}
    base = defaultdict(list)
    for row in records(lang, "ActionEvents"):
        base[row["id"]].append(row)
    seen, skipped, differences = set(), [], []
    count = Counter()
    for row in sample:
        i = row["id"]
        count["events"] += 1
        count["options"] += len(row["options"])
        options = nodes.get(i, {}).get("actionEvent", {}).get("eachOptionList", [])
        indices = [o["index"] for o in options]
        if not options or sorted(indices) != list(range(len(row["options"]))):
            skipped.append(dict(id=i, candidates=len(candidates[i]), unchanged=row in base[i]))
            continue
        count["aligned_events"] += 1
        pending = [i]
        while pending:
            key = pending.pop()
            if key not in seen:
                seen.add(key)
                if key in nodes:
                    pending.extend(links(nodes[key]))
        for opt in options:
            count["options_with_results"] += bool(opt.get("resultList"))
            text = row["options"][opt["index"]].get("messageDesc") or ""
            text = re.sub(r"</?[a-zA-Z][^<>]*>", "", text)
            shown = re.findall(r"(\d+)\s*[/／]\s*(\d+)", text)
            for next_id in links(opt):
                p = nodes.get(next_id, {}).get("personalityEvent")
                if not p or not p.get("judgement"):
                    continue
                count["direct_checks"] += 1
                count["checks_with_modifiers"] += bool(p.get("adderInfo"))
                j = p["judgement"]
                pair = (j["inclusiveValue"], j["exclusiveValue"])
                if tuple(map(str, pair)) in shown:
                    count["matching_pairs"] += 1
                else:
                    differences.append(dict(event=i, index=opt["index"], node=next_id,
                                            values=pair, shown=shown))
    effect_counts, reward_ids, conditions = Counter(), Counter(), Counter()
    for item in objects([nodes[k] for k in seen if k in nodes]):
        if "resultEffect" in item:
            effect_counts[item["resultEffect"]] += 1
        if "resultCondition" in item:
            conditions[item["resultCondition"]] += 1
        if item.get("type") == "EGO_GIFT" and "rewardId" in item:
            reward_ids[item["rewardId"]] += 1
    gift_names = defaultdict(set)
    for name, rows in lang.items():
        if name.lower().startswith("egogift"):
            for r in rows:
                if r.get("name"):
                    gift_names[r["id"]].add(r["name"])
    names = defaultdict(set)
    hidden, found = set(), set()
    for category in ("ego-gift", "ego-gift-mirrordungeon"):
        for file in groups[category]:
            for gift in tables.get(file, {}).get("list", []):
                i = gift["id"]
                if i not in reward_ids:
                    continue
                found.add(i)
                if file.startswith("hidden-"):
                    hidden.add(i)
                    continue
                level = next((r for r in gift.get("upgradeDataList", [])
                              if r.get("upgradeLevel", 0) == 0), {})
                names[i].update(gift_names[level.get("localizeID", i)])
    return dict(counts=count, skipped=skipped, check_differences=differences,
                unresolved_links=sorted(seen - nodes.keys()), effects=len(effect_counts),
                effect_records=effect_counts.total(), conditions=len(conditions),
                gift_references=reward_ids.total(), distinct_gifts=len(reward_ids),
                named_gifts=sum(len(v) == 1 for v in names.values()),
                hidden_gifts=sorted(hidden), missing_gifts=sorted(reward_ids.keys() - found))


def audit_skills(tables, groups, lang):
    attrs = defaultdict(list)
    for name in groups["skill"]:
        for r in tables.get(name, {}).get("list", []):
            levels = sorted(r.get("skillData", []), key=lambda v: v.get("gaksungLevel", 0))
            attrs[r["id"]].append(tuple((v.get("gaksungLevel"), v["attributeType"])
                                        for v in levels if v.get("attributeType")))
    ids = {r["id"] for r in records(lang, "Skills_personality")}
    usable = {i: attrs[i][0] for i in ids if len(attrs[i]) == 1 and attrs[i][0]}
    changed = sum(len({a for _, a in levels}) > 1 for levels in usable.values())
    return dict(total=len(ids), mapped=len(usable), changing_by_level=changed,
                unresolved=sorted(ids - usable.keys()))


def audit_bubbles(lang, sample):
    def clean(text):
        return re.sub(r"</?color(?:=[^<>]*)?>", "", text, flags=re.I)

    pools = {}
    for label, prefix in (("bubble", "BattleSpeechBubbleDlg"), ("voice", "voice/")):
        pool = pools[label] = defaultdict(set)
        for r in records(lang, prefix):
            if r.get("dlg", "").strip():
                pool[r["id"]].add(clean(r["dlg"]))
    count = Counter()
    for r in sample:
        for label, pool in pools.items():
            candidates = pool.get(r["id"])
            if not candidates:
                continue
            if len(candidates) != 1:
                count["ambiguous"] += 1
            else:
                count[label] += 1
                count[label + "_same_text"] += clean(r["dlg"]) in candidates
            break
        else:
            count["missing"] += 1
    return dict(total=len(sample), **count)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--static", required=True, type=Path, help="static-data folder or UnityFS file")
    parser.add_argument("--unity-version", help="fallback version for UnityFS without a version")
    parser.add_argument("--lang", required=True, type=Path, help="one language directory or ZIP")
    parser.add_argument("--events", required=True, type=Path, help="extracted event sample")
    parser.add_argument("--bubbles", required=True, type=Path, help="extracted bubble sample")
    args = parser.parse_args()
    tables = load_static(args.static, args.unity_version)
    groups = {r["dataClass"]: r["fileList"] for r in tables["static-data-info"]["dataList"]}
    lang = load_language(args.lang)
    result = {
        "missing_tables": sorted({f for key in ("skill", "abnormality-event", "ego-gift",
                                                 "ego-gift-mirrordungeon")
                                  for f in groups[key] if relevant(f) and f not in tables}),
        "events": audit_events(tables, groups, lang, samples(args.events, "ActionEvents")),
        "skills": audit_skills(tables, groups, lang),
        "bubbles": audit_bubbles(lang, samples(args.bubbles, "BattleSpeechBubbleDlg")),
    }
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
