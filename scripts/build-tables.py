#!/usr/bin/env python3
"""Regenerates data/items.json, data/pals.json and data/work_suitability.json.

Maintainer tooling, run once per game update, like build-passives.py. The
source is a palworld-save-pal checkout's data/json directory:

    git clone --depth 1 --filter=blob:none --sparse \
        https://github.com/oMaN-Rod/palworld-save-pal.git psp
    (cd psp && git sparse-checkout set data/json)
    python scripts/build-tables.py psp/data/json [pst/resources/game_data [gametext]]

Run it after build-passives.py and build-skills.py: with the optional second
argument it also adds what deafdudecomputers/PalworldSaveTools (MIT) knows
and palworld-save-pal does not yet, to all four tables. PST tracks game
patches faster but has no Korean, so those entries carry an English name
only until palworld-save-pal catches up and a re-run replaces them.

The optional third argument fills Korean names still missing after that from
the game's own text tables, read out of the local install (nothing is
fetched). Extract them first with repak (github.com/trumank/repak):

    repak unpack -o gametext -i Pal/Content/L10N/ko/Pal/DataTable/Text \
        ".../Palworld/Pal/Content/Paks/Pal-Windows.pak"

Only the fields the editor reads are kept, plus the Korean/English names and
the Korean description from l10n/.
"""
import io
import json
import os
import glob
import re
import struct
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ITEM_FIELDS = ("group", "type_a", "type_b", "rank", "max_stack_count", "weight", "price", "sort_id", "icon")
PAL_FIELDS = ("is_pal", "tribe", "pal_deck_index", "size", "rarity", "element_types", "genus_category",
              "icon", "is_tower_boss", "is_raid_boss")


def load(*parts):
    # Explicit utf-8: Python on a Korean Windows defaults to cp949.
    with io.open(os.path.join(*parts), encoding="utf-8") as f:
        return json.load(f)


