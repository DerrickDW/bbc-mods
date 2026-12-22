# Hair & Face Swap (`hair_face_swap.dll`)

Lightweight standalone **BBC Mods** C-ABI plugin for **VODKA / LARP** (GTA VI Xbox build `1.0.2.1`) that brings **[NotHGM/save-garage](https://github.com/NotHGM/save-garage)**'s hair and face catalogs into live in-game gameplay — with **zero save-file editing** and **zero CBBE / VISF / body-morph bloat**.

## Features

- **1,342 NPC Models** (338 Story Cast + 1,004 Locals, live-filtered at runtime by `CPedModelInfo` rig gender so Lucia only receives Female `fr1` faces/hairs and Jason only receives Male `mr1` faces/hairs).
- **Curated Named Hairstyles & Beards** imported from Save Garage (`barberdata.py`, `storyhair.py`):
  - **Lucia**: 35 named Story hairstyles (*Chapter 2 Waves*, *Long Braid*, *Tourist Trap bobs*, etc.), 96 Barber hairstyles, 53 Hair Colors, plus all female NPC hair.
  - **Jason**: 5 named Story hairstyles (*Prison Buzz Cut*, *Faux Hawk*, *Story Mullet*, etc.), 130 Barber hairstyles, 62 Hair Colors, 8 Story Beards, 42 Barber Beards, 5 Beard Colors, plus all male NPC hair.
- **Dual Native UI**:
  - **Pause Menu → Mod Settings → Hair & Face Swap** — swap faces, hair, hair color, and facial hair from anywhere on the map.
  - **Safehouse Wardrobe → Hair & Face** tab (disjoint `0xBEBE_A000..=0xBEBE_A3FF` namespace) — preview swaps live with the game's 360° rotating Wardrobe camera (also works with Car Trunk Wardrobe).
- **Auto-Match Face Skin Tone**: Automatically applies a swapped NPC's native `SLOT_SKINTONE` to blend the neck seamlessly (toggleable).
- **Zero Save-File Modification**: Persists choices to `<vodka_root>\hair-face-swap.ini` and automatically re-applies across reloads, showers, and outfit changes. Removing `hair_face_swap.dll` leaves your GTA VI saves 100% stock.

## Minimal VODKA Install (Radio + Hair & Face Only)

Place only these files in your VODKA root folder (beside `vodka.exe`):
- `xinput1_4.dll` (BBC Mods loader)
- `bbc_mods.dll` (BBC Mods core + Mod Settings menu)
- `mods\custom_radio.dll` (Custom Radio & Free Spotify)
- `mods\hair_face_swap.dll` (this plugin)

No other BBC Mods DLLs are required.

## Regenerating Catalogs from Save Garage

```bash
python3 tools/import_save_garage.py --save-garage /path/to/save-garage --verify
```

## License & Attribution

Licensed under **GNU GPL-3.0-or-later**.
- Runtime streaming, atomic composer, and Wardrobe hooks adapted from **[fxceless/bbc-mods](https://github.com/fxceless/bbc-mods)** (GPL-3.0-or-later).
- NPC face/hair model catalogs and named barber/story hairstyle tables imported from **[NotHGM/save-garage](https://github.com/NotHGM/save-garage)** (GPL-3.0).
