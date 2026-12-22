#!/usr/bin/env python3
"""Import hair & face catalogs from NotHGM/save-garage + fxceless/bbc-mods into Rust tables.

Both upstream repositories are licensed under GNU GPL v3. This generator produces:
  - mods/hair-face-swap/src/generated/npc_catalog.rs
  - mods/hair-face-swap/src/generated/hair_catalog.rs

Usage:
  python3 tools/import_save_garage.py --save-garage /path/to/save-garage [--verify]
"""

from __future__ import annotations

import argparse
import pathlib
import re
import struct
import sys


def mm3_64(text: str, seed: int = 0) -> int:
    """MurmurHash3_x64_128 low 64-bit half of lower-case UTF-8 text (GTA VI archetype key64)."""
    data = text.lower().encode("utf-8")
    length = len(data)
    mask = 0xFFFFFFFFFFFFFFFF
    h1 = seed & mask
    h2 = seed & mask
    c1 = 0x87C37B91114253D5
    c2 = 0x4CF5AD432745937F

    def rotl64(x: int, r: int) -> int:
        return ((x << r) | (x >> (64 - r))) & mask

    def fmix64(k: int) -> int:
        k ^= k >> 33
        k = (k * 0xFF51AFD7ED558CCD) & mask
        k ^= k >> 33
        k = (k * 0xC4CEB9FE1A85EC53) & mask
        k ^= k >> 33
        return k

    nblocks = length // 16
    for i in range(nblocks):
        k1, k2 = struct.unpack_from("<QQ", data, i * 16)
        k1 = (k1 * c1) & mask
        k1 = rotl64(k1, 31)
        k1 = (k1 * c2) & mask
        h1 ^= k1
        h1 = rotl64(h1, 27)
        h1 = (h1 + h2) & mask
        h1 = (h1 * 5 + 0x52DCE729) & mask

        k2 = (k2 * c2) & mask
        k2 = rotl64(k2, 33)
        k2 = (k2 * c1) & mask
        h2 ^= k2
        h2 = rotl64(h2, 31)
        h2 = (h2 + h1) & mask
        h2 = (h2 * 5 + 0x38495AB5) & mask

    tail = data[nblocks * 16 :]
    k1 = 0
    k2 = 0
    for idx in range(len(tail) - 1, -1, -1):
        if idx >= 8:
            k2 = (k2 << 8) | tail[idx]
        else:
            k1 = (k1 << 8) | tail[idx]
    if len(tail) > 8:
        k2 = (k2 * c2) & mask
        k2 = rotl64(k2, 33)
        k2 = (k2 * c1) & mask
        h2 ^= k2
    if len(tail) > 0:
        k1 = (k1 * c1) & mask
        k1 = rotl64(k1, 31)
        k1 = (k1 * c2) & mask
        h1 ^= k1

    h1 ^= length
    h2 ^= length
    h1 = (h1 + h2) & mask
    h2 = (h2 + h1) & mask
    h1 = fmix64(h1)
    h2 = fmix64(h2)
    h1 = (h1 + h2) & mask
    h2 = (h2 + h1) & mask
    return h1


def rust_escape(s: str) -> str:
    return (
        s.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", " ")
        .replace("\r", "")
        .strip()
    )


