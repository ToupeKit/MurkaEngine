# MurkaEngine 1.0 pre-release audit

Started 2026-12-11 on dev at c9eba15. The user's checklist: code audit, dependency audit, build
check, fixes with tests, CodeQL + OSV-Scanner, clean build, report.

## Summary

- 7 audit parts (A1–A4, B, C, D) plus tools (CodeQL, OSV-Scanner, cargo-audit, cargo-deny,
  gitleaks), a clean build from scratch, soak tests, and phone checks on arm64 (Galaxy S25) and
  armeabi-v7a (Redmi Note 10 Pro, editor forced to 32-bit).
- Fixed: 4 high (sub-scene instance bomb; sound header sample rate → GB buffer; pixelsPerMeter →
  NaN into Box2D; export-handle use-after-free in the editor), 28 medium and 21 low
  issues (counted from the part tables), each with a regression test where one can run on the
  host; plus build, license-notice, wrapper and lock-file fixes by the main assistant.
- Critical/high left open: none in code that ships. The only critical/high ratings are OSV hits in
  AGP's build-time jars, which never reach an APK (justification in "Not fixed").
- No malicious code in any dependency; no secrets in the tree, the git history or the APKs; all
  licenses GPLv3-compatible.

## Status

| Part | What | State | Notes |
|------|------|-------|-------|
| A1 | murka-lang, murka-i18n: parser/VM/GC robustness | ✅ | 5 fixed (3 medium: endless str() of shared lists, list growth not triggering GC, timeout skipped in straight-line code); ~230 hostile snippets fuzzed, no panics; 1 left (huge native string op not interruptible, :game only) |
| A2 | murka-core: VFS, .mscn, assets, bindings, scene tree | ✅ | 11 fixed (1 high: sub-scene instance bomb → 100k node cap); 1241 tests pass; 3 low left (linear lookups, downscale alloc) |
| A3 | murka-export, murka-cli: zip, AXML, signing, keys | ✅ | 15 fixed (4 medium: .part file followed links, hostile PKCS#12 stack overflow and KDF hang, FIFO hang); 5 low left |
| A4 | murka-android/runtime/render/audio/physics, JNI, 32-bit | ✅ | 9 fixed (2 high: huge sample rate → GB buffer; pixelsPerMeter → NaN into Box2D); Box2D bindings verified for armv7 (82 layout checks); ndk check both ABIs OK |
| B | Android editor/player Kotlin, manifests, R8, threading | ✅ | 13 fixed (1 high: export-handle use-after-free); 344 Kotlin tests + lint green; open: dataExtractionRules (user decision) |
| C | Dependencies: Rust, Gradle, vendored Box2D, assets; licenses, OSV | ✅ | no malware, no known vuln in shipped code; 275 crates + 261 Maven checked; Box2D = upstream v3.2.0 + dd8bd3fb only; ttf-parser unmaintained (low); lock updates need user OK |
| D | Build scripts, secrets in tree and history, APK contents | ✅ | gitleaks: 0 leaks (history + tree); no keys in history or APKs; .gitignore +*.pfx *.pem *.key .env.*; open: editor release signing config, template allowBackup |
| E | Tools: CodeQL, OSV-Scanner, cargo-audit/deny, gitleaks | ✅ | osv-scanner 2.7.1: only ttf-parser (unmaintained, ignored with reason); cargo audit: 0 vulnerabilities; cargo deny: all ok; gitleaks: 0; CodeQL 2.27.6: 277 results triaged, none real (see below) |
| F | Full tests, stability tests, clean build from scratch | ✅ | clean build (cargo clean + gradle clean): check.sh --strict 2179 passed / 0 failed / 1 ignored; 344 Kotlin tests + lint; debug + signed release APKs (v2+v3, 16 KB aligned, arm64-v8a + armeabi-v7a only); soak tests below |
| G | Phone checks (arm64 S25; armeabi-v7a on a 32-bit-capable phone) | ✅📱 | S25 (arm64, Android 17): editor Run (BackTest), exported catgame, editor-only extras ignored, R8 release copy (create project, script check, Run, APK export). Redmi Note 10 Pro (Android 17, editor installed with `--abi armeabi-v7a`, `app_process32`): create project, script check, Run; exported 32-bit-only catgame played (physics, collisions, pictures, text). Finding: Android 17 shows DeprecatedAbiDialog for 32-bit-only apps on 64-bit-capable phones → export note extended (en/ru/uk) |

States: ✅ done, 🧪 tested, 📱 phone-checked, ⏳ in progress, ⬜ not started.

## Findings

Each part's full report, as written by the auditor (severity: critical/high/medium/low/info).
Dependencies (part C) are in [audit-1.0-deps.md](audit-1.0-deps.md).

### Part A1: murka-lang, murka-i18n

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| 1 | medium | murka-lang/src/vm.rs `write_value` (~1076) | `str()`, `print`, f-strings and `list.join` of a list/map that shares sub-containers (`a = [a, a]` repeated 64 times; nesting is cut at 64 levels but sharing is not) produce 2^64 items: the native never returns, grows memory until OOM, and the script timeout cannot stop it (it is only checked between instructions). | yes: output is capped just past `MAX_STRING_BYTES` (`write_capped` / `push_capped` / capped `write_quoted`); a cut text is always longer than the limit, so `str()`, f-strings and `join` fail with "string is too long" instead of hanging forever. | `vm::tests::display_of_a_shared_tree_stops_at_the_cap` |
| 2 | medium | murka-lang/src/heap.rs (`alloc` is the only place that counts bytes); methods.rs `list_push`/`list_insert`/`map_set`; vm.rs `set_index` | GC is scheduled only by allocations. Growth of a list (`push`, `insert`) or a map (`m[k] = v`, `m.set`) was not counted, so a loop that fills a fresh container each round (one allocation, megabytes of items) never triggers a collection: garbage piles up until OOM (proved: 0 collections for 20 x 100k pushes before the fix). | yes: `Heap::note_growth(bytes)` counts container capacity growth and requests a collection at the next safe point. | `vm::tests::growing_containers_schedule_collections` (fails without the fix) |
| 3 | low | murka-lang/src/diagnostic.rs `write_snippet` (~175) | A rendered diagnostic copies its whole source line twice (text + caret padding). A hostile/minified one-line 16 MiB file with up to 50 errors gives ~1.6 GB of rendered text (in `murka check`, the engine's error screen, and anything rendering compile errors of a project). | yes: lines longer than 200 chars are shown as a window around the column with `...` marks; carets still line up (by chars, tabs kept). | `diagnostic::tests::long_lines_are_cut_to_a_window_around_the_column` |
| 4 | low (perf) | murka-lang/src/vm.rs `store_member`, `get_field` tail, `invoke` on built-in modules | Every field/property store (`self.x = ...`, `Player.x = ...`) and every `math.sin(a)` / `math.pi` copied the member name into a new `String` (only needed for error messages): one heap allocation per hot-path operation. | yes: the name is borrowed, and copied only on error paths. | covered by the existing suite (no behaviour change) |
| 5 | medium | murka-lang/src/vm.rs `run` (~2102) | The script timeout was checked only on backward jumps and calls. Straight-line code with no loop or call but heavy allocations (`s = "x" * 4000000` then thousands of lines `t = s + "a"`; a 100k-term `"a" + "a" + ...` chain took 32 s under a 2 s timeout) ran far past the timeout; with GB-sized strings it is effectively unbounded. | yes: the deadline is also checked at every GC safe point after a collection (collections follow allocated bytes), raising the same uncatchable timeout. | `vm::tests::timeout_stops_straight_line_code_that_allocates` |
| 6 | low | vm.rs display / `"x" * n` | A single native that builds a big string (up to the 2^31-1 limit of §25) still cannot be interrupted midway; e.g. `str()` of a huge shared tree now stops at 2 GiB but that takes ~70 s and GBs of RAM; `"a" + "b" * 2^30` took 26-46 s here (machine swapping). Only the `:game` process is affected (editor is separate). | no: by design (§25 limits); a deadline check inside natives would need a design decision (architect). | fuzz harness |
| 7 | info | stdlib/methods (`split`, list growth) | Memory amplification is possible within the documented limits (e.g. `("a," * 1e9).split(",")` ~40x), and exported games run without a script timeout. Only the game process can be exhausted. | no: accepted by §25 design. | — |

#### What was checked and found sound (no change)

- Lexer/parser/compiler recursion: every recursive production is guarded by `MAX_NESTING` (128) and
  existing tests prove 100 000-deep `(`, `[`, `{`, `-`, `not`, `**`, calls, f-strings, `if`, `while`,
  `for`, `try`, `func`, classes on a 1 MiB stack; long flat chains (`+`, `and`, `or`, `.b`, `[0]`,
  `()`, `|`) are built iteratively. My fuzz added `-`, `<`, string `+`, `in`, `//`/`%` chains, 100k
  list/map literal items, 100k f-string parts, 100k `elif`s, 300k statements, >65k locals/constants/
  class fields, 300 args/params: all compile or fail with a normal diagnostic, no stack overflow.
- VM: call depth limit (1000) and native re-entry limit (200, ~1.2 KB Rust stack each) work;
  `toString` recursion, `sort` key re-entry, `try/finally` with `break`/`continue`/`return`,
  timeout inside `finally`, recursion through `init` all end with ordinary errors.
- Integer ops: checked add/sub/mul/pow/shl, `MIN // -1` errors, `MIN % -1` = 0, negate overflow
  errors, shifts >= 64, float->int conversions bounded (NaN/inf/1e300 rejected), int/float compare
  exact, map keys normalize `-0.0`/integral floats and reject NaN; ranges at `i64::MIN/MAX`
  iterate without wrapping; `len(range(MIN, MAX))` errors.
- Indexing/slicing: all index paths use i64 + clamp (no `as usize` truncation on 32-bit);
  string indexing is by chars with a stride index (no non-boundary slicing); `sub`/`find`/`slice`
  with extreme bounds are fine. Lists capped at `u32::MAX` (checked in u64), strings at
  `i32::MAX` bytes (sums cannot overflow `usize` on 32-bit).
- `sort` uses a total order (NaN last, mixed kinds rejected) so Rust's sort cannot panic; key
  functions that mutate the list are detected.
- Map/list mutation during `for` is detected (map version) or bounded (list re-reads length).
- GC: roots include current fiber, parked root fiber, every suspended/unstarted fiber + its start
  value, modules (also loading), prelude, permanent values, host roots, globals; open upvalues
  of a dropped fiber are closed before the slot is reused; generations detect stale refs in debug.
  Ran the fuzz set also in GC stress mode: no panic.
- Imports: paths are validated (no `/`-leading, `\`, empty segments, control chars), `..` that
  leaves the project root is rejected (`normalize_path`), and files are read only through the
  host's `SourceLoader` (VFS). Source size limit 16 MiB.
- `wait`: negative/NaN/inf rejected; not allowed in nested natives/imports/plain calls.
- Script timeout: checked every N backward jumps and calls (and now also after every GC, see #5);
  uncatchable by `try`. Exported games run without a timeout by design (an infinite loop freezes
  only the game process).
- `#![forbid(unsafe_code)]` in murka-lang; murka-i18n has no `unsafe` either.
- murka-i18n: placeholders are substituted in one pass over pre-parsed segments (an argument
  containing `{x}` is never re-expanded); unknown keys are compile errors (`Msg` enum from
  build.rs), so `t!` cannot panic at run time; plural forms are checked by build.rs (count ≥ 2,
  non-empty) so `forms.len() - 1` cannot underflow; huge/negative/NaN numbers pick a valid form.
- Dispatch loop: one `step` per instruction with bounds-checked code fetch; no obvious hot-path
  allocations left besides those fixed in #4.

#### Notes

- Files changed: `engine/crates/murka-lang/src/{vm.rs, vm/host_api.rs, heap.rs, methods.rs,
  diagnostic.rs}`. murka-i18n: no change needed (its locale files show changes from other parts,
  not from A1).
- No dependency changes. No `unsafe`, no `#[allow]`, no new user-visible messages (no i18n keys).
- ~230 hostile snippets (numbers at i64 limits, NaN/inf, ranges, indexing, Unicode, escapes,
  f-strings, imports with `..`/absolute paths, `wait`, try/finally/break, re-entrant toString/sort,
  mutation during iteration, huge literals and chains) were run on a 1 MiB thread with a 2 s
  timeout, both normal and GC-stress: no panic, no stack overflow; the only hangs found are
  #1, #5 and #6. Temporary harnesses (`tests/zz_a1_fuzz*.rs`) were deleted.
- Tests: `cargo test -p murka-lang -p murka-i18n` all green (21 suites; lib 136 tests incl. the 4
  new regression tests); `cargo fmt` clean; `cargo clippy -p murka-lang -p murka-i18n --all-targets`: 0 warnings.

### Part A2: murka-core

Scope: `engine/crates/murka-core` (plus new message keys in `murka-i18n/locales/{en,ru,uk}`).
Regression tests: `engine/crates/murka-core/tests/a2_audit.rs` (new), plus unit tests in
`src/text/font.rs` and `src/script/save.rs`.

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| 1 | high | src/scene.rs `Builder::node` | **Instance bomb**: instances multiply (a scene with 30 instances of a scene with 30 instances ... 6 levels = 729 M nodes). Only the u32 arena limit stopped it, so a few tiny hostile `.mscn` files exhausted memory. `check_project` instantiates every scene **in the editor process**, so importing such a project kills the editor (also the game, `scene.preload`). | yes: `MAX_SCENE_NODES = 100_000` per instantiation, error `scene.load.too_many_nodes`, everything made is discarded | `instance_bombs_stop_at_the_node_limit` |
| 2 | medium | src/scene.rs `Builder::node`/`instance` | Recursion across instance chains was unbounded (each file alone is limited to 128 levels by its parser, but `s1999 -> s1998 -> ... -> s0` recursed 2000×2 frames deep) → stack overflow (abort) in editor `checkProject` / game, worse on Android's 1 MB thread stacks. | yes: total block depth across instances limited to `MAX_NESTING` (128), existing message `scene.mscn.nested_too_deep` | `long_instance_chains_stop_before_the_stack_runs_out` |
| 3 | medium | src/format/mscn.rs `block`, `push_unique`, `override_block`, `scene`; src/scene.rs children clash check | O(n²) duplicate checks (siblings, properties, fields, overrides, resources; the builder walked all existing children per child). A 1–2 MB `.mscn` with 60k siblings or properties took seconds–minutes → editor ANR while checking/opening a stranger's project. | yes: `HashSet`s | `many_siblings_and_properties_parse_in_linear_time` |
| 4 | medium | src/format/syntax.rs map literal, src/format/flat.rs | Same O(n²) for map keys and flat-file keys (save files, `.mproj`): a save with a big map / many keys loaded quadratically at every start. | yes: `HashSet`s | `many_save_keys_parse_in_linear_time` |
| 5 | medium | src/text/font.rs `Font::rasterize` | A damaged TTF can give a glyph a box of up to ±32767 font units; fontdue allocates width×height×f32 **before** drawing → multi-GB allocation (abort) on the first letter shown, also in the editor's scene view. `rasterize_indexed` was also not protected against fontdue's direct indexing panics (only `from_bytes` was). | yes: `metrics_indexed` first, glyphs larger than an atlas page (1024) are not rasterized (the atlas refused them anyway); rasterization wrapped in `catch_unwind` like `parse` | `glyphs_larger_than_an_atlas_page_are_not_rasterized` |
| 6 | medium | src/vfs.rs `DirVfs::read` | `fs::read` with no limits: a FIFO/device in a project folder blocked forever (editor `checkProject` reads every `.mscn`/script), a huge file (or one growing while read) was read whole → OOM abort (32-bit Android cannot get a few hundred MB). | yes: `metadata` checked **before** `open` (open of a FIFO already blocks), non-regular files refused (`core.vfs.not_file`), cap `MAX_FILE_SIZE = 256 MiB` (`core.vfs.too_large`), fallible reserve and `take(cap+1)` so a growing file cannot pass the cap | `dir_vfs_refuses_files_over_the_size_cap`, `dir_vfs_does_not_block_on_a_fifo` |
| 7 | medium | src/script/loader.rs `walk`, src/vfs.rs | Project listing only counted *matching* files: two symlinks to `.` in one folder (both stay inside the root, so `DirVfs` allows them) give 2^32 folders at depth 32 → editor/game hangs in `list_files` (check, compile, collision list). The same real folder reached through two names was also listed twice (duplicate scripts). | yes: new provided trait method `Vfs::real_dir` (default `None`; `DirVfs` = canonical path; `Rc`/`OverlayVfs` forward), the walk lists every real folder once; plus a budget of 100 000 visited entries for VFS without `real_dir`. `ApkAssetVfs` (murka-android) needs no change (default) | `project_listing_survives_symlink_loops` |
| 8 | medium | src/scene.rs `SceneLibrary::load` | Memory leak: every cache miss added the file's text to the `SourceMap` again (`scene.unload` + `scene.preload` cycles, or an exported game retrying a broken scene each frame, which logs and continues) — unbounded growth by file size per call. | yes: a path's `SourceId` is reused while its text is unchanged | `reloading_a_scene_does_not_grow_the_sources` |
| 9 | low | src/texture.rs `decode_png`/`decode_jpeg` | Pictures within the caps still need up to 200 MB in one piece per buffer; `vec!`/`with_capacity` abort the process on allocation failure (realistic on armeabi-v7a). | yes: `try_reserve_exact` → error "the picture is too large" for that picture | covered by existing texture tests (behaviour unchanged when memory is available) |
| 10 | low (perf) | src/script/hooks.rs `dispatch_collision` | For **every new contact** the whole tree was listed (`tree_order()` allocation) and `class_handlers` (a Vec per object) built, just to find two-name class handlers (`func collision("A","B")` inside a class), which most games do not have: O(objects × contacts) allocations per physics step. | yes: per contact, a cheap check over the objects' classes (cached per class) skips the walk when no class has such a handler; inside the walk objects of other classes are skipped | existing collision tests (m10_*, m74a_sensor, m141_*) |
| 11 | low | src/script/save.rs | Checked that every value a game can save reads back (empty/keyword/control-char/Unicode keys, i64::MIN/MAX, -0.0, f64::MAX, subnormals, nested maps) — a failure would move all saves to `.broken-N`. No bug found. | n/a | `odd_keys_and_extreme_values_read_back` |
| 12 | low | src/format/syntax.rs `$name`, src/scene.rs `Builder::resolve`, `apply_fields` | Local-resource lookups (`$name`) and override field merges are linear per use → O(refs × resources) for a hostile file with tens of thousands of `resource` lines. | no: needs a `Cursor::value` API change (`&[String]` → set); much less reachable than #3; bounded by file size | — |
| 13 | low | src/script/save.rs `SaveStore` | `get`/`set`/`delete` are linear in the number of keys (Vec). Only the game's own data; O(n) per call. | no: perf only, game-controlled | — |
| 14 | low | src/texture.rs `downscale` | Allocates `new_w × h × 16` bytes of f32 with `vec!` (up to ~1 GB for a 16384×16384 picture on a 4096 GPU) → can abort on 32-bit when the GPU max size is small. | no: would need a fallible `downscale`/`take_uploads` API used by the renderer (other crate); rare (GPUs report ≥ 4096) | — |
| 15 | low | src/manifest.rs physics.pixelsPerMeter | (from A4) `pixelsPerMeter` accepted anything > 0 (down to f64::MIN_POSITIVE); murka-physics now silently clamps to 0.1..1e5, so the game would run at another scale without a word. | yes: values outside `MIN_PIXELS_PER_METER..=MAX_PIXELS_PER_METER` (0.1..1e5, new pub consts matching murka-physics) give a warning `core.mproj.float_range_default` (en/ru/uk) and keep the default 100; ≤ 0 stays an error as before | `manifest::tests::pixels_per_meter_outside_the_physics_range_warns_and_keeps_the_default` |

#### Notes

- Verified as already sound (no change): `ResPath` normalization (`..`, absolute, `\`, NUL and
  control chars), `DirVfs` canonicalization + root check for symlinks (also in `list`), import
  paths through `ResPath`, save write (tmp + fsync + rename, damaged file kept as
  `.broken-N`), value nesting limits (`MAX_NESTING` 128 in the parser, 64 for script → data),
  non-finite numbers (lexer refuses them; bindings use `finite`), image header caps
  (16384 side, 50 Mpx) checked before decode, png's own 64 MiB limit, JPEG header walk,
  `MAX_RASTER_SIZE`, atlas page limits, kerning cache cap, collision file caps (shapes,
  points, pieces, coordinates, trace side), input queue cap (4096), frame dt clamp,
  `MAX_FIXED_STEPS`, time-scale clamp, tick-rate range, tweens replacing per property,
  generational `NodeId`s (retired slots never wrap), deferred destroy (flush at end of frame),
  `Slab` handle conversions with `try_from` (32-bit safe), no `unsafe` in the crate.
- New message keys (en/ru/uk): `core.vfs.not_file`, `core.vfs.too_large`,
  `scene.load.too_many_nodes`, `core.mproj.float_range_default`.
- Results: `cargo test -p murka-core` — 1241 passed, 0 failed (47 test binaries, before item 15);
  after item 15: `manifest::` tests 4/4 ok, `tests/a2_audit.rs` 8/8 ok,
  `cargo clippy -p murka-core --all-targets` clean, `cargo test -p murka-i18n` 15/15 ok,
  changed files `rustfmt`-clean.
- Two murka-core constants in `manifest.rs` duplicate the private bounds in murka-physics
  (`MIN/MAX_PIXELS_PER_METER`); if A4 makes those public, the manifest could use them.
- `MAX_SCENE_NODES` (100 000) and `MAX_FILE_SIZE` (256 MiB) are new hard limits; both far above
  realistic games (a 256 MiB WAV is ~25 min of stereo 44.1 kHz). Worth a line in the docs
  (`docs/mscn.md` §6 / `ARCHITECTURE.md` §11.1) — architect's call.
- No dependency changes.

### Part A3: murka-export, murka-cli

Scope: engine/crates/murka-export, engine/crates/murka-cli. Files changed only there (plus
tests). No dependency changes. No new i18n keys (existing keys reused: CoreVfsOutsideProject,
CorePictureTooLarge, ExportKeyUnknownFile, ExportKeyWhyTooManyEntries, CliScriptNotAFile).

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| 1 | medium | murka-export/src/apk.rs:294 (create_part), aab/mod.rs (pass 2 open) | `<output>.part` was opened with `create + truncate`, which follows links. A project from someone else that ships `export/<Name>-<ver>-debug.apk.part` as a link to e.g. `~/.bashrc` got that file truncated and overwritten with APK bytes on `murka export` (desktop; the same code in the editor writes into app-private cache, so lower risk there). | yes: any old `.part` (file or link) is removed, then the file is opened with `create_new` (O_EXCL, does not follow a final link). APK and AAB. | tests/a3_audit.rs `a_part_file_link_in_the_project_does_not_overwrite_its_target` |
| 2 | medium | murka-export/src/keys/pkcs12.rs:30,61,160 | Unbounded recursion on hostile PKCS#12: nested SafeContents bags (`...12.10.1.6`) and nested constructed OCTET STRINGs. A small keystore picked by the user overflowed the stack, which aborts the process (no unwind, so `catch_unwind` in JNI does not help): editor crash. | yes: nesting depth is limited to 8 (real files nest at most once). | pkcs12.rs unit tests `deeply_nested_bags_are_an_error_not_a_stack_overflow`, `deeply_nested_octet_strings_are_an_error` |
| 3 | medium | murka-export/src/keys/pkcs12.rs:34 | Unbounded number of EncryptedData parts, each decrypted with a KDF of up to 10M iterations: a hostile keystore could keep the export busy for hours (no cancel check inside the KDF). | yes: at most 4 encrypted parts are decrypted (keytool and OpenSSL write 1). | `too_many_encrypted_parts_are_refused` |
| 4 | medium | murka-cli/src/main.rs (DirLoader::load, list_dir) | `murka script --root DIR` (and project listing) listed and read FIFOs/devices named `*.murka`: the FIFO reports size 0, so the size check passed and `read_to_string` blocked forever. Found for real: `script_command::wait_really_sleeps` hung because another agent's test left `target/tmp/a2_audit/fifo/pipe.murka`. | yes: the listing keeps only regular files and links, and `load` refuses anything that is not a regular file (CliScriptNotAFile). | main.rs `fifos_named_like_scripts_are_neither_listed_nor_read` |
| 5 | low-medium | murka-export/src/axml.rs:23,134 | Binary XML string pool: many offsets pointing at one long string expanded to gigabytes of decoded text (memory DoS, `murka apk-check` on any APK). | yes: decoded strings of a pool are capped at 64 MB in total. | axml.rs `many_offsets_to_one_long_string_are_refused` |
| 6 | low | murka-export/src/axml.rs:71-80,249 | `at + 2 * len` (31-bit UTF-16 length) and `at + 1` / `at + 4` with file offsets overflow `usize` on 32-bit (armeabi-v7a): panic with overflow checks, wrong bounds otherwise. | yes: checked arithmetic. | `huge_lengths_and_offsets_are_errors_not_panics` |
| 7 | low | murka-export/src/aab/jar_sign.rs:409 | `n[..base.len()]` slicing panicked when a signature file name has a multi-byte character where the `.SF` base name ends (e.g. `META-INF/A.SF` + `META-INF/Ä.RSA`): crash of `murka aab-check`. | yes: `str::get`. | jar_sign.rs `a_block_name_with_a_multibyte_character_does_not_panic` |
| 8 | low | murka-export/src/apk.rs:378 (read_icon) | The project icon was read with `fs::read(project.join(icon))`: a link could point anywhere (any picture on the computer ends up in the APK), and `/dev/zero` or a huge file filled memory. The game files already refused such links (pack.rs). | yes: the icon must resolve inside the project, and at most 64 MB is read. | tests/a3_audit.rs `an_icon_link_outside_the_project_is_refused` |
| 9 | low | murka-export/src/apk.rs:233 (open_signer) | Key file read unbounded (`fs::read`): choosing a device or huge file by mistake filled memory. | yes: at most 16 MB is read (keystores are a few KB). | tests/a3_audit.rs `a_device_as_key_file_is_bounded` |
| 10 | low | murka-export/src/aab/mod.rs:501 (entry_digest) | `aab-check` inflated entries without a limit: a deflate bomb kept it busy for a very long time. | yes: reads at most size + 1 bytes (a mismatch is already an error). | covered by existing aab tests (behaviour unchanged for valid entries) |
| 11 | low | murka-export/src/zip/read.rs:186 | `Vec::with_capacity(entry.size)` with sizes up to 4 GB (read limit `u32::MAX` for libraries/resources.arsc) could abort a 32-bit process before the CRC check. | yes: preallocation capped at 16 MB. | existing zip tests |
| 12 | low | murka-export/src/keys/mod.rs:87 | `ProtectedKey` derived `Debug`: a `{:?}` of a `StoreEntry` would print an unencrypted PKCS#8 private key (Plain variant). Nothing prints it today. | yes: manual redacting Debug impl. | keys/mod.rs `debug_output_never_shows_key_bytes` |
| 13 | low | murka-cli/src/main.rs:874, scene.rs:154, collision.rs:130 | `murka scene --write` and `murka collision --write` wrote to `dir.join(path)` and created folders through links: a link in a project from someone else redirected the write outside the project. | yes: `project_file_for_write` requires the file (or its nearest existing folder) to resolve inside the project; dangling links are refused. | main.rs `project_writes_do_not_follow_links_out_of_the_project` |
| 14 | low | murka-cli/src/export.rs:854 | Default output `<game>/export/` could be a link to a folder elsewhere, so the APK landed there and replaced a file of the same name. | yes: refused unless `export` resolves inside the project (CoreVfsOutsideProject). | not separately tested (uses existing `is_inside`) |
| 15 | low | murka-cli/src/export.rs:275 | `read_secret` read the password into an empty `String`: growing it left password copies in freed (not wiped) memory. | yes: 1 KB reserved up front (Zeroizing wipes the final buffer). | n/a (memory hygiene) |
| 16 | low | murka-cli/src/export.rs:713 (choose_key) | The CLI still reads `--keystore` with unbounded `fs::read` before calling `keys::open_signer` (desktop; the user names the path). | no: minor, desktop only; the export itself (#9) is bounded. Easy follow-up: reuse a bounded read. | - |
| 17 | low | murka-cli/src/export.rs (try_export) | `--out` may name the keystore, template or libs file; the final rename then replaces it (losing a signing key). User error, not an attack. | no: needs new i18n keys in murka-i18n (outside A3). Suggest a check "output is the keystore/template". | - |
| 18 | low | murka-export/src/aab/mod.rs:679 (check_aab) | Signature files are read up to 16 MB each with no total cap: an AAB with thousands of `META-INF/*.SF` could use a lot of memory in `aab-check`. | no: desktop check tool only; noted. | - |
| 19 | info | murka-export/src/keys/pbe.rs:38, pkcs12.rs:248 | Weak legacy schemes (RC2-40, 3DES, SHA-1 MAC, JKS SHA-1 protector) are accepted silently on read, and a PKCS#12 without MAC is accepted (no integrity). Needed to read old Android Studio keystores; new files are written with PBES2/AES-256/HMAC-SHA256 and 10k iterations. | no: by design; could show a warning in the editor. | - |
| 20 | info | murka-export/src/keys/pbe.rs:38 | Per-KDF iteration cap is 10M (PKCS#12 KDF SHA-1, PBKDF2): still a few seconds per derivation on a phone; with #3 the worst case is bounded (MAC + 4 parts + key). | partly (#3) | - |

#### Checked and fine

- ZIP reader: refuses ZIP64, multi-disk, encrypted, duplicate names; central directory bounds
  checked; entry data must end before the central directory; inflate is limited (`take(limit+1)`)
  and checked against size and CRC; nothing in murka-export extracts entries to disk (no zip slip
  surface here; the project zip import is Kotlin, `ProjectZip.kt`, outside A3).
- ZIP writer: no data descriptors, offsets/sizes checked against u32, 60k entries / 2 GB limits,
  alignment padding fits the u16 extra length.
- Game packing (pack.rs): links out of the project refused, link loops and depth limited, key
  files never packed (also through links), control characters in names refused.
- v2/v3 signing: digest covers [0, CD), CD, and EOCD with the CD offset patched to the block start
  (correct per spec); v2 has the stripping-protection attribute; verifier checks every 0x0103
  signature, the content digest, cert/SPKI match, v2/v3 cert equality, stripping protection,
  block sizes (64 MB cap), and uses only bounded reads.
- Key generation: RSA 2048, e = 65537 (rsa crate default), `getrandom::SysRng` (OS RNG); salts/IVs
  from `getrandom::fill`; keys below 2048 bits are refused for signing; the private key and the
  public key of the certificate must match.
- Passwords: `Zeroizing` everywhere, never in error text or Debug output (`KeySource` Debug hides
  them), no temp files; `murka keygen` writes keys `create_new` with mode 0600.
- AXML element/attribute parsing: all offsets bounds-checked; chunk sizes checked.
- Protobuf manifest (AAB): varint/length handling checked, walk depth limited.
- 32-bit: no `usize` assumptions beyond those fixed in #6 and #11; DER lengths limited to 4 bytes
  with checked math.

#### Notes

- Untracked new file: `engine/crates/murka-export/tests/a3_audit.rs`.
- Another agent's test leaves a FIFO at `engine/target/tmp/a2_audit/fifo/pipe.murka`; that is
  what exposed #4. With the fix, `murka-cli` tests no longer hang on it. The A2 agent should
  probably delete its FIFO after its test.
- A doctest run once failed with "extern location for murka_core does not exist", a race on the
  shared target dir with another agent's build, not a code problem.

### Part A4: native: android/runtime/render/audio/physics, 32-bit

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| 1 | high | murka-audio/src/decode.rs `Reader::open` (rate check), stream.rs `new_stream` | A sound's header rate is any `u32`. With a rate like 4 GHz: (a) the "decode the first 10 s at load" limit becomes `10*rate` samples (on armv7 the f64→usize cast saturates, so the limit is gone); (b) a streamed sound asks `RingBuffer::new(rate*0.5*ch)` for billions of floats: allocation abort (arm64) or capacity overflow (armv7); (c) the mixer's resampling `while frac >= 1.0` loop takes `rate/out_rate` (about 90 000) steps per output frame on the audio thread. A tiny hostile WAV crashes or stalls the game. | yes: rates above `MAX_SAMPLE_RATE` = 384 000 Hz are `DecodeError::Unsupported`. The ring buffer size is also capped by that rate. | `tests/decode.rs::absurd_sample_rates_are_refused` (fails without the fix: a 384 001 Hz WAV loaded) |
| 2 | medium | murka-audio/src/decode.rs `load_with_threshold`, stream.rs `run` | symphonia panics on a malformed file (it has had such bugs) went (a) through `load`: a Java exception that crashes `:game` on Android, and (b) through the music worker: it killed the `murka-music` thread, so every later music play failed with "it stopped". | yes: `catch_unwind` around the decode (it becomes `DecodeError::Broken`) and around each job's `fill` (only that stream ends) | none: no input currently makes symphonia 0.6.1 panic |
| 3 | high (release) | murka-physics/src/lib.rs `PhysicsWorld::new` | `project.mproj` accepts any positive `physics.pixelsPerMeter`, down to `f64::MIN_POSITIVE`. `meters()` = `finite(px)/ppm` then gives `inf` as f32. A huge ppm gives zero-size shapes, so NaN masses. Release builds compile Box2D's asserts out (`NDEBUG`), so NaN and inf go into the solver and broadphase without any check: bodies get corrupted and the dynamic tree can misbehave. Debug builds abort. | yes: ppm is clamped to 0.1..100000 at the physics boundary. A warning in the manifest parser is still to do: murka-core, see note N4. | `tests.rs::extreme_scales_and_materials_stay_finite` (aborts on a Box2D assert without the fix) |
| 4 | medium | murka-physics/src/lib.rs `add_shape`, `set_material` | density, friction and restitution went to f32 with `as f32`. A finite huge f64 becomes `inf`, so infinite mass or friction gives NaN contacts. murka-core caps friction and bounce today, and density is not exposed, so this is defense in depth. | yes: `material()` clamps them to 0..1e4 | same test |
| 5 | medium | murka-physics/src/lib.rs `is_valid` | `b2BodyId` names only the world's slot (`world0`), not the world's generation. A `Body` of another `PhysicsWorld` passed `b2Body_IsValid` and acted on the other world. That world might be owned by another thread (editor plus game), which is a data race in Box2D. A handle from a dropped world could also hit a body of the next world in the same slot. | yes (partly): `is_valid` also requires `body.world0 + 1 == self.id.index1`. A handle from a dropped world whose slot was reused still passes; a full fix needs a world generation in `Body`, not done. | `tests.rs::a_handle_of_another_world_is_not_valid` |
| 6 | medium | murka-runtime/src/lib.rs `Player::surface_created`, preview.rs `ScenePreview::surface_created` | After a lost context, `Renderer::new` on the new one could fail (a shader that does not compile, out of memory). The old renderer was then kept, and `render()` (called every frame, even when stopped) used GL names of the dead context on the new one: GL errors, or names that point at other objects. | yes: the old renderer is dropped (and textures requeued) before the new one is built | none: this needs a GL context that fails `Renderer::new`. The existing tests pass. |
| 7 | medium (32-bit) | murka-render/src/renderer.rs `upload_texture`, `upload_coverage`, `read_pixels` | The length checks that guard `tex_image_2d` / `tex_sub_image_2d` (which read `w*h*bpp` bytes from the slice) multiplied in `usize`. On armv7 they wrap: 65536×65536 gives 0, so a mismatched image would pass the check and GL would read past the slice. murka-core's header-size check stops this today; this was the only guard in the unsafe code. | yes: `buffer_len()` uses checked u64 math; `None` means refused | `renderer.rs::buffer_lengths_never_wrap` |
| 8 | low | murka-android/src/android/jni.rs `open_player` | The global ref to the AssetManager was taken before `Host::open`. A panic in between (caught by `guard`) leaked it, and a null `NewGlobalRef` (OOM) was not checked. | yes: taken only after the host opened, and a null result is checked | none: Android only |
| 9 | low | murka-android/src/android/jni.rs `language` | The only native without `guard` (a panic there would unwind into the JVM, which is UB). | yes | none: Android only |
| 10 | medium | android/editor `ExportRunner.kt:140,232` + `EngineBridge.kt:218` | Use-after-free race: `exportClose` freed the Progress box while the 100 ms poll coroutine or `cancel()` could still call `exportProgress` / `exportCancel` with the stale handle. `exportCancel` writes an atomic into freed memory. | no: Kotlin is outside my area. The working tree already shows a fix in progress by another agent (`GuardedHandle` in EngineBridge.kt); please check it covers both poll and cancel. | none |
| 11 | medium | android/editor `CollisionEditorState.kt:227-244` | Same race for trace handles: `trace()` reads `traceHandle` before it takes `collisionLock`. `releaseTrace()` can launch `collisionTraceClose(h)`, which gets the lock first and frees the handle, and then `collisionTrace(h)` runs on the freed box (use-after-free in the editor process). | no: Kotlin, not my area. Fix: hold the lock while reading and closing the handle, or use the same `GuardedHandle`. | none |
| 12 | low | murka-android/src/android/jni.rs `draw_frame` + GameView.kt `onDrawFrame` | An engine panic in a frame is caught and becomes a Java `RuntimeException`, but `onDrawFrame` does not catch it, so the `:game` process crashes. That is not UB, and the editor is in another process. Turning it into a "stopped" game would need a design decision: the state after a panic may be inconsistent, and `render` still runs. | no: design question, reported | none |
| 13 | low | murka-android/src/android/aaudio.rs `error_callback` | Only `AAUDIO_ERROR_DISCONNECTED` reopens the stream; other errors only log, and the stream may stay dead until the next `resume`. AAudio documents the error callback for disconnects, so this is acceptable. Not checked offline: whether `AAudioStream_close` (from `Drop`, under the lock) waits for a running error callback on all Android versions. If not, its `Arc::increment_strong_count(user_data)` could race the last `Arc` drop. | no: needs a device or documentation check (android-expert) | none |
| 14 | low (32-bit, outside my area) | murka-export/src/zip/read.rs:184 (`Vec::with_capacity(entry.size as usize)`), apk.rs:138,476,546 (`limit = u32::MAX`) | A zip entry that claims up to 4 GB reserves that before reading. On armv7 that is a capacity-overflow panic; on arm64 an allocation abort. Only the editor's own template and libs zips go through these calls (trusted), so this is low. | no: report only | none |
| 15 | info | murka-android/src/android/asset_manager.rs:62 | `Vec::with_capacity(AAsset_getLength64)`: a packed asset of more than 2 GB on armv7 gives capacity 0 (`try_from` fails, safe), then reads in chunks. The data comes from the game's own APK. | n/a | none |

#### Checked and found OK

- **JNI**: every other native body runs in `guard` (`catch_unwind`, then a Java exception, then a default value). Release has `panic = "unwind"`. Strings are copied through `GetStringRegion`/`NewString` (UTF-16, no modified-UTF-8 problems). `throw` checks for a pending exception and does not throw a second one. Handles are `usize`-cast boxes; jlong↔pointer goes through `as usize`, which is correct on 32-bit (jlong is 64-bit, the pointer is 32-bit, the upper bits are zero). Player handles are only touched on the GL thread (`GameView` zeroes `handle` on the GL thread after `destroy`; double destroy and null are no-ops). `JNI_OnLoad` clears pending exceptions on failure. No secrets are logged: export and keystore errors return as JSON, not as thrown or logged text. Passwords are `Zeroizing` and copied from `char[]` without a reallocation.
- **AAudio**: the data callback takes no locks and does not allocate (the scratch is preallocated, chunks ≤ 1024 frames). Mutex poisoning is handled (`into_inner`). The stream is reopened on disconnect from a separate thread under the state lock. Stale reopen threads see `stream != lost` and exit. `Drop` closes the stream before the mixer can go.
- **Mixer**: real-time safe. Gains and pan are sanitized, and the limiter turns NaN into 0. PCM indexing stays in bounds. Events go back to the game thread, so sounds are freed there. `rtrb` is used SPSC as intended. Commands and the backlog are bounded (plays ≤ max voices, other commands merged per key).
- **Renderer**: `GL_MAX_TEXTURE_SIZE` is queried, and larger textures are refused or shrunk by the store. Shader compile and link errors become `RenderError` (logged, game stopped), not panics. 16-bit indices: 16 384 quads × 4 = 65 536 vertices fit. After context loss, the renderer is dropped without GL calls and textures and glyph pages are requeued.
- **Box2D**: callbacks (`overlap`, `cast`, debug draw) only push into a Vec. The assert handler aborts and never unwinds; asserts are on only in debug builds (`NDEBUG` in release, `B2_ENABLE_ASSERT` not set). World create and destroy are serialized (`WORLD_TABLE`, which is poison-tolerant). Every id is checked with `*_IsValid`. Event shape ids are re-validated. All coordinates, velocities, rotations and gravity go through `finite()` (±1e7 px). `dt` is clamped in murka-core (`MAX_FRAME_DT`) and in `step`.
- **Pre-generated bindings on 32-bit**: I compiled `csrc/layout.c`'s type list (plus `b2JointId`, `b2ChainId`, `b2MassData`, `b2DistanceInput/Output`, `b2SimplexCache`, `b2Hull`, `b2CosSin`; 41 types) with NDK clang for `armv7a-linux-androideabi26` and `aarch64-linux-android26`. I then checked the resulting sizes and alignments as `const` asserts against the committed `bindings.rs` with `rustc --target armv7-linux-androideabi` and `aarch64-linux-android`. All 82 asserts hold on both targets (b2WorldDef 100/4 vs 128/8, b2DebugDraw 84/4 vs 128/8, b2ShapeDef 88/8 on both). A wrong assert was rejected (negative control). The bindings are valid for armv7. The crate's own runtime layout test only runs where its test binary can run, which is never armv7 here (no qemu). Scripts: `(temporary audit file)` and `check_*.rs`.
- **32-bit sweep of the workspace**: no `AtomicU64`/`AtomicI64` anywhere. `user_ptr(u32)` fits in a pointer. Pixel-size products in murka-core (`texture.rs:239,295`, `trace.rs`, `font.rs`, `atlas.rs`) run after `check_header_size` or on engine-sized atlases, so no wrap. The zip reader refuses ZIP64 and keeps offsets in u64; the writer refuses archives over 2 GB.

#### Notes

- **N1.** Box2D release builds have no asserts. Everything the wrapper passes in must therefore be valid by construction, which is why items 3–5 matter more than their debug-build symptoms suggest. Turning on `B2_ENABLE_ASSERT` in release (assert → abort with a message) is a possible alternative. I did not do it: it changes a build flag, which is an architecture decision.
- **N2.** The vendored Box2D C was reviewed, not changed.
- **N3.** Item 6 has no automated test: no headless GL context is available to make `Renderer::new` fail. A tester with an EGL fixture could add one (inject a shader that does not compile).
- **N4.** For murka-core (not my area): the manifest accepts `physics.pixelsPerMeter` down to `f64::MIN_POSITIVE` (`manifest.rs:604`). A range check with a translated warning (0.1..100000, the same range murka-physics now clamps to) would tell the user instead of clamping silently.
- **Build and tests**: `cargo test -p murka-physics` (24 tests), `-p murka-audio` (all suites, including the new decode test), `-p murka-render` (20) and `-p murka-runtime` pass. `cargo ndk -t armeabi-v7a -t arm64-v8a check -p murka-android` finishes for both ABIs with no warnings or errors. The first attempt failed only on another agent's half-finished edit in `murka-lang/src/vm.rs` (`name_text`), and the retry passed. `cargo fmt --check` is clean for the changed crates. I did not run clippy (the full check.sh is the main assistant's job).
- **Files changed**: murka-physics/src/lib.rs, murka-physics/src/tests.rs, murka-audio/src/decode.rs, murka-audio/src/stream.rs, murka-audio/tests/decode.rs, murka-render/src/renderer.rs, murka-runtime/src/lib.rs, murka-runtime/src/preview.rs, murka-android/src/android/jni.rs. No dependency changes, no vendor/ changes.

### Part B: Android editor/player (Kotlin)

Scope: `android/` Kotlin, manifests, resources, Gradle security settings. Verification: see the end of
the table notes. Paths below are relative to
`android/` unless absolute.

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| 1 | medium | player-core/.../PlayerActivity.kt (onCreate/options/uiString) | In every **exported game**, PlayerActivity is the exported launcher, yet it honored the editor-only extras `EXTRA_PROJECT_DIR`, `EXTRA_SAVE_DIR`, `EXTRA_LOG_FILE`, `EXTRA_EDITOR_RUN`, `EXTRA_PHYSICS_DEBUG`, `EXTRA_ORIENTATION`, `EXTRA_LANGUAGE`. Any app on the phone could start a game with e.g. `LOG_FILE=/data/data/<game>/files/saves/save.data` (the game's own UID writes the run log over its saves), move its saves elsewhere, or switch on editor-run behavior (5 s script limit, Back closes). It also unparcelled attacker Bundles. | yes: new `RunExtras.read(trusted, …)`; extras are read only when the activity is **not exported** (`PackageManager.getActivityInfo(componentName).exported == false`, i.e. the editor's `:game` declaration); unknown counts as exported. Exported games read no extra at all. | editor `player/RunExtrasTest` |
| 2 | high (UAF in native code) | editor/.../engine/EngineBridge.kt:export/exportProgress/exportCancel | Export handle use-after-free race: `exportClose` freed the native `Progress` on the IO thread, while `ExportRunner`'s progress poll and the Cancel button (main thread) still held the raw handle until `handle = null` ran after a thread hop → `exportProgress`/`exportCancel` on freed memory in libmurka.so. | yes: new `GuardedHandle` (synchronized use/close, free once, use-after-close = no-op); `ExportHandle` wraps it. | `engine/GuardedHandleTest` (incl. 4-thread race) |
| 3 | medium | player-core/.../GameView.kt (all native calls) | Any `RuntimeException` from libmurka.so (Rust panics are converted to it by `guard`) in drawFrame/surface*/touch/key/pause/resume/back/destroy was uncaught on the GL thread → the whole game process crashed ("keeps stopping"). `UnsatisfiedLinkError` from a library that cannot load crashed too (create only caught RuntimeException). | yes: `native(what){}` helper stops the game and shows the error (editor runs: the error screen; exported games: `showError`); create also catches `LinkageError`; destroy logs instead of throwing. `showError` now covers the view instead of `setContentView` (which detached the GLSurfaceView, ended its GL thread and made onDestroy's destroy wait 2 s and leak the player/saves flush). | — (Android-only; compiled + lint) |
| 4 | medium | editor/.../project/RunMirror.kt:48 | Run mirror sync of folder (SAF) projects read every changed file whole into memory (`storage.read`) → a big music/video asset ran the editor out of memory on Run/Export/check. | yes: streams through `storage.readTo` into the temp file. | `project/StreamingCopyTest.runMirrorStreamsFiles` |
| 5 | medium | editor/.../workspace/WorkspaceSession.kt importFile | Resource import read the picked file whole (`readBytes`) → OOM crash of the editor on a large file. | yes: streamed with `writeFrom`; `ProjectFiles.importFile` got an `InputStream` overload (the ByteArray one delegates). | `project/StreamingCopyTest.importStreamsIntoTheProject` |
| 6 | medium | editor/.../workspace/WorkspaceSession.kt openFile | Opening a "text" file (any `.txt`/`.json`/`.murka`…) read it whole and decoded it into a String for the code editor: a multi-hundred-MB file = OOM. | yes: files over `ProjectFiles.MAX_TEXT_BYTES` (4 MB) are refused with new message `msg_too_big` (en/ru/uk). | covered by parity test (strings); logic trivial |
| 7 | medium | editor/.../ui/projects/ProjectZipUi.kt (LaunchedEffect) | Zip import copied the picked file into `cache/import/` without any limit (a huge file filled the phone's storage before any check). | yes: `ProjectZip.copyLimited` stops at the room left (`usableSpace - FREE_SPACE_MARGIN`) with `ImportProblem.NoRoom`. | `export/ProjectZipLimitsTest.copyStopsAtTheRoomLeft` |
| 8 | low | editor/.../ui/projects/ProjectZipUi.kt (LaunchedEffect) | Closing the import dialog during the copy leaked the `ZipFile` and the cache copy (the state was assigned after onDispose had already run). | yes: dialog owns the file only after success; on failure/cancellation it is closed and deleted (NonCancellable). | — (Compose) |
| 9 | medium (data loss) | editor/.../project/ProjectRepository.kt importZip | Zip import into a picked folder silently **overwrote the user's existing files** with the same names (the folder only had to lack project.mproj); the failure cleanup also skipped them. | yes: `ProjectZip.conflicts` checks first; new `CreateResult.FilesExist` → message `zip_import_files_exist` (en/ru/uk); nothing is written. | `export/ProjectZipLimitsTest.conflictsFindExistingFilesOnly` |
| 10 | low | editor/.../project/SafProjectStorage.kt children() | Document names come from the folder's DocumentsProvider; a hostile provider could return names like `a/../../x`, which `RunMirror` uses as `File(target, name)` → writes outside `filesDir/mirror/<id>` (e.g. over `projects.mreg`). Needs the user to pick a folder of a malicious provider app. | yes: names that are not one valid path part are skipped. | — (needs ContentResolver) |
| 11 | low | editor/.../ui/projects/ProjectSettingsScreen.kt loadIcon | Project icon decoded at full size on the main thread (an imported project may have a huge "icon" → jank/OOM). | yes: `PictureDecode.load(storage, …)` off-thread with sampling (512 px). | — |
| 12 | info | editor/src/main/AndroidManifest.xml | `allowBackup=false` with targetSdk 36 still allows device-to-device transfer (lint `DataExtractionRules`). Signing keys are in `noBackupFilesDir/keys`, which the framework always excludes from backup and transfer, so keys do not leak; projects/registry may transfer (folder grants do not). | no: behavior choice (transfer of internal projects is arguably wanted) — ask user whether to add `dataExtractionRules`. | — |
| 13 | low | editor/.../ui/export/ExportApkDialog.kt:98 | `runner.availableAbis` (lazy, opens the editor's own APK as a ZipFile) is first evaluated on the main thread during composition: a few ms of jank once per process. | no: an async version would flash "ABI missing" warnings; left as is. | — |
| 14 | low | editor/.../ui/projects/ProjectZipUi.kt rememberProjectZipExporter | The zip export runs in `appScope` but captures the Activity `context`/`resources` → Activity kept alive for the duration of a long export after rotation. | no: temporary, and switching to app resources would lose AppCompat's per-app language before Android 13. | — |
| 16 | medium (latent UAF) | editor/.../collision/CollisionEditorState.kt:227-244, EngineBridge.kt collisionTrace* | (A4 auditor's item) `trace()` reads the raw trace handle before taking `collisionLock`; `releaseTrace()` frees it from another coroutine. Verified: today it is only safe by accident (both enqueue on the fair Mutex in main-thread order, so the close always queues behind a trace that already read the handle); any refactor (another dispatcher, `tryLock`, a second caller) turns it into a use-after-free. | yes: trace handles are `GuardedHandle`s too (`TraceOpen.handle: GuardedHandle?`); a trace after close answers "the trace is closed"; close frees once. Export: both the progress poll and Cancel go through the guard (#2). | `engine/GuardedHandleTest` |
| 17 | low (32-bit/ABI) | editor/build.gradle.kts defaultConfig | The editor APK had no `abiFilters`; AndroidX (graphics-path, datastore) adds `x86`/`x86_64` libs, so an x86 device with ARM translation (Chromebook, emulator) would install the x86 set, which has no libmurka.so → engine missing. | yes: `ndk { abiFilters += arm64-v8a, armeabi-v7a }` (same as player). Config verified by Gradle; the APK without x86 libs is verified only on the next assembleDebug (the one allowed run happened before this change). | — |
| 15 | low | ScenePreviewView/GameView onDetached/onDestroy | If the GL thread does not answer within 1 s/2 s, the native preview/player is not freed (GLSurfaceView drops queued events when its thread exits): a leak, not a UAF (the handle is never used again). | no: acceptable; documented. | — |

On the A4 question "engine panic in drawFrame → Java exception → :game crash": real before
this audit (GameView had no catch on the GL thread); fixed by #3 — any RuntimeException from
any native call stops the game with its message (editor runs: the error screen with "Back to
editor"; exported games: the error text), and the process keeps running until the user leaves.

Verification: `./gradlew :editor:testDebugUnitTest :editor:lintDebug` green (344+ tests, 0
failures; lint only pre-existing warnings plus `UsableSpace` hints and the expected
`ChromeOsAbiSupport` "missing x86_64" warning from #17 — the engine has no x86 build; x86
Chromebooks run the ARM libs translated). One `:editor:assembleDebug`
ran (with all agents' Rust changes at that time): OK; `zipalign -c -P 16` OK for every lib;
arm64 libmurka.so LOAD segments aligned 0x4000; both ABIs present.

#### Checked and found OK

- Manifests: editor `MainActivity`, `PlayerActivity` (`:game`), `InstallResultReceiver`,
  `FileProvider` are all `exported=false`; only the three launcher aliases are exported and
  MainActivity reads no Intent data. No INTERNET permission anywhere (no cleartext concern),
  editor only `REQUEST_INSTALL_PACKAGES`, player none. No WebView.
- FileProvider paths: only `cache/export/` (exported APK/AAB); grants are per-URI with
  `FLAG_GRANT_READ_URI_PERMISSION` + ClipData. Not too broad.
- PackageInstaller: mutable PendingIntent is explicit (`setPackage` + component) to a
  non-exported receiver; the `EXTRA_INTENT` it starts comes from the system only.
- Keys: `noBackupFilesDir/keys`, app-private; imported key copies capped at 1 MB and
  discarded when not confirmed; `keys.json` cannot point outside the folder. Passwords are
  `CharArray`s, wiped in every path (EngineBridge `finally`, `KeyPasswords.wipe`,
  `PasswordCache`), never logged, never in DataStore/Bundle (`rememberPasswordState` uses
  `remember`, not `rememberSaveable`; accessibility sees bullets). The default key's
  password "android" is public by design (like debug.keystore). No passwords in Gradle files;
  editor release has no signingConfig; template is `isDebuggable=false`, unsigned.
- Zip import: zip slip (`..`, absolute, drive letters, control chars, Android 14 ZipException),
  entry count cap, declared-size total vs free space, inflate past declared size (bomb),
  `.murka/` and signing keys skipped, `__MACOSX` junk; java.util.zip creates no symlinks;
  internal imports go to a fresh UUID folder (never another project).
- R8: player template minifies with player-core's consumer rule keeping `NativeBridge` and
  its natives (RegisterNatives by class name; libmurka.so makes no other Java up-calls
  besides `java/lang/RuntimeException`). Editor release has minify off.
- ABIs / 16 KB: player-core builds `arm64-v8a` + `armeabi-v7a` (editor ships both); player
  `abiFilters` both; `useLegacyPackaging=false` → uncompressed, 16 KB-aligned libs with
  AGP 9.5; arm64 linked with `-z max-page-size=16384` (engine/.cargo/config.toml, NDK r27);
  murka-export aligns libs to 16384 (`zip/mod.rs LIB_ALIGNMENT`). 32-bit needs no 16 KB.
- Threading: storage/JNI calls are on IO/Default; export runs in appScope; one export at a
  time; collision trace handle closes are serialized by a fair Mutex after pending traces.

#### Notes for the main assistant

- Files changed (all under android/):
  player-core/src/main/kotlin/com/kbs/murkaengine/player/core/PlayerActivity.kt,
  player-core/src/main/kotlin/com/kbs/murkaengine/player/core/GameView.kt,
  editor/src/main/kotlin/com/kbs/murkaengine/editor/engine/GuardedHandle.kt (new),
  editor/.../engine/EngineBridge.kt, editor/.../project/RunMirror.kt,
  editor/.../project/ProjectFiles.kt, editor/.../project/SafProjectStorage.kt,
  editor/.../project/ProjectRepository.kt, editor/.../export/ProjectZip.kt,
  editor/.../workspace/WorkspaceSession.kt, editor/.../ui/workspace/WorkspaceScreen.kt,
  editor/.../ui/projects/ProjectZipUi.kt, editor/.../ui/projects/CreateProjectScreen.kt,
  editor/.../ui/projects/ProjectSettingsScreen.kt, editor/.../ui/collision/CollisionDialogs.kt,
  editor/.../collision/CollisionEditorState.kt, editor/build.gradle.kts (abiFilters),
  editor/src/main/res/values{,-ru,-uk}/strings.xml (`msg_too_big`, `zip_import_files_exist`).
- New tests: editor/src/test/kotlin/com/kbs/murkaengine/editor/{player/RunExtrasTest.kt,
  engine/GuardedHandleTest.kt, project/StreamingCopyTest.kt, export/ProjectZipLimitsTest.kt}.
- docs/ARCHITECTURE.md §13 (line ~1014, run extras) could mention that the extras are only
  honored where PlayerActivity is not exported (architect's file, not changed).
- Phone check worth doing: an editor Run still works (extras trusted in `:game`), and an
  exported game started normally still runs (no extras).

### Part D: Build scripts, secrets, APK contents

| # | sev | where | problem | fixed? |
|---|-----|-------|---------|--------|
| 1 | low | .gitignore | *.pfx, *.pem, *.key, .env.* not ignored | yes |
| 2 | medium (release blocker for editor shipping) | android/editor/build.gradle.kts | editor `release` has no signingConfig (unsigned) and isMinifyEnabled=false | no — needs user decision (own key, from env/local file, R8 yes/no) |
| 3 | low / decision | player template manifest | allowBackup=true → game saves extractable via adb backup | no — user decision |
| 4 | info | editor APK | AndroidX x86/x86_64 tiny .so included | no — optional abiFilters |

Checked OK: build.rs (box2d-sys, i18n) offline, OUT_DIR only; tools/*.sh safe; wrapper sha256 + https;
pinned versions; google()+mavenCentral() only, FAIL_ON_PROJECT_REPOS; cargo-ndk exec fixed args;
PackGame skips key files. gitleaks git: 26 commits, no leaks; gitleaks dir: no leaks. No key files ever
in history; only test string "BEGIN PRIVATE KEY" in murka-export/tests/keys.rs (negative test); test
keystores generated at test time. Author email only in commit metadata. Template APK inside editor is
byte-identical to built template: no .so, no keys, only engine NOTICES/font/OFL. Both ABIs present in
editor APK, stripped, uncompressed, 16 KB aligned (zipalign -P 16 OK). Editor manifest: allowBackup=false,
internal components exported=false, only REQUEST_INSTALL_PACKAGES. Debug key never used for exports.

## CodeQL 2.27.6 (security-extended suites)

Databases: Rust (engine/, 1.5 h), C (murka-box2d-sys, build-mode none), Java/Kotlin (android/,
traced `compileDebugKotlin` of player-core, player, editor; Kotlin extractor 2.4.20 for KGP 2.4.21).
All 277 results were triaged; none is a real problem in shipped code.

| Rule (count) | Where | Verdict |
|--------------|-------|---------|
| rust/hard-coded-cryptographic-value (90) | 59 in `tests/`, 31 in `#[cfg(test)]` modules of murka-export/murka-android/murka-cli; one in real code: `murka-cli/src/export.rs:53` `DEBUG_PASSWORD = "android"` | Test passwords. "android" is the Android SDK debug key's public, standard password, used only for debug-key exports by design |
| rust/cleartext-logging (56) | 50 in tests; murka-export `keys/{jks,pkcs12}.rs` (cfg(test)) and murka-cli `export.rs:728,756` | False positive: `wrong_password()` is a fixed translated message, it never contains the password |
| rust/weak-cryptographic-algorithm (3) | murka-export `keys/pbe.rs:240-245` (3DES, RC2) | Read-only support for old Android Studio keystores (A3 #19). New keys use AES-256-CBC + PBKDF2-SHA256 |
| cpp/suspicious-pointer-scaling (24) | vendored Box2D `contact_solver_wide.inl` | Upstream's intentional SIMD transpose of `b2ManifoldPoint` floats; not our code, unchanged upstream |
| cpp/world-writable-file-creation (2) | Box2D `b2World_DumpMemoryStats`, recording save | Never called by MurkaEngine (only in bindings.rs); Android apps cannot write there anyway |
| cpp/offset-use-before-range-check (1) | Box2D `recording.c:247` | Recording is never used; the string is NUL-terminated |
| java/android/backup-enabled (1) | player template manifest `allowBackup=true` | Decision 105a: keep, so game saves move to a new phone |

## Stability tests (2026-12-12)

Release `murka` binary, headless, `--no-timeout`; max RSS from zsh `time`.

| Game | 3 600 frames | 36 000 frames (10 min of game time) |
|------|--------------|--------------------------------------|
| examples/catgame | 19.1 MB | 19.2 MB |
| examples/platformer | 21.5 MB | 21.1 MB |
| examples/hello | 20.0 MB | 20.1 MB |
| tests/projects/scene-switch | 9.2 MB | 9.3 MB |
| tests/projects/collision | 9.9 MB | 10.0 MB |
| stress script: every frame creates and destroys 30 dynamic bodies + 30 texts, builds 200 fresh maps | 18.8 MB | 19.1 MB (1.08 M bodies/texts, 7.2 M maps; 19.4 s) |

No errors, no growth: no leak in the scene tree, physics bodies, text or the GC. Plus A1's ~230
hostile scripts (normal and GC-stress mode) and the regression tests of every part.

## Decisions (answers 102–106, 2026-12-12: "все ⭐")

- 102a: `deny.toml` ignores RUSTSEC-2026-0192 (ttf-parser) with a reason; `cargo deny --locked
  check` is now a step of `tools/check.sh`. Re-evaluate `skrifa` after 1.0.
- 103a: Cargo.lock: pin-project-lite 0.2.19, crypto-bigint 0.7.12, serde/serde_core/serde_derive
  1.0.230 (source diffs reviewed: bug fixes only). No Rust version problem: other locked crates
  already need 1.89.
- 104a: editor release signing from `~/.gradle/gradle.properties` (`murka.release.*`, key file
  outside the repo), v2 + v3 signatures, R8 + resource shrinking on (`proguard-rules.pro`).
  `-Pmurka.release.idSuffix=.r8test` builds a copy that installs next to the editor (the
  FileProvider authority now follows the package name).
- 105a: keep `allowBackup=true` in games (saves move to a new phone); editor keys stay in
  `noBackupFilesDir`.
- 106a: Gradle wrapper regenerated for 9.9.2; jar sha256 matches services.gradle.org.

## Not fixed

None of these is critical or high in code that ships. The only critical/high ratings are in
build-time jars (C5), with the justification given there.

| From | Severity | What | Why it stays |
|------|----------|------|--------------|
| C5 | critical/high (build-time only) | bouncycastle 1.80.2, guava, jose4j, jdom2, commons-lang3 inside AGP 9.5.3's build classpath | They never reach an APK. The build reads only our own inputs, and AGP 9.5.3 is the latest stable. Re-check when AGP updates |
| C1 | low | `ttf-parser` 0.25.1 unmaintained (RUSTSEC-2026-0192), no fixed version | Documented ignore in deny.toml (102a). `forbid(unsafe_code)`: a hostile font can at worst panic, and panics are caught |
| D3, B12 | low | template `allowBackup=true` (game saves in backups); editor has no `dataExtractionRules` (device-to-device transfer of projects; keys are in `noBackupFilesDir` and never transferred) | Kept on purpose (105a) |
| A1 6–7 | low | one huge native string operation cannot be interrupted midway; memory amplification within the documented limits | By design (murkapl.md §25). Only the `:game` process is affected |
| A2 12–14 | low | linear `$name` lookups, linear `SaveStore`, infallible alloc in `downscale` | Performance only, or needs API changes in other crates |
| A3 16–20 | low/info | CLI `--keystore` read unbounded; `--out` may name the key file; `aab-check` total memory; legacy keystore algorithms accepted | Desktop-only tools / needed to read old Android Studio keystores |
| A4 5 (rest), 13, 15 | low | a `Body` handle of a dropped world whose slot is reused still passes; AAudio non-disconnect errors only log | Full fix needs a world generation in `Body`; AAudio restart is on resume |
| B 13–15 | low | ABI list read once on the main thread; zip export holds the Activity; native preview leaks if the GL thread is stuck at teardown | Minor; no crash or data loss |
| C6 | info | Sora editor snippet engine can run `sh` | Not reachable: autocomplete and snippets are off. Never feed project text to snippets |

## Fixed by the main assistant

- `--locked` for every cargo build/test in `engine/tools/check.sh` and in the cargo-ndk Gradle
  task (C7), and `cargo deny --locked check` as a check.sh step (102a).
- About screen and ARCHITECTURE §17 no longer list `glam`/`indexmap` (C8).
- A2's FIFO and symlink-loop tests now delete their temp folders (a leftover FIFO hung another
  crate's test).
- One clippy lint in a new audit test.

## After the release (2026-12-12)

- **Google Play Protect blocked the released APK as "Harmful app".** Cause, found with test builds
  that differ in one thing: `REQUEST_INSTALL_PACKAGES`. It was not the signing key, R8, the build
  type or the package name; M15.1 was blocked too. The audit had listed the permission as OK (it is
  not a vulnerability) and earlier versions were installed through adb, so the warning was never
  seen. The Install button, `ApkInstaller`, `InstallResultReceiver` and the permission were removed
  (question 107a; `docs/export.md` §13.4).
- The release key was replaced the same day; updates are signed with the new key.