def save(name, data):
    with io.open(os.path.join(ROOT, "data", name), "w", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    print("%-24s %5d entries" % (name, len(data)))


def merge(src, table, fields):
    base, ko, en = load(src, table), load(src, "l10n", "ko", table), load(src, "l10n", "en", table)
    out = {}
    for key, v in base.items():
        # Falsy values are left out (the reader defaults them), keeping the
        # embedded tables small.
        e = {f: v[f] for f in fields if v.get(f)}
        k, n = ko.get(key, {}), en.get(key, {})
        if k.get("localized_name"):
            e["name_ko"] = k["localized_name"]
        if n.get("localized_name"):
            e["name_en"] = n["localized_name"]
        if k.get("description"):
            e["desc_ko"] = k["description"]
        out[key] = e
    return out, base


def bare(enum):
    """'EPalItemTypeB::WeaponMelee' -> 'WeaponMelee'."""
    return enum.split("::")[-1]


def icon(path):
    """'/icons/items/T_itemicon_Foo.webp' -> 't_itemicon_foo', our naming."""
    return os.path.splitext(os.path.basename(path or ""))[0].lower()


def named(e):
    # An entry whose display name is just its id (or a placeholder) is
    # internal, unused or unreleased: not something to offer in the editor.
    # ponytail: heuristic; tighten if a real entry turns out to lack a name.
    return (e.get("name") and e["name"] not in (e["asset"], "-", "en Text")
            and not re.search(r"debug|test|dummy", e["asset"], re.I))


def add_pst(src, tables, upstream_passives):
    """Adds entries PST has and the tables lack (case-insensitively)."""
    items, pals, passives, skills, work = tables
    chars = load(src, "characters.json")
    its = load(src, "items.json")["items"]
    sk = load(src, "skills.json")
    have = lambda t: {k.lower() for k in t}
    added = {"items": 0, "pals": 0, "passives": 0, "skills": 0}

    known = have(pals)
    for p in chars["pals"]:
        a, st = p["asset"], p.get("stats", {})
        # Released pals have a Paldeck index; gym leaders' companions have
        # none but are real. Index -1 elsewhere marks unreleased placeholders.
        if a.lower() in known or a.upper().startswith(("BOSS_", "PREDATOR_")):
            continue
        if st.get("zukan_index", -1) <= 0 and not a.upper().startswith("GYM_"):
            continue
        pals[a] = {k: v for k, v in {
            "name_en": p["name"], "icon": icon(p.get("icon")), "is_pal": True,
            "pal_deck_index": st.get("zukan_index"), "element_types": list(p.get("elements", {})),
            "size": bare(st.get("size", "")), "rarity": st.get("rarity"),
        }.items() if v}
        w = {j: r for j, r in (p.get("work_suitabilities") or {}).items() if r}
        if w:
            work[a] = w
        added["pals"] += 1

    known = have(items)
    by_id = {k.lower(): v for k, v in items.items()}
    for i in its:
        old = by_id.get(i["asset"].lower())
        # palworld-save-pal leaves armour durability out; PST has it.
        if old is not None and old.get("dynamic") and not old.get("durability") and i.get("durability"):
            old["durability"] = i["durability"]
        if i["asset"].lower() in known or not named(i):
            continue
        tb = bare(i.get("type_b", ""))
        dyn = ("weapon" if tb.startswith("Weapon") else "egg" if tb == "MaterialPalEgg"
               else "armor" if i.get("max_stack") == 1 and bare(i.get("type_a", "")) == "Armor" else None)
        items[i["asset"]] = {k: v for k, v in {
            "name_en": i["name"], "icon": icon(i.get("icon")), "type_a": bare(i.get("type_a", "")),
            "type_b": bare(i.get("type_b", "")), "max_stack_count": i.get("max_stack"), "rank": i.get("rank"),
            "price": i.get("price"), "weight": i.get("weight"), "sort_id": i.get("sort_id"),
            "dynamic": dyn, "durability": i.get("durability") if dyn else None,
        }.items() if v}
        added["items"] += 1

    known = have(skills)
    for s in sk["skills"]:
        if s["asset"].lower() in known or not named(s):
            continue
        skills[s["asset"]] = {k: v for k, v in {
            "name_en": s["name"], "element": s.get("element"), "power": s.get("power"),
            "unique": s["asset"].startswith("Unique_"),
        }.items() if v}
        added["skills"] += 1

    known = have(passives)
    for s in sk["passives"]:
        # Upstream has it but build-passives.py left it out as gear-only.
        if s["asset"].lower() in known or s["asset"].lower() in upstream_passives or not named(s):
            continue
        passives[s["asset"]] = {"name_en": s["name"], "rank": s.get("rank", 0)}
        added["passives"] += 1
    print("from PST: %s" % added)


def game_text(src):
    """{row key: Korean} from the DT_*NameText_Common.uexp under src.

    Each row's value is an FText of history Base, serialised as three
    FStrings: namespace (the table name), key ("<PREFIX>_<id>_TextData"),
    source string. So scan for the namespace and read the two after it.
    ponytail: a byte scan, not a uasset parser; enough for these tables.
    """
    def fstr(b, p):
        n = struct.unpack_from("<i", b, p)[0]
        p += 4
        if n >= 0:
            return b[p:p + n - 1].decode("latin-1"), p + n
        return b[p:p - 2 * n - 2].decode("utf-16-le"), p - 2 * n

    out = {}
    for path in glob.glob(os.path.join(src, "**", "DT_*NameText_Common.uexp"), recursive=True):
        b = open(path, "rb").read()
        ns = os.path.basename(path).split(".")[0].encode()
        for m in re.finditer(re.escape(struct.pack("<i", len(ns) + 1) + ns + b"\0"), b):
            _, p = fstr(b, m.start())
            key, p = fstr(b, p)
            text, _ = fstr(b, p)
            if text and text != "ko_Text":  # placeholder rows: unreleased
                out[key[:-len("_TextData")] if key.endswith("_TextData") else key] = text
    # "<characterName id=|Mothman|/>의 날개": the game splices in a pal name.
    sub = lambda m: out.get("PAL_NAME_" + m.group(1), m.group(1))
    return {k: re.sub(r"<characterName id=\|(\w+)\|/>", sub, v) for k, v in out.items()}


def fill_ko(text, items, pals, passives, skills):
    """The installed game's Korean wins: upstream lags patches (it still had
    "공격의 펜던트" for all three tiers where the game now says +1/+2)."""
    n = 0

    def fill(table, keys):
        nonlocal n
        for k, e in table.items():
            ko = next((text[x] for x in keys(k) if x in text), None)
            if ko and ko != e.get("name_ko"):
                e["name_ko"] = ko
                n += 1

    fill(passives, lambda k: ["PASSIVE_" + k])
    fill(skills, lambda k: ["ACTION_SKILL_" + k, "PARTNERSKILL_" + k.removesuffix("_PartnerSkill")])
    fill(items, lambda k: ["ITEM_NAME_" + k])
    # Variants (ChickenPal_Gold, GYM_Horus_Otomo, ..._Quest_X) are named after
    # the base species or the base gym pair: drop trailing parts until one hits.
    fill(pals, lambda k: ["PAL_NAME_" + k])
    for k, e in pals.items():
        ps = text.get("PARTNERSKILL_" + k) or text.get("PARTNERSKILL_" + k.removeprefix("BOSS_"))
        if ps:
            e["partner_ko"] = ps
    named = {k.lower(): e["name_ko"] for k, e in pals.items() if e.get("name_ko")}
    for k, e in pals.items():
        if e.get("name_ko"):
            continue
        parts = k.split("_")
        for i in range(len(parts), 0, -1):
            base = "_".join(parts[:i])
            ko = text.get("PAL_NAME_" + base) or (named.get(base.lower()) if i < len(parts) else None)
            if ko:
                e["name_ko"] = ko
                n += 1
                break
    print("from game text: %d Korean names set or corrected" % n)


def techs(src):
    """Recipe unlocks for the technology editor: name, unlock level, cost."""
    base, ko, en = (load(src, "technologies.json"), load(src, "l10n", "ko", "technologies.json"),
                    load(src, "l10n", "en", "technologies.json"))
    out = {}
    for k, v in base.items():
        name = ko.get(k, {}).get("localized_name") or en.get(k, {}).get("localized_name")
        if not name:
            continue  # unnamed entries are not in the game's tree
        out[k] = {f: x for f, x in {"name_ko": name, "level_cap": v.get("level_cap"),
                                     "is_boss": v.get("is_boss_technology"), "cost": v.get("cost")}.items() if x}
    return out


def main():
    if len(sys.argv) not in (2, 3, 4):
        sys.exit(__doc__)
    src = sys.argv[1]
    items, iraw = merge(src, "items.json", ITEM_FIELDS)
    # Per-instance record shape and full durability: what a fresh weapon or
    # armour record is built from when the save has no example to copy.
    for k, v in iraw.items():
        d = v.get("dynamic") or {}
        if k in items and d.get("type"):
            items[k]["dynamic"] = d["type"]
            if d.get("durability"):
                items[k]["durability"] = d["durability"]
    pals, raw = merge(src, "pals.json", PAL_FIELDS)
    work = {k: {j: r for j, r in v.get("work_suitability", {}).items() if r}
            for k, v in raw.items()}
    work = {k: v for k, v in work.items() if v}
    passives, skills = load(ROOT, "data", "passives.json"), load(ROOT, "data", "skills.json")
    if len(sys.argv) >= 3:
        upstream = {k.lower() for k in load(src, "passive_skills.json")}
        add_pst(sys.argv[2], (items, pals, passives, skills, work), upstream)
    if len(sys.argv) == 4:
        fill_ko(game_text(sys.argv[3]), items, pals, passives, skills)
    save("items.json", items)
    save("pals.json", pals)
    save("technologies.json", techs(src))
    save("work_suitability.json", work)
    save("passives.json", passives)
    save("skills.json", skills)


if __name__ == "__main__":
    main()