def parse_bbc_char_catalog(path: pathlib.Path) -> list[tuple[str, str, int, bool]]:
    """Parse existing curated entries from bbc-mods char_catalog.rs."""
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(
        r'CharCatalogEntry\s*\{\s*model_name:\s*"([^"]+)",\s*label:\s*"([^"]+)",\s*key64:\s*0x([0-9a-fA-F_]+),\s*is_story:\s*(true|false)\s*\}'
    )
    entries = []
    for m in pattern.finditer(text):
        model = m.group(1)
        label = m.group(2)
        key64 = int(m.group(3).replace("_", ""), 16)
        is_story = m.group(4) == "true"
        computed = mm3_64(model)
        if computed != key64:
            raise ValueError(
                f"mm3_64 mismatch for {model}: expected {key64:#018x}, computed {computed:#018x}"
            )
        entries.append((model, label, key64, is_story))
    return entries


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--save-garage",
        type=pathlib.Path,
        required=True,
        help="Path to local NotHGM/save-garage checkout",
    )
    ap.add_argument(
        "--repo-root",
        type=pathlib.Path,
        default=pathlib.Path(__file__).resolve().parent.parent,
        help="Path to bbc-mods repo root",
    )
    ap.add_argument(
        "--verify",
        action="store_true",
        help="Run strict integrity checks without skipping hash validation",
    )
    args = ap.parse_args()

    # Self-verify mm3_64 against canonical GTA VI model keys
    known = {
        "cs_mandy": 0x95460BFDB3907738,
        "cs_vicki": 0x63073D1EE4A0783A,
        "cs_cal": 0x78B26FDE46360CD8,
        "player_story000_00": 0x6B13B6B43F959856,
        "player_story000_01": 0xFBF1DAE41545B75D,
    }
    for name, expected in known.items():
        got = mm3_64(name)
        if got != expected:
            raise SystemExit(
                f"FATAL: mm3_64({name}) = {got:#018x}, expected {expected:#018x}"
            )

    engine_dir = args.save_garage / "engine"
    if not engine_dir.is_dir():
        raise SystemExit(f"FATAL: {engine_dir} not found")
    sys.path.insert(0, str(engine_dir))

    import barberdata  # type: ignore
    import charlooksnpc  # type: ignore
    import storyhair  # type: ignore

    bbc_cat_path = args.repo_root / "mods/vi-body/crates/vi-body/src/char_catalog.rs"
    bbc_entries = parse_bbc_char_catalog(bbc_cat_path)

    # Merge NPC catalog: keep bbc-mods curated story cast order first, then append all
    # Save Garage cast models, then bbc-mods locals, then Save Garage locals (deduped by key64).
    seen_keys: set[int] = set()
    cast_entries: list[tuple[str, str, int, bool, int]] = []
    local_entries: list[tuple[str, str, int, bool, int]] = []
    # gender_hint: 0 = unknown/runtime-checked, 1 = female (lucia), 2 = male (jason)

    # Index Save Garage gender hints and cleaner names by model_name
    sg_gender: dict[str, int] = {}
    sg_by_model: dict[str, tuple[str, str, bool, int]] = {}
    for row in charlooksnpc.LOOKS:
        _id, model, who, kind, name = row[0], row[1], row[2], row[3], row[4]
        gh = 1 if who == "lucia" else (2 if who == "jason" else 0)
        sg_gender.setdefault(model, gh)
        if model not in sg_by_model:
            sg_by_model[model] = (model, name, kind == "cast", gh)

    # 1. Curated BBC story entries first
    for model, label, key64, is_story in bbc_entries:
        if not is_story:
            continue
        if key64 in seen_keys:
            continue
        seen_keys.add(key64)
        cast_entries.append((model, label, key64, True, sg_gender.get(model, 0)))

    # 2. Remaining Save Garage cast entries
    for model, name, is_cast, gh in sg_by_model.values():
        if not is_cast:
            continue
        key64 = mm3_64(model)
        if key64 in seen_keys:
            continue
        seen_keys.add(key64)
        cast_entries.append((model, name, key64, True, gh))

    # 3. Curated BBC local entries
    for model, label, key64, is_story in bbc_entries:
        if is_story:
            continue
        if key64 in seen_keys:
            continue
        seen_keys.add(key64)
        local_entries.append((model, label, key64, False, sg_gender.get(model, 0)))

    # 4. Remaining Save Garage local/people entries (sorted by label for clean alphabetical groups)
    sg_locals = []
    for model, name, is_cast, gh in sg_by_model.values():
        if is_cast:
            continue
        key64 = mm3_64(model)
        if key64 in seen_keys:
            continue
        seen_keys.add(key64)
        sg_locals.append((model, name, key64, False, gh))
    sg_locals.sort(key=lambda e: (e[1].lower(), e[0]))
    local_entries.extend(sg_locals)

    all_npcs = cast_entries + local_entries

    # Deduplicate hair/color/beard tables while preserving order
    def dedup_hex_pairs(pairs: list[tuple[str, str]]) -> list[tuple[int, str]]:
        seen: set[int] = set()
        out: list[tuple[int, str]] = []
        for hx, label in pairs:
            val = int(hx, 16)
            if val == 0 or val in seen:
                continue
            seen.add(val)
            out.append((val, label))
        return out

    lucia_story_hair = dedup_hex_pairs([(r[0], r[1]) for r in storyhair.STYLES])
    jason_story_hair = dedup_hex_pairs([(r[0], r[1]) for r in storyhair.JASON_STYLES])
    lucia_barber_hair = dedup_hex_pairs(list(barberdata.STYLES["lucia"]))
    jason_barber_hair = dedup_hex_pairs(list(barberdata.STYLES["jason"]))

    lucia_colors_raw = [(f"{storyhair.STORY_COLOUR:08x}", "Story Dark Brown")] + list(
        barberdata.COLOURS["lucia"]
    )
    lucia_hair_colors = dedup_hex_pairs(lucia_colors_raw)
    jason_hair_colors = dedup_hex_pairs(list(barberdata.COLOURS["jason"]))

    jason_story_beards = dedup_hex_pairs([(r[0], r[1]) for r in storyhair.BEARDS])
    jason_barber_beards = dedup_hex_pairs(list(barberdata.BEARDS))
    jason_beard_colors = dedup_hex_pairs(list(barberdata.BEARD_COLOURS))

    out_dir = args.repo_root / "mods/hair-face-swap/src/generated"
    out_dir.mkdir(parents=True, exist_ok=True)

    # Emit npc_catalog.rs
    npc_lines = [
        "// Generated by tools/import_save_garage.py — do not edit by hand.",
        "// Sources (both GNU GPL v3): NotHGM/save-garage (engine/charlooksnpc.py)",
        "// and fxceless/bbc-mods (mods/vi-body/crates/vi-body/src/char_catalog.rs).",
        "",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]",
        "pub struct NpcCatalogEntry {",
        "    pub model_name: &'static str,",
        "    pub label: &'static str,",
        "    pub key64: u64,",
        "    pub is_cast: bool,",
        "    /// Hint from Save Garage: 0 = infer at runtime, 1 = female (Lucia), 2 = male (Jason).",
        "    pub gender_hint: u8,",
        "}",
        "",
        "pub const NPC_CATALOG: &[NpcCatalogEntry] = &[",
    ]
    for model, label, key64, is_cast, gh in all_npcs:
        npc_lines.append(
            f'    NpcCatalogEntry {{ model_name: "{rust_escape(model)}", label: "{rust_escape(label)}", key64: {key64:#018x}, is_cast: {"true" if is_cast else "false"}, gender_hint: {gh} }},'
        )
    npc_lines.append("];")
    npc_lines.append("")
    (out_dir / "npc_catalog.rs").write_text("\n".join(npc_lines), encoding="utf-8")

    # Emit hair_catalog.rs
    def emit_named_items(const_name: str, items: list[tuple[int, str]]) -> list[str]:
        lines = [f"pub const {const_name}: &[NamedItem] = &["]
        for h, lbl in items:
            lines.append(
                f'    NamedItem {{ item: {h:#010x}, label: "{rust_escape(lbl)}" }},'
            )
        lines.append("];")
        lines.append("")
        return lines

    hair_lines = [
        "// Generated by tools/import_save_garage.py — do not edit by hand.",
        "// Source (GNU GPL v3): NotHGM/save-garage (engine/barberdata.py, engine/storyhair.py).",
        "",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]",
        "pub struct NamedItem {",
        "    pub item: u32,",
        "    pub label: &'static str,",
        "}",
        "",
    ]
    hair_lines += emit_named_items("LUCIA_STORY_HAIRSTYLES", lucia_story_hair)
    hair_lines += emit_named_items("JASON_STORY_HAIRSTYLES", jason_story_hair)
    hair_lines += emit_named_items("LUCIA_BARBER_HAIRSTYLES", lucia_barber_hair)
    hair_lines += emit_named_items("JASON_BARBER_HAIRSTYLES", jason_barber_hair)
    hair_lines += emit_named_items("LUCIA_HAIR_COLORS", lucia_hair_colors)
    hair_lines += emit_named_items("JASON_HAIR_COLORS", jason_hair_colors)
    hair_lines += emit_named_items("JASON_STORY_BEARDS", jason_story_beards)
    hair_lines += emit_named_items("JASON_BARBER_BEARDS", jason_barber_beards)
    hair_lines += emit_named_items("JASON_BEARD_COLORS", jason_beard_colors)
    (out_dir / "hair_catalog.rs").write_text("\n".join(hair_lines), encoding="utf-8")

    print(
        f"Generated catalogs successfully:\n"
        f"  NPC models: {len(all_npcs)} total ({len(cast_entries)} cast, {len(local_entries)} locals)\n"
        f"  Lucia hair: {len(lucia_story_hair)} story, {len(lucia_barber_hair)} barber, {len(lucia_hair_colors)} colors\n"
        f"  Jason hair: {len(jason_story_hair)} story, {len(jason_barber_hair)} barber, {len(jason_hair_colors)} colors\n"
        f"  Jason beards: {len(jason_story_beards)} story, {len(jason_barber_beards)} barber, {len(jason_beard_colors)} colors"
    )
    if args.verify:
        assert len(all_npcs) >= 1300, f"Expected >= 1300 NPCs, got {len(all_npcs)}"
        assert len({e[2] for e in all_npcs}) == len(all_npcs), "Duplicate key64 found"
        assert len(lucia_story_hair) >= 30
        assert len(lucia_barber_hair) >= 90
        assert len(jason_barber_hair) >= 120
        print("Verification passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
