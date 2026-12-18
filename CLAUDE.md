# 나나치의 팰월드 세이브 에디터 (NanachiPalSaveEditor)

Palworld dedicated-server save editor. Rust + Tauri v2 + React/TS (ported from Go + Wails, 2026-12).

Sibling to `NanachiDeprotector2` — same stack, same DLL-binding approach,
same Nanachi branding. Reuse its conventions rather than inventing new ones.

## What it is for

Open a save, pick a player, and edit what that player owns:

- inventory contents
- palbox pals
- pals working at each base camp
- per-pal enhancement data: level, condense rank, passive skills,
  work suitability, IVs

Pal and item artwork is shown when available, Korean names always. The whole
flow is browse-then-edit, so read paths matter as much as write paths.

## Distribution stance

The project is public, so **the repository ships no game assets**. Pal and item
artwork belongs to Pocketpair; taking it from a fan site or from another tool's
repo changes who we take it from, not whether we may.

What ships: the ID-to-filename mapping, which is just the game's own naming.
What does not: any image. The GUI reads `assets/icons/` beside the executable
and falls back to text names when it is absent, so the tool is fully usable
with no artwork at all. The GUI's "게임 폴더에서 아이콘 꺼내기" (`src/pak.rs`) extracts them as PNG from
the user's own install, and `scripts/fetch-icons.sh` (or "아이콘 내려받기") populates that folder locally,
the same way `docs/THIRD_PARTY.md` has you clone ooz rather than vendoring it.

Do not add a scraper for a third-party fan site. It puts our load on someone
who never agreed to it, and it breaks the moment they change their markup.

## Layout

```
src/oodle.rs        .sav 컨테이너. Oodle(Kraken) 압축·해제 (nanachi_ooz.dll 동적 로드)
src/gvas.rs         언리얼 GVAS 프로퍼티 트리 디코더/인코더
src/palsave/        팰월드 전용 RawData 코덱 + 타입 안전한 접근자
src/paldata.rs      내장 참조 데이터 (data/*.json: 한글 이름, 아이콘 파일명)
src/icons.rs        로컬 아이콘 폴더 탐색 (선택)
src/app.rs          GUI 명령 표면 (프론트엔드가 call(method, args) 로 호출)
src/bin/palsave.rs  CLI
src-tauri/          Tauri v2 셸 (창, 파일 대화상자, icons:// 스킴)
frontend/           React + TypeScript
```

## Save format facts (verified against a live server save, 2026-07-21)

- Magic `PlM1` = Oodle-compressed. `save_type` = **49**.
- cheahjs `palworld-save-tools` 0.24.0 **cannot** read PlM1.
  Working Python reference: deafdudecomputers/PalworldSaveTools (`palsav` + `palooz`).
- Reference implementations:
  - **oMaN-Rod/palworld-save-pal** — Rust (`psp-core`) + Svelte + Tauri. Most complete;
    use as the correctness/coverage reference.
  - **palsav** (Python) — dynamic dict shape, closer to how a decoder is structured.
- Live save scale: ~2.7 MB compressed → **~46 MB** decompressed GVAS,
  1670 characters, ~11k item containers.
- Palbox pals live in `Level.sav` → `CharacterSaveParameterMap`,
  **not** in `Players/*.sav`. Player saves only hold container *references*.
- Player inventory containers come from `Players/<UID>.sav` →
  `SaveData.InventoryInfo.{Common,DropSlot,Essential,Weapon,Armor,Food}ContainerId`,
  which index into `Level.sav` → `ItemContainerSaveData`.

## Traps (each of these cost real debugging time)

**`Level` is a ByteProperty with a nested value.** `Exp` is a flat Int64Property.
Writing the wrong shape produces `TypeError: 'int' object is not subscriptable`
at *encode* time, long after the mutation looked fine:

```
Level: {"id":null, "value":{"type":"None","value":80}, "type":"ByteProperty"}
Exp:   {"id":null, "value":45859908,                   "type":"Int64Property"}
```

This is exactly why `src/gvas.rs` uses **typed properties** (`Properties::set`
refuses a shape change), and why `src/palsave` exposes `set_level_and_exp`
rather than letting callers index the tree by hand. Make the wrong shape unrepresentable.

**Absent property ≠ zero.** A pal with no `Level` property is level 1; the property
must be *created* (54 of 99 pals in the observed save were like this), not just assigned.

**Item container slots are sparse.** `SlotNum` is capacity; only occupied slots are
materialized in `Slots`. Adding an item means appending a slot with an unused
`slot_index`, not writing to index N.

**Re-compression is not byte-identical.** ooz's Oodle encoder differs from the game's:
a re-encoded save came out ~22% smaller with zero data loss. So:

- GVAS layer round-trip **must** be byte-identical → assert it.
- Compression layer can only be tested as `Decompress(Compress(x)) == x`.
- Never use output file size as an integrity signal. Compare entity counts
  (characters / item containers / character containers / guilds).

**Python 3.12 segfaults on teardown** when freeing the ~46 MB GVAS object graph —
deterministic, same instruction pointer, not OOM. The Python reference scripts need
`os._exit(0)` plus explicit flush, or output is lost with the crash. Rust has no
equivalent problem.

## Rules

- **Backup before every write.** Non-negotiable, in CLI and GUI both.
- Real `.sav` fixtures are gitignored — they contain other players' Steam IDs.
- `oo2core*.dll` is Epic-owned: never redistribute. Locate it in the user's game
  install, or bundle ooz only if its license allows.
- Verify integrity by entity counts, never by file size.
