# PART C: third-party dependency audit (MurkaEngine 1.0 pre-release)

This was a review only. No code, lock file, Gradle or Cargo changes were made, and no git state was touched.
Everything that would change the repository is listed under "Recommendations" and marked **needs user OK**.

Inputs: `engine/Cargo.lock` (286 packages: 11 ours + 275 from crates.io), `android/*/build.gradle.kts`
(AGP 9.5.3, KGP 2.4.21, Compose compiler plugin 2.4.21), the Gradle wrapper (9.9.2), the vendored Box2D in
`engine/crates/murka-box2d-sys/vendor/box2d`, and the assets in `engine/assets`, `engine/examples` and `engine/tests/projects`.

Tools used (all read-only): `cargo metadata --locked --offline`, `cargo tree` (per target), `cargo audit` 0.23,
`cargo deny` 0.22.3 (repo `deny.toml` + a temporary copy with an explicit `[advisories]` section in the
scratchpad), `osv-scanner` 2.7.1, the OSV `querybatch` API (275 crates + 257 Maven artifacts),
the crates.io API (User-Agent "dep-audit"), `gh api` (stars, commits, releases), `./gradlew ... dependencies /
buildEnvironment --offline -q`, and `javap` on the Sora editor classes.

## Summary table (findings)

| # | severity | file:line | problem | fixed? | test |
|---|----------|-----------|---------|--------|------|
| C1 | low | engine/Cargo.lock:162 (`ttf-parser 0.25.1`) | **RUSTSEC-2026-0192, unmaintained** (2026-06-28). It is used directly by murka-core (GPOS kerning) and by `fontdue` 0.9.5, and it parses untrusted TTF files on Android. There is no fixed version. Its upstream recommends `skrifa`. The risk is reduced because the crate has `#![forbid(unsafe_code)]`: the worst case is a panic or DoS, not memory corruption. `cargo deny check` **fails** on it (advisories FAILED). | no, needs user OK (dependency change or an explicit advisory ignore) | - |
| C2 | low | engine/Cargo.lock:107 (`pin-project-lite 0.2.18`) | **Yanked** on crates.io. Every version below 0.2.19 was yanked for macro soundness bugs (the crate accepted `PinnedDrop` + `project_replace` and similar). It is used only by `tracing` ← `winit`, so only the **desktop** `murka` binary has it. Android does not. | no, needs user OK (`cargo update -p pin-project-lite`, lock-only) | - |
| C3 | info | engine/Cargo.lock (`serde`/`serde_core`/`serde_derive 1.0.229`) | Yanked, but **lock only**: they are never built for any target. `cargo tree --target all` cannot reach them; they are optional features of `smol_str`/`serdect`/`ahash` that are left off. | no, needs user OK (`cargo update -p serde`, lock-only, cosmetic) | - |
| C4 | low | engine/Cargo.lock (`crypto-bigint 0.7.11`) | 0.7.12 (2026-12-06) has a "Security" changelog entry: constant-time fix for a modulus-1 edge case in `BoxedMontyParams::new`. RSA moduli are never 1, and signing runs locally on the device, so this has no practical impact. OSV/RustSec have no entry for it. | no, needs user OK (`cargo update -p crypto-bigint`) | - |
| C5 | low | android/build.gradle.kts:11 (AGP 9.5.3 build classpath) | OSV hits in **build-time only** jars that AGP pulls in. None of them ships in any APK: bcprov/bcpkix 1.80.2 (GHSA-9pwp-9qqc-pr26 CRITICAL name-constraints bypass, GHSA-qp49-qgx5-5m26 HIGH, GHSA-wg6q-6289-32hp MODERATE), guava 33.4.0-jre (GHSA-xxph-c9ww-hj94 HIGH, deserialization), jose4j 0.9.5 (GHSA-3677-xxcr-wjqv HIGH, JWE DoS), jdom2 2.0.6 (GHSA-2363-cqg2-863c HIGH, XXE), commons-lang3 3.16.0 (GHSA-j288-q9x7-2f5v MODERATE). The build only processes our own inputs, so this cannot be exploited in practice. AGP 9.5.3 is already the latest stable (9.6 is alpha). | no, needs user OK (wait for AGP, or force versions via `buildscript` constraints) | - |
| C6 | info / latent | Sora editor 0.24.7 `widget/snippet/SnippetController.kt:285` | Sora's snippet engine runs `Runtime.getRuntime().exec("sh")` for TextMate-style *interpolated shell* snippet items. MurkaEngine **cannot reach it today**: `MurkaLanguage.requireAutoComplete` is empty, `EditorAutoCompletion` is disabled (CodeEditorView.kt:142), and nothing calls `startSnippet`. If snippet completion is ever added, snippet text must never come from project files, because project files can come from strangers. | n/a (not reachable); note for the future | - |
| C7 | low | android/player-core/build.gradle.kts:96-97, engine/tools/check.sh | `cargo ndk ... build` and check.sh run cargo **without `--locked`**, and check.sh does not run `cargo deny`/`cargo audit`. A changed manifest could therefore update Cargo.lock without anyone noticing. | no, needs user OK | - |
| C8 | low (docs) | android/editor/.../about/AboutScreen.kt:67,71; docs/ARCHITECTURE.md §17 table | The About screen and the ARCHITECTURE §17 table list **`glam`** (not in Cargo.lock at all) and **`indexmap`** (only in the desktop tree through winit/toml, not in libmurka.so) as engine components. `log` is listed as a direct dependency, but it is only transitive. `engine/assets/NOTICES.txt` is **correct**: it matches the 80 crates linked into libmurka.so exactly (the 5 missing are build-time proc-macro crates). | no, needs user OK (text-only edit) | - |
| C9 | info | android/gradle/wrapper/gradle-wrapper.jar | The wrapper jar sha256 `81a82aae…ae45f` is **not** the 9.9.2 jar, but it **is the official Gradle 8.13 wrapper jar** (verified against services.gradle.org checksums). It is authentic, just stale. The distribution zip pinned by `distributionSha256Sum` **matches** the official 9.9.2 sha256. | no, needs user OK (optional `./gradlew wrapper`) | - |

No malicious code, network access, credential reading, download-and-execute, or obfuscated payload was found
in any dependency that is built (Rust build scripts, proc macros, small crates, Maven runtime AARs/JARs).
All 275 cached `.crate` files match the Cargo.lock checksums. All 145 crates that are actually built have
extracted sources byte-identical to their `.crate` archives (no locally tampered registry sources). Vendored
Box2D is byte-identical to upstream v3.2.0 except the documented one-hunk backport, which matches upstream
commit dd8bd3fb.

Licenses: every Rust crate that is built is under an allowlisted license (`cargo deny check licenses`: ok). The editor
APK's Maven runtime deps are Apache-2.0, plus MIT (MaterialKolor), BSD-3-Clause (protobuf-lite inside
datastore) and **LGPL-2.1** (Sora editor; GitHub says LGPL-2.1, its POM says "LGPL v2.1"; LGPL-2.1 allows
conversion to GPL-2.0+, so it is GPLv3-compatible). Build-time only: EPL-1.0 (junit, tests only), MPL-1.1
(juniversalchardet), EDL-1.0, and the Bouncy Castle licence (MIT-style). None of these ships, so none affects GPLv3 distribution.

## Raw tool outputs

### `cd engine && cargo audit` (full)

```
    Fetching advisory database from `https://github.com/RustSec/advisory-db.git`
      Loaded 1641 security advisories (from ~/.cargo/advisory-db)
    Updating crates.io index
    Scanning Cargo.lock for vulnerabilities (286 crate dependencies)
Crate:     ttf-parser
Version:   0.25.1
Warning:   unmaintained
Title:     `ttf-parser` is unmaintained
Date:      2026-06-28
ID:        RUSTSEC-2026-0192
URL:       https://rustsec.org/advisories/RUSTSEC-2026-0192
Solution:  No fixed upgrade is available!

Crate:     pin-project-lite
Version:   0.2.18
Warning:   yanked

Crate:     serde
Version:   1.0.229
Warning:   yanked

Crate:     serde_core
Version:   1.0.229
Warning:   yanked

Crate:     serde_derive
Version:   1.0.229
Warning:   yanked

warning: 5 allowed warnings found
```

### `cargo deny --manifest-path engine/Cargo.toml --config <scratchpad>/c_deny.toml check licenses advisories sources bans`

The temporary config is the repo `deny.toml` plus `[advisories] version = 2, yanked = "warn", unmaintained = "all"`. Running it with
the repo's own `deny.toml` gives the same result. Summary of the diagnostics (full 434-line output:
`(temporary audit file)`):

```
      1 error[unmaintained]: `ttf-parser` is unmaintained            (RUSTSEC-2026-0192)
      1 warning[yanked]: detected yanked crate (try `cargo update -p pin-project-lite`)
            pin-project-lite v0.2.18 <- tracing v0.1.44 <- winit v0.30.13 <- murka-cli
      1 warning[duplicate]: hashbrown (0.15.5 fontdue / 0.17.2)
      1 warning[duplicate]: jni-sys (0.3.1 winit-android, not built / 0.4.1)
      1 warning[duplicate]: linux-raw-sys, rustix (desktop)
      1 warning[duplicate]: miniz_oxide (0.8.9 png / 0.9.1 flate2), both in libmurka.so
      1 warning[duplicate]: syn (2 / 3), thiserror, thiserror-impl (1 / 2)
      2 warning[license-not-encountered]: BSL-1.0, CC0-1.0 (allowlisted but unused)
advisories FAILED, bans ok, licenses ok, sources ok
```

### `osv-scanner scan source -r .` (full)

```
Scanning dir .
Starting filesystem walk for root: /
Scanned engine/Cargo.lock file and found 286 packages
Scanned engine/crates/murka-box2d-sys/vendor/box2d file and found 0 packages
End status: 532 dirs visited, 4747 inodes visited, 2 Extract calls, 1.523019327s elapsed, 1.523019836s wall time

Total 1 package affected by 1 known vulnerability (0 Critical, 0 High, 0 Medium, 0 Low, 1 Unknown) from 1 ecosystem.
0 vulnerabilities can be fixed.

+-----------------------------------+------+-----------+------------+---------+---------------+-------------------+
| OSV URL                           | CVSS | ECOSYSTEM | PACKAGE    | VERSION | FIXED VERSION | SOURCE            |
+-----------------------------------+------+-----------+------------+---------+---------------+-------------------+
| https://osv.dev/RUSTSEC-2026-0192 |      | crates.io | ttf-parser | 0.25.1  | --            | engine/Cargo.lock |
+-----------------------------------+------+-----------+------------+---------+---------------+-------------------+
```

The Gradle project has no lock files, so osv-scanner did not see it. The Maven artifacts were queried via the OSV
`querybatch` API instead (below). Result for the 145 editor runtime artifacts, the 114 build-classpath artifacts and junit/hamcrest:
**0 hits in anything shipped**. The only hits are the 7 build-time ones in C5.

## Direct dependencies

"Android" means linked into libmurka.so (`cargo tree -p murka-android --target aarch64-linux-android` / `armv7-linux-androideabi`;
the two sets differ only by `cpufeatures`, which is arm64 only). "Desktop" means the `murka` CLI on x86_64 Linux.

### Rust (workspace `[workspace.dependencies]`)

| name | version | purpose | license | stars | built for Android? | vulns (OSV/RustSec) | verdict |
|------|---------|---------|---------|-------|--------------------|---------------------|---------|
| cc | 1.11.3 | build: compiles Box2D C | MIT OR Apache-2.0 | 2176 | build-time only (host) | none | OK (rust-lang owned; spawns the C compiler by design) |
| glow | 0.18.0 | GL ES 3.0 / GL 3.3 bindings | MIT OR Apache-2.0 OR Zlib | 1528 | yes | none | OK (latest) |
| symphonia | 0.6.1 (+8 sub-crates) | WAV/OGG/MP3 decoding | MPL-2.0 | 3516 | yes | none | OK (latest; all sub-crates `forbid(unsafe_code)`) |
| rtrb | 0.4.1 | SPSC ring buffers (audio) | MIT OR Apache-2.0 | 358 | yes | none | OK, reviewed (small repo) |
| cpal | 0.18.2 | desktop audio (ALSA) | Apache-2.0 | 4052 | no (desktop) | none | OK (latest) |
| png | 0.18.1 | PNG decode/encode | MIT OR Apache-2.0 | 534 | yes | none | OK (latest; `forbid(unsafe_code)`) |
| zune-jpeg | 0.5.15 | JPEG decode | MIT OR Apache-2.0 OR Zlib | 516 | yes | none | OK (latest stable; SIMD features off, so `forbid(unsafe_code)` applies) |
| zune-core | 0.5.3 | zune-jpeg options/types | MIT OR Apache-2.0 OR Zlib | 516 | yes | none | OK (0.5.4 exists, minor) |
| fontdue | 0.9.5 | TTF rasterizer | MIT OR Apache-2.0 OR Zlib | 1727 | yes | none (depends on unmaintained ttf-parser) | OK (latest) |
| ttf-parser | 0.25.1 | GPOS kerning (+ via fontdue) | MIT OR Apache-2.0 | 801 | yes | **RUSTSEC-2026-0192 unmaintained** | ACCEPT for 1.0 with a deny.toml ignore + plan (C1) |
| winit | 0.30.13 | desktop window/input | Apache-2.0 | 6338 | no (desktop) | none (pulls yanked pin-project-lite) | OK (latest stable; 0.31 is beta) |
| glutin | 0.32.3 | desktop GL context | Apache-2.0 | 2092 | no | none | OK (latest) |
| glutin-winit | 0.5.0 | glue | MIT | 2092 | no | none | OK (latest) |
| raw-window-handle | 0.6.2 | window handle glue | MIT OR Apache-2.0 OR Zlib | 445 | no | none | OK (latest) |
| jni-sys | 0.4.1 (+ jni-sys-macros proc macro) | raw JNI | MIT OR Apache-2.0 | 68 | yes (Android only) | none | OK, reviewed (small repo; proc macro read) |
| libc | 0.2.191 | dlopen/dlsym, syscalls | MIT OR Apache-2.0 | 2655 | yes | none | OK (latest) |
| rsa | 0.10.0 | APK signing, keygen | MIT OR Apache-2.0 | 680 | yes | none (RUSTSEC-2023-0071 fixed in 0.10) | OK |
| sha2 / sha1 | 0.11.3 / 0.11.0 | digests | MIT OR Apache-2.0 | 2456 | yes | none | OK (latest) |
| hmac | 0.13.0 | PKCS#12 MAC | MIT OR Apache-2.0 | 384 | yes | none | OK (RustCrypto org) |
| pbkdf2 | 0.13.0 | PBES2 | MIT OR Apache-2.0 | 928 | yes | none | OK |
| aes / cbc | 0.9.4 / 0.2.1 | PBES2 AES-CBC | MIT OR Apache-2.0 | 790 / 99 | yes | none | OK (RustCrypto org) |
| des / rc2 | 0.9.0 | legacy PKCS#12 | MIT OR Apache-2.0 | 790 | yes | none | OK (RustCrypto org) |
| getrandom | 0.4.3 | OS randomness | MIT OR Apache-2.0 | 608 | yes | none | OK (0.4.4 adds only new platforms) |
| zeroize | 1.9.2 | wipe secrets | Apache-2.0 OR MIT | 700 | yes | none | OK (latest) |
| flate2 | 1.1.11 | APK deflate | MIT OR Apache-2.0 | 1138 | yes | none | OK (latest; rust backend miniz_oxide) |
| crc32fast | 1.5.6 | CRC-32 | MIT OR Apache-2.0 | 348 | yes | none | OK, reviewed (lots of new SIMD code in Nov 2026, see below) |

### Vendored / non-Rust

| name | version | purpose | license | stars | in Android? | vulns | verdict |
|------|---------|---------|---------|-------|-------------|-------|---------|
| Box2D (C, vendored) | v3.2.0 (commit 178495ba) + backport of dd8bd3fb | physics | MIT | 10554 | yes (libmurka.so) | none known (OSV: no entries) | OK: identical to upstream apart from the documented patch |
| Noto Sans Regular (font data) | (LGC, 2022 Noto Project) | default font | SIL OFL 1.1 (`engine/assets/fonts/OFL.txt` shipped next to it) | n/a | yes (assets/engine/) | n/a | OK |
| Gradle wrapper | 9.9.2 (dist sha256 pinned and matching) | build | Apache-2.0 | n/a | no | n/a | see section |

### Android / Gradle

| name | version | purpose | license | stars | in APK? | vulns | verdict |
|------|---------|---------|---------|-------|---------|-------|---------|
| Android Gradle Plugin (`com.android.application`/`library`) | 9.5.3 | build | Apache-2.0 | n/a (Google) | no | its transitive build jars: C5 | OK (latest stable) |
| kotlin-gradle-plugin | 2.4.21 | Kotlin build | Apache-2.0 | 53793 | no | none | OK (2.5.0 exists; optional) |
| org.jetbrains.kotlin.plugin.compose | 2.4.21 | Compose compiler | Apache-2.0 | (Kotlin) | no | none | OK |
| io.github.rosemoe:editor (Sora) | 0.24.7 | code editor widget | LGPL-2.1 | 1478 | editor | none | OK (latest); C6 note |
| com.materialkolor:material-color-utilities | 6.1.0 | dynamic color scheme | MIT (upstream Apache-2.0) | 986 | editor | none | OK, reviewed (small repo, pure code, no risky APIs) |
| androidx.compose BOM | 2026.12.00 (ui 1.13.1, material3 1.5.0) | UI | Apache-2.0 | (Google) | editor | none | OK |
| androidx.activity:activity-compose | 1.13.0 | | Apache-2.0 | (Google) | editor | none | OK |
| androidx.appcompat:appcompat | 1.8.0 | per-app locales | Apache-2.0 | (Google) | editor | none | OK |
| androidx.lifecycle:*-compose | 2.11.1 | | Apache-2.0 | (Google) | editor | none | OK |
| androidx.navigation3 | 1.2.2 | | Apache-2.0 | (Google) | editor | none | OK |
| androidx.datastore:datastore-preferences | 1.3.0 | settings | Apache-2.0 (+BSD-3 protobuf-lite) | (Google) | editor | none | OK (ships small native libdatastore_shared_counter.so, Google) |
| kotlin-stdlib | 2.4.21 | | Apache-2.0 | 53793 | editor + player template | none | OK (in NOTICES) |
| junit:junit | 4.13.2 (+ hamcrest-core 1.3) | unit tests | EPL-1.0 / BSD-3 | 8504 | no (tests) | none (CVE-2020-15250 fixed in 4.13.1) | OK |

Notable transitive editor runtime artifacts: okio 3.17.0 (Square, 9051★), kotlinx-coroutines 1.9.0,
kotlinx-serialization-core 1.7.3, atomicfu 0.28.0, poko-annotations 0.23.2 (433★, annotations only, empty of
logic), jspecify 1.0.0, org.jetbrains:annotations 23.0.0, guava listenablefuture 1.0. The player template
APK runtime is only `kotlin-stdlib 2.4.21` + `org.jetbrains:annotations 13.0`.

## Rust: what is actually built

- Cargo.lock: 275 third-party packages. **145 are built** for x86_64-linux, aarch64-android and armv7-android combined.
  113 are only in the tree for other targets (Windows/macOS/iOS/wasm/redox/UEFI, and winit's Android backend,
  which we never build because winit is desktop-only). 17 are lock-only and never built.
- **libmurka.so (Android)**: 84 packages on arm64 and 83 on armv7, of which 5 are build-time (cc, find-msvc-tools, shlex,
  autocfg) or proc-macro (jni-sys-macros + syn 2/quote/proc-macro2/unicode-ident). 79-80 crates are linked,
  and that list exactly matches `engine/assets/NOTICES.txt`.
- Desktop `murka`: 143 packages.
- Build scripts that run (25): ahash, alsa-sys, cpal, crc32fast, getrandom, glutin, glutin-winit,
  glutin_egl_sys, glutin_glx_sys, khronos_api, libc, libm, num-traits, proc-macro2, quote, rustix 0.38 & 1.1,
  smithay-client-toolkit, thiserror 1, wayland-backend, wayland-client, wayland-sys, winit, x11-dl, zerocopy.
  On Android only cc (host), libc, libm, num-traits, crc32fast, getrandom, proc-macro2, quote run.
- Proc macros that run: jni-sys-macros (Android), thiserror-impl 1, wayland-scanner (desktop).

## Small repos / code reviewed

Method: (1) I read every build script that runs. (2) I scanned the full source of all 145 built crates with a
pattern scanner (process spawning, sockets/URLs, `link_section`/`.init_array` constructors, reads of
HOME/SSH/AWS/token env vars, `.ssh`/`id_rsa`/`/etc/passwd`/`.netrc` paths, long base64/hex blobs, file
writes/removals, dlopen). Tests, benches and examples were excluded. (3) I followed up every hit by hand. (4) I verified
checksums and source integrity.

Build scripts (all read; all benign):
- ahash, getrandom, cpal, libm, num-traits, glutin*, winit, smithay-client-toolkit, wayland-client/-backend: only
  `cargo:` cfg flags; wayland-backend compiles its own `log_shim.c` with cc, but only when the `log` feature is on.
- crc32fast, quote, proc-macro2, thiserror, rustix, zerocopy, libc: run `$RUSTC --version` or compile a
  probe file in `OUT_DIR` (standard rustc probes). libc also runs `freebsd-version`/`emcc` on those targets only.
- alsa-sys, wayland-sys, x11-dl: `pkg-config` probes (x11-dl writes `config.rs` into `OUT_DIR`; wayland-sys
  returns early with `dlopen`).
- glutin_egl_sys, glutin_glx_sys, khronos_api: generate GL/EGL bindings into `OUT_DIR` from bundled XML.
- Our own `murka-box2d-sys/build.rs`: cc only, sources from `vendor/`, no network.

Scanner hits followed up, all benign: gethostname (`Command::new("uname")` only in `#[cfg(test)]`), wayland-scanner
(`rustfmt` only in `#[cfg(test)]`), xcursor (`env::var("HOME")` to find cursor themes, desktop), base64ct
(an `id_ed25519` string in test vectors), rsa/crypto-bigint (long hex constants in docs/tests), der (`fs::write`
in the optional PEM/DER document API, which we do not call), log/calloop (`std::net` types in docs/impls),
"fork" hits were `ParseStream::fork`/`rng.fork`, "ctor" hits were `uninit_array` names or a Windows-only
`.CRT$XCU` in winit (not built on Linux).

Small or individually maintained crates reviewed by hand (size, unsafe count, dependencies, recent history):
- **Android-linked:** core_maths 0.1.1 (7★, 1.2k lines, 0 unsafe, a libm wrapper), extended 0.1.0 (10★, 315
  lines, 0 unsafe, 80-bit float parsing for symphonia; 0.2.1 exists but symphonia pins 0.1), adler2 2.0.1 (14★),
  simd-adler32 0.3.10 (52★, SIMD unsafe in expected places), foldhash 0.1.5, allocator-api2 0.2.22,
  equivalent 1.0.3 (119 lines), rtrb 0.4.1 (358★, mgeier; recent commits only benchmarks/CI), crypto-primes 0.7.2
  (35★, entropyxyz/RustCrypto-adjacent, 0 unsafe), jni-sys 0.4.1 + jni-sys-macros 0.4.1 (68★, jni-rs org;
  the 195-line proc macro only rewrites struct fields into a versioned union with syn/quote, no I/O), typenum,
  shlex 2.0.1 (new owner fenhl published 2.0.0/2.0.1 in 2026-05; the code is a small tokenizer, build-time only through cc),
  fdeflate, zune-jpeg/zune-core (single maintainer etemesi254, compiled without SIMD so `forbid(unsafe_code)`
  applies).
- **crc32fast 1.5.6** (348★): 1.5.3 to 1.5.6 shipped in Oct-Nov 2026 with new aarch64 PMULL and x86 kernels written by
  new contributors (ptweezy, devonjonte). I read `src/specialized/aarch64.rs` in full: the slicing is bounds-checked (`a[..16]`
  before `vld1q_u8`), feature detection uses `is_aarch64_feature_detected!`, there is no I/O, and nothing is suspicious. Upstream
  then guarded the PMULL kernel to little-endian (2026-12-02, unreleased), which does not matter for us.
- **Desktop-only:** as-raw-xcb-connection (1★, 109 lines, psychon/x11rb author), gethostname (codeberg),
  xkbcommon-dl, xkeysym, xcursor, wayland-csd-frame, calloop-wayland-source, cursor-icon, dlib, plain,
  scoped-tls, downcast-rs, smol_str (archived repo), alsa/alsa-sys, x11-dl. These are rust-windowing/Smithay
  ecosystem crates, all small, with no hits beyond dlopen of system libraries (expected).
- Archived upstream repos (still fine to use): rust-lang/cfg-if, rust-lang-nursery/lazy-static.rs (both
  rust-lang-owned, finished crates), rust-analyzer/smol_str (desktop), miklelappo/android-properties (not built).
  hermit-os/hermit-rs is not built.
- **Maven:** MaterialKolor 6.1.0 (986★): its classes contain no socket/URL/process/classloader/loadLibrary
  references. Poko annotations: trivial. Sora 0.24.7: `javap` over all 513 classes found **one** `Runtime.exec`
  (C6; snippets, which we cannot reach) and no `java/net`, DexClassLoader or `loadLibrary`. Natives in the editor APK come only
  from Google AndroidX (datastore shared counter, graphics-path, compose inspector).
- Gradle plugins: only the official AGP / KGP / Compose plugins from google()/mavenCentral(). There are no third-party
  plugins, and `RepositoriesMode.FAIL_ON_PROJECT_REPOS` is set. Our own build logic (player-core `CargoNdkBuild`,
  `PackEngineAssets`, player `PackGame`/`AabKit`, editor `PlayerTemplateAsset`) runs only `cargo` from
  `~/.cargo/bin` or PATH and copies files inside the repo.

Integrity:
- All 275 `~/.cargo/registry/cache/.../*.crate` sha256 values equal the Cargo.lock checksums.
- All 145 built crates: their extracted `~/.cargo/registry/src` files are byte-identical to the `.crate` contents, with no
  extra files.
- `[sources]` in deny.toml: only crates.io; there are no git dependencies (`cargo deny check sources`: ok).

Version history / maintainers (crates.io owners + publishers checked for all direct crates and ~70
transitive crates): no surprising new owners on the crates we link. Several RustCrypto/rust-lang crates now publish
through trusted publishing (publisher shown as "?"), which is expected. rtrb published 0.3.6 and 0.4.1 the same day, both from
the maintainer's CI. No version we use is yanked except pin-project-lite and serde (C2, C3).

## Box2D (vendored)

- `vendor/box2d/VERSION`: v3.2.0, commit 178495ba. `gh api repos/erincatto/box2d/git/ref/tags/v3.2.0`
  confirms that the tag points to that commit.
- I downloaded the upstream tarball into the scratchpad (sha256 `ffec747b…7180d`) and diffed it. `include/` is identical, `LICENSE` is
  identical, and every vendored `src/*.c|h|inl` is identical **except `src/physics_world.c`**. The only difference is one
  hunk in `b2CollideTask`: `bool hadTimeOfImpact = …` and `( hadTimeOfImpact == false || wasTouching ) &&` added to the
  recycling condition, plus a MurkaEngine comment. This equals the `physics_world.c` part of upstream
  dd8bd3fb ("Chain builder (#1129)", 2026-10-30) line for line. There are **no non-upstream code changes**. Upstream files that
  were not vendored: CMakeLists.txt, box2d.natvis, box2d.pc.in.
- Upstream since v3.2.0: 9 commits ("Bug fixes (#1137)" ported from Box3D, "Bugs (#1139)" with a
  `test_invalid_input.c`, the joint/scatter/buoyancy features). None is marked as a security fix. Consider a rebase on the next tagged
  release (v3.3) after 1.0.

## Gradle wrapper

- `gradle-wrapper.properties`: `distributionUrl` gradle-9.9.2-bin.zip and `distributionSha256Sum`
  `971fcd71…c76b`. This **equals** the official `https://services.gradle.org/distributions/gradle-9.9.2-bin.zip.sha256`.
  `validateDistributionUrl=true`. The latest Gradle is 9.9.4.
- `gradle-wrapper.jar` sha256 `81a82aaea5abcc8ff68b3dfcb58b3c3c429378efd98e7433460610fecd7ae45f` (43705
  bytes, committed in M7 752f8db). This is not the official 9.9.2 wrapper jar (`621008af…cdaf8`). The jar's manifest has
  no version. I compared it against the official `wrapperChecksumUrl` of 137 Gradle releases (8.1x and 9.x). It **matches the official wrapper jar of Gradle 8.13** (and of the 8.13-rc / 8.14-milestone builds). The jar is authentic and not tampered with. It is just older than 9.9.2, which is normal when the wrapper task was not re-run after a version bump. Gradle 9.x wrapper jars differ only in launcher code, and the distribution itself is verified by `distributionSha256Sum`.

## Assets and other copied-in code

- `engine/assets/fonts/NotoSans-Regular.ttf` + `OFL.txt` (Copyright 2022 The Noto Project Authors, OFL 1.1).
  Both are shipped together into `assets/engine/`, and PackEngineAssets refuses to build without OFL.txt.
- `engine/assets/NOTICES.txt` (2248 lines) lists Box2D, Kotlin stdlib, JetBrains annotations, the xi-unicode/libm
  parts inside fontdue, and all 80 linked crates with their license texts. It is accurate.
- Example and test assets (catgame pictures/sounds, platformer sounds/music, test PNG/JPEG/WAV/OGG/MP3, export
  fixtures) are **generated by our own scripts** (`engine/tools/gen-catgame-assets.py`,
  `gen-platformer-sounds.py`, `murka-audio/tests/fixtures/gen_tones.py`, `gen-export-fixtures.sh`), so they are our own work.
  `examples/hello/cat.png` (64x64, M6) has no metadata and no third-party credit, so I assume it is our own; **please confirm**.
- Editor icons: `res/drawable/ic_*.xml` carry "Material icon (Apache-2.0, Google)" headers and are listed in the
  About screen. Launcher icons (Saturn/Kitten/Volumetric) come from the user's own artwork (docs/editor-ui.md §92).
- There are no `third_party`/`vendor` directories other than Box2D, and no other copied-in source files with foreign copyright
  headers.
- Debug-build note: crypto-bigint 0.7.12 documents that its constant-time guarantees assume
  `debug-assertions = false`. The workspace `[profile.dev]` keeps debug assertions on for dependencies (opt-level 2),
  so key operations in a **debug** editor build are not guaranteed constant-time. Release builds are fine, and signing is
  local, so this is informational only.

## Recommendations (all **needs user OK**; none applied)

1. **ttf-parser (C1)**: for 1.0, add an explicit `[advisories]` section to `engine/deny.toml` with
   `ignore = [{ id = "RUSTSEC-2026-0192", reason = "no maintained drop-in; fontdue depends on it; forbid(unsafe_code)" }]`,
   so that `cargo deny check` passes and the decision is on record. After 1.0, evaluate `skrifa` for GPOS kerning,
   and watch fontdue for a move away from ttf-parser. If fontdue does not move, replacing it is a larger architectural change.
2. **Lock-only refresh**: `cd engine && cargo update -p pin-project-lite -p serde -p crypto-bigint`. This changes only
   Cargo.lock; pin-project-lite and serde are desktop-only or unused, and crypto-bigint is the 0.7.12 security patch. Re-run the tests afterwards.
   Optionally also pick up the patch releases zune-core 0.5.4, hybrid-array 0.4.16, ctutils 0.4.9, cpufeatures 0.3.2 and
   block-buffer 0.12.2 (all compatible semver patches).
3. **Lock enforcement (C7)**: add `--locked` to the `cargo ndk … build` args in
   `android/player-core/build.gradle.kts` and to the cargo calls in `engine/tools/check.sh`. Add
   `cargo deny check` (and/or `cargo audit`) to check.sh now that the tools are installed.
4. **About screen / ARCHITECTURE §17 (C8)**: remove `glam` and `indexmap` from the engine component list (or
   replace them with crates that are really linked, e.g. RustCrypto for export). Update the §17 table (it lists glam/indexmap/log as direct deps).
5. **AGP build-time CVEs (C5)**: there is no action for 1.0 (build-only, our own inputs). Re-check when AGP 9.6 is stable. Forcing
   bouncycastle 1.85 / guava 33.7.2 / jdom2 2.0.6.1 / jose4j 0.9.6 / commons-lang3 3.18+ through `buildscript`
   dependency constraints is possible, but could break AGP. I do not recommend it before 1.0.
6. **Sora snippets (C6)**: no change now. If autocomplete with snippets is ever enabled, build snippets only
   from built-in templates (never from project files), or reject `InterpolatedShellItem`.
7. **Gradle wrapper**: see the section above. Optionally run `./gradlew wrapper --gradle-version 9.9.2` (or 9.9.4) so that the
   committed jar is the current official one. That rewrites the jar and properties, which needs user OK.
8. Optional: KGP 2.5.0 is out (we use 2.4.21). No security reason to move before 1.0.

## Appendix A: all 275 crates.io packages (license, targets, stars, OSV)

"built for": Android + Linux / Android / Linux desktop / other targets only / lock only. The stars are those of the
source repo given in the crate's metadata; many crates share a repo (RustCrypto/*, rust-windowing/*, etc.).

| crate | version | license | built for | stars (repo) | OSV / RustSec |
|---|---|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Android + Linux | 14 (oyvindln/adler2) | none |
| aes | 0.9.4 | MIT OR Apache-2.0 | Android + Linux | 790 (RustCrypto/block-ciphers) | none |
| ahash | 0.8.14 | MIT OR Apache-2.0 | Linux desktop | 1353 (tkaitchuck/ahash) | none |
| allocator-api2 | 0.2.22 | MIT OR Apache-2.0 | Android + Linux | 94 (zakarumych/allocator-api2) | none |
| alsa | 0.11.0 | Apache-2.0/MIT | Linux desktop | 164 (diwic/alsa-rs) | none |
| alsa-sys | 0.4.0 | MIT | Linux desktop | 24 (diwic/alsa-sys) | none |
| android-activity | 0.6.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 412 (rust-mobile/android-activity) | none |
| android-properties | 0.2.2 | MIT | other targets only (Win/mac/wasm/…) | 2 (miklelappo/android-properties) | none |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | Linux desktop | 1 (psychon/as-raw-xcb-connection) | none |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 44 (smol-rs/atomic-waker) | none |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | Android + Linux | 115 (cuviper/autocfg) | none |
| base16ct | 1.0.0 | Apache-2.0 OR MIT | lock only (never built) | 353 (RustCrypto/formats) | none |
| base64ct | 1.8.3 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| bitflags | 1.3.2 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 1360 (bitflags/bitflags) | none |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | Android + Linux | 1360 (bitflags/bitflags) | none |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 | Android + Linux | 700 (RustCrypto/utils) | none |
| block-padding | 0.4.2 | MIT OR Apache-2.0 | Android + Linux | 700 (RustCrypto/utils) | none |
| block2 | 0.5.1 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| block2 | 0.6.2 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 2405 (fitzgen/bumpalo) | none |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Android + Linux | 1097 (Lokathor/bytemuck) | none |
| bytes | 1.12.2 | MIT | other targets only (Win/mac/wasm/…) | 2436 (tokio-rs/bytes) | none |
| calloop | 0.13.0 | MIT | Linux desktop | 298 (Smithay/calloop) | none |
| calloop-wayland-source | 0.3.0 | MIT | Linux desktop | 8 (smithay/calloop-wayland-source) | none |
| cbc | 0.2.1 | MIT OR Apache-2.0 | Android + Linux | 99 (RustCrypto/block-modes) | none |
| cc | 1.11.3 | MIT OR Apache-2.0 | Android + Linux | 2176 (rust-lang/cc-rs) | none |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | Android + Linux | 647 (rust-lang/cfg-if) | none |
| cfg_aliases | 0.2.2 | MIT | Linux desktop | 105 (katharostech/cfg_aliases) | none |
| cgl | 0.3.2 | MIT / Apache-2.0 | other targets only (Win/mac/wasm/…) | 6 (servo/cgl-rs) | none |
| cipher | 0.5.2 | MIT OR Apache-2.0 | Android + Linux | 765 (RustCrypto/traits) | none |
| cmov | 0.5.4 | Apache-2.0 OR MIT | Android + Linux | 700 (RustCrypto/utils) | none |
| combine | 4.6.9 | MIT | other targets only (Win/mac/wasm/…) | 1374 (Marwes/combine) | none |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 303 (smol-rs/concurrent-queue) | none |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1308 (servo/core-foundation-rs) | none |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1308 (servo/core-foundation-rs) | none |
| core-graphics | 0.23.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1308 (servo/core-foundation-rs) | none |
| core-graphics-types | 0.1.3 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1308 (servo/core-foundation-rs) | none |
| core_maths | 0.1.1 | MIT | Android + Linux | 7 (robertbastian/core_maths) | none |
| coreaudio-rs | 0.14.2 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 299 (RustAudio/coreaudio-rs) | none |
| cpal | 0.18.2 | Apache-2.0 | Linux desktop | 4052 (RustAudio/cpal) | none |
| cpubits | 0.1.1 | MIT OR Apache-2.0 | Android + Linux | 700 (RustCrypto/utils) | none |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | Android + Linux | 700 (RustCrypto/utils) | none |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | Android + Linux | 348 (srijs/rust-crc32fast) | none |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 8777 (crossbeam-rs/crossbeam) | none |
| crypto-bigint | 0.7.11 | Apache-2.0 OR MIT | Android + Linux | 324 (RustCrypto/crypto-bigint) | none |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | Android + Linux | 765 (RustCrypto/traits) | none |
| crypto-primes | 0.7.2 | Apache-2.0 OR MIT | Android + Linux | 35 (entropyxyz/crypto-primes) | none |
| ctutils | 0.4.8 | Apache-2.0 OR MIT | Android + Linux | 700 (RustCrypto/utils) | none |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | Linux desktop | 18 (rust-windowing/cursor-icon) | none |
| dasp_sample | 0.11.0 | MIT OR Apache-2.0 | Linux desktop | 1210 (rustaudio/sample) | none |
| der | 0.8.3 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| des | 0.9.0 | MIT OR Apache-2.0 | Android + Linux | 790 (RustCrypto/block-ciphers) | none |
| digest | 0.11.3 | MIT OR Apache-2.0 | Android + Linux | 765 (RustCrypto/traits) | none |
| dispatch | 0.2.0 | MIT | other targets only (Win/mac/wasm/…) | 88 (SSheldon/rust-dispatch) | none |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| dlib | 0.5.3 | MIT | Linux desktop | 37 (elinorbgr/dlib) | none |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | Linux desktop | 218 (marcianx/downcast-rs) | none |
| dpi | 0.1.2 | Apache-2.0 AND MIT | Linux desktop | 6338 (rust-windowing/winit) | none |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | Android + Linux | 45 (indexmap-rs/equivalent) | none |
| errno | 0.3.15 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 81 (lambda-fairy/rust-errno) | none |
| extended | 0.1.0 | MIT | Android + Linux | 10 (depp/extended-rs) | none |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | Android + Linux | 39 (image-rs/fdeflate) | none |
| find-msvc-tools | 0.1.15 | MIT OR Apache-2.0 | Android + Linux | 2176 (rust-lang/cc-rs) | none |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | Android + Linux | 1138 (rust-lang/flate2-rs) | none |
| foldhash | 0.1.5 | Zlib | Android + Linux | 395 (orlp/foldhash) | none |
| fontdue | 0.9.5 | MIT OR Apache-2.0 OR Zlib | Android + Linux | 1727 (mooman219/fontdue) | none |
| foreign-types | 0.5.0 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 58 (sfackler/foreign-types) | none |
| foreign-types-macros | 0.2.4 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 58 (sfackler/foreign-types) | none |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 58 (sfackler/foreign-types) | none |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 5950 (rust-lang/futures-rs) | none |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 5950 (rust-lang/futures-rs) | none |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 5950 (rust-lang/futures-rs) | none |
| gethostname | 1.1.0 | Apache-2.0 | Linux desktop | n/a (https://codeberg.org/swsnr/gethostname.rs.git) | none |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | Android + Linux | 608 (rust-random/getrandom) | none |
| gl_generator | 0.14.0 | Apache-2.0 | Linux desktop | 749 (brendanzab/gl-rs) | none |
| glow | 0.18.0 | MIT OR Apache-2.0 OR Zlib | Android + Linux | 1528 (grovesNL/glow) | none |
| glutin | 0.32.3 | Apache-2.0 | Linux desktop | 2092 (rust-windowing/glutin) | none |
| glutin-winit | 0.5.0 | MIT | Linux desktop | 2092 (rust-windowing/glutin) | none |
| glutin_egl_sys | 0.7.1 | Apache-2.0 | Linux desktop | 2092 (rust-windowing/glutin) | none |
| glutin_glx_sys | 0.6.1 | Apache-2.0 | Linux desktop | 2092 (rust-windowing/glutin) | none |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | Android + Linux | 3031 (rust-lang/hashbrown) | none |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 3031 (rust-lang/hashbrown) | none |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1985 (hermit-os/hermit-rs) | none |
| hmac | 0.13.0 | MIT OR Apache-2.0 | Android + Linux | 384 (RustCrypto/MACs) | none |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 | Android + Linux | 26 (RustCrypto/hybrid-array) | none |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 2608 (indexmap-rs/indexmap) | none |
| inout | 0.2.6 | MIT OR Apache-2.0 | Android + Linux | 700 (RustCrypto/utils) | none |
| jni | 0.22.4 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1611 (jni-rs/jni-rs) | none |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1611 (jni-rs/jni-rs) | none |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 68 (jni-rs/jni-sys) | none |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 | Android | 68 (jni-rs/jni-sys) | none |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 | Android | 68 (jni-rs/jni-sys) | none |
| jobserver | 0.1.35 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 84 (rust-lang/jobserver-rs) | none |
| js-sys | 0.3.107 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| khronos_api | 3.1.0 | Apache-2.0 | Linux desktop | 749 (brendanzab/gl-rs) | none |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 | Android + Linux | 2034 (rust-lang-nursery/lazy-static.rs) | none |
| libc | 0.2.191 | MIT OR Apache-2.0 | Android + Linux | 2655 (rust-lang/libc) | none |
| libloading | 0.8.9 | ISC | Linux desktop | 1486 (nagisa/rust_libloading) | none |
| libm | 0.2.16 | MIT | Android + Linux | 542 (rust-lang/compiler-builtins) | none |
| libredox | 0.1.25 | MIT | other targets only (Win/mac/wasm/…) | n/a (https://gitlab.redox-os.org/redox-os/libredox.git) | none |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Linux desktop | 73 (sunfishcode/linux-raw-sys) | none |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Linux desktop | 73 (sunfishcode/linux-raw-sys) | none |
| log | 0.4.35 | MIT OR Apache-2.0 | Android + Linux | 2568 (rust-lang/log) | none |
| mach2 | 0.6.0 | BSD-2-Clause OR MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 53 (JohnTitor/mach2) | none |
| memchr | 2.8.3 | Unlicense OR MIT | Linux desktop | 1615 (BurntSushi/memchr) | none |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | Linux desktop | 668 (RazrFalcon/memmap2-rs) | none |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | Android + Linux | 262 (Frommi/miniz_oxide) | none |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Android + Linux | 262 (Frommi/miniz_oxide) | none |
| ndk | 0.9.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1328 (rust-mobile/ndk) | none |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1328 (rust-windowing/android-ndk-rs) | none |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1328 (rust-mobile/ndk) | none |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | Android + Linux | 256 (rust-num/num-complex) | none |
| num-derive | 0.4.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 228 (rust-num/num-derive) | none |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | Android + Linux | 985 (rust-num/num-traits) | none |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 393 (illicitonion/num_enum) | none |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 393 (illicitonion/num_enum) | none |
| objc-sys | 0.3.5 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2 | 0.5.3 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2 | 0.6.5 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-app-kit | 0.2.2 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-audio-toolbox | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-avf-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-cloud-kit | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-contacts | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-core-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-core-audio-types | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-core-data | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-core-image | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-core-location | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-encode | 4.1.0 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-foundation | 0.2.2 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-foundation | 0.3.2 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-link-presentation | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-metal | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-quartz-core | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-symbols | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-ui-kit | 0.2.2 | MIT | other targets only (Win/mac/wasm/…) | 1110 (madsmtm/objc2) | none |
| objc2-uniform-type-identifiers | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| objc2-user-notifications | 0.2.2 | MIT | lock only (never built) | 1110 (madsmtm/objc2) | none |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | Linux desktop | 2246 (matklad/once_cell) | none |
| orbclient | 0.3.55 | MIT | other targets only (Win/mac/wasm/…) | n/a (https://gitlab.redox-os.org/redox-os/orbclient) | none |
| pbkdf2 | 0.13.0 | MIT OR Apache-2.0 | Android + Linux | 928 (RustCrypto/password-hashes) | none |
| pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | Linux desktop | 1597 (servo/rust-url) | none |
| pin-project | 1.2.0 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 726 (taiki-e/pin-project) | none |
| pin-project-internal | 1.2.0 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 726 (taiki-e/pin-project) | none |
| pin-project-lite | 0.2.18 | Apache-2.0 OR MIT | Linux desktop | 287 (taiki-e/pin-project-lite) | none (version YANKED) |
| pkcs1 | 0.8.0 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| pkcs8 | 0.11.0 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | Linux desktop | 199 (rust-lang/pkg-config-rs) | none |
| plain | 0.2.3 | MIT/Apache-2.0 | other targets only (Win/mac/wasm/…) | 43 (randomites/plain) | none |
| png | 0.18.1 | MIT OR Apache-2.0 | Android + Linux | 534 (image-rs/image-png) | none |
| polling | 3.11.0 | Apache-2.0 OR MIT | Linux desktop | 782 (smol-rs/polling) | none |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 86 (bkchr/proc-macro-crate) | none |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | Android + Linux | 950 (dtolnay/proc-macro2) | none |
| quick-xml | 0.41.0 | MIT | Linux desktop | 1590 (tafia/quick-xml) | none |
| quote | 1.0.47 | MIT OR Apache-2.0 | Android + Linux | 1748 (dtolnay/quote) | none |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | other targets only (Win/mac/wasm/…) | 134 (r-efi/r-efi) | none |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | Android + Linux | 15 (rust-random/rand_core) | none |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Linux desktop | 445 (rust-windowing/raw-window-handle) | none |
| rc2 | 0.9.0 | MIT OR Apache-2.0 | Android + Linux | 790 (RustCrypto/block-ciphers) | none |
| redox_syscall | 0.4.1 | MIT | other targets only (Win/mac/wasm/…) | n/a (https://gitlab.redox-os.org/redox-os/syscall) | none |
| redox_syscall | 0.9.5 | MIT | other targets only (Win/mac/wasm/…) | n/a (https://gitlab.redox-os.org/redox-os/kernel) | none |
| regex-lite | 0.1.9 | MIT OR Apache-2.0 | Android + Linux | 4075 (rust-lang/regex) | none |
| rsa | 0.10.0 | MIT OR Apache-2.0 | Android + Linux | 680 (RustCrypto/RSA) | none |
| rtrb | 0.4.1 | MIT OR Apache-2.0 | Android + Linux | 358 (mgeier/rtrb) | none |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 67 (djc/rustc-version-rs) | none |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Linux desktop | 2195 (bytecodealliance/rustix) | none |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Linux desktop | 2195 (bytecodealliance/rustix) | none |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 398 (dtolnay/rustversion) | none |
| same-file | 1.0.6 | Unlicense/MIT | other targets only (Win/mac/wasm/…) | 126 (BurntSushi/same-file) | none |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 | Linux desktop | 67 (alexcrichton/scoped-tls) | none |
| semver | 1.0.28 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 678 (dtolnay/semver) | none |
| serde | 1.0.229 | MIT OR Apache-2.0 | lock only (never built) | 11179 (serde-rs/serde) | none (version YANKED) |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | lock only (never built) | 11179 (serde-rs/serde) | none (version YANKED) |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | lock only (never built) | 11179 (serde-rs/serde) | none (version YANKED) |
| serdect | 0.4.3 | Apache-2.0 OR MIT | lock only (never built) | 353 (RustCrypto/formats) | none |
| sha1 | 0.11.0 | MIT OR Apache-2.0 | Android + Linux | 2456 (RustCrypto/hashes) | none |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | Android + Linux | 2456 (RustCrypto/hashes) | none |
| shlex | 2.0.1 | MIT OR Apache-2.0 | Android + Linux | 162 (comex/rust-shlex) | none |
| signature | 3.0.0 | Apache-2.0 OR MIT | Android + Linux | 765 (RustCrypto/traits) | none |
| simd-adler32 | 0.3.10 | MIT | Android + Linux | 52 (mcountryman/simd-adler32) | none |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 8 (seancroach/simd_cesu8) | none |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 610 (rusticstuff/simdutf8) | none |
| slab | 0.4.12 | MIT | Linux desktop | 964 (tokio-rs/slab) | none |
| slotmap | 1.1.1 | Zlib | other targets only (Win/mac/wasm/…) | 1383 (orlp/slotmap) | none |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | Android + Linux | 1775 (smallvec/smallvec) | none |
| smithay-client-toolkit | 0.19.2 | MIT | Linux desktop | 453 (smithay/client-toolkit) | none |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | Linux desktop | 498 (rust-analyzer/smol_str) | none |
| spki | 0.8.1 | Apache-2.0 OR MIT | Android + Linux | 353 (RustCrypto/formats) | none |
| symphonia | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-bundle-mp3 | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-codec-pcm | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-codec-vorbis | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-common | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-core | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-format-ogg | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-format-riff | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| symphonia-metadata | 0.6.1 | MPL-2.0 | Android + Linux | 3516 (pdeljanov/Symphonia) | none |
| syn | 2.0.119 | MIT OR Apache-2.0 | Android + Linux | 3590 (dtolnay/syn) | none |
| syn | 3.0.10 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 3590 (dtolnay/syn) | none |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | Linux desktop | 5779 (dtolnay/thiserror) | none |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 5779 (dtolnay/thiserror) | none |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | Linux desktop | 5779 (dtolnay/thiserror) | none |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 5779 (dtolnay/thiserror) | none |
| tokio | 1.54.1 | MIT | other targets only (Win/mac/wasm/…) | 34030 (tokio-rs/tokio) | none |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1099 (toml-rs/toml) | none |
| toml_edit | 0.25.21+spec-1.1.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1099 (toml-rs/toml) | none |
| toml_parser | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 1099 (toml-rs/toml) | none |
| tracing | 0.1.44 | MIT | Linux desktop | 7178 (tokio-rs/tracing) | none |
| tracing-core | 0.1.36 | MIT | Linux desktop | 7178 (tokio-rs/tracing) | none |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | Android + Linux | 801 (harfbuzz/ttf-parser) | RUSTSEC-2026-0192 |
| typenum | 1.20.1 | MIT OR Apache-2.0 | Android + Linux | 594 (paholg/typenum) | none |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | Android + Linux | 118 (dtolnay/unicode-ident) | none |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 689 (unicode-rs/unicode-segmentation) | none |
| version_check | 0.9.5 | MIT/Apache-2.0 | Linux desktop | 55 (SergioBenitez/version_check) | none |
| walkdir | 2.5.1 | Unlicense/MIT | other targets only (Win/mac/wasm/…) | 1601 (BurntSushi/walkdir) | none |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| wayland-backend | 0.3.17 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-client | 0.31.15 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-csd-frame | 0.3.0 | MIT | Linux desktop | 6 (rust-windowing/wayland-csd-frame) | none |
| wayland-cursor | 0.31.14 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-protocols | 0.32.12 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-protocols-plasma | 0.3.12 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-protocols-wlr | 0.3.12 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-scanner | 0.31.11 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| wayland-sys | 0.31.11 | MIT | Linux desktop | 1465 (smithay/wayland-rs) | none |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 9241 (wasm-bindgen/wasm-bindgen) | none |
| web-time | 1.1.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 90 (daxpedda/web-time) | none |
| winapi-util | 0.1.11 | Unlicense OR MIT | other targets only (Win/mac/wasm/…) | 77 (BurntSushi/winapi-util) | none |
| windows | 0.62.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | other targets only (Win/mac/wasm/…) | 13014 (microsoft/windows-rs) | none |
| winit | 0.30.13 | Apache-2.0 | Linux desktop | 6338 (rust-windowing/winit) | none |
| winnow | 1.0.5 | MIT | other targets only (Win/mac/wasm/…) | 993 (winnow-rs/winnow) | none |
| x11-dl | 2.21.0 | MIT | Linux desktop | 204 (AltF02/x11-rs) | none |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | Linux desktop | 437 (psychon/x11rb) | none |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | Linux desktop | 437 (psychon/x11rb) | none |
| xcursor | 0.3.11 | MIT | Linux desktop | 11 (esposm03/xcursor-rs) | none |
| xkbcommon-dl | 0.4.2 | MIT | Linux desktop | 7 (rust-windowing/xkbcommon-dl) | none |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | Linux desktop | 10 (notgull/xkeysym) | none |
| xml-rs | 0.8.29 | MIT | Linux desktop | 119 (kornelski/xml-rs) | none |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | Linux desktop | 2681 (google/zerocopy) | none |
| zerocopy-derive | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | other targets only (Win/mac/wasm/…) | 2681 (google/zerocopy) | none |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | Android + Linux | 700 (RustCrypto/utils) | none |
| zlib-rs | 0.6.9 | Zlib | lock only (never built) | 730 (trifectatechfoundation/zlib-rs) | none |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib | Android + Linux | 516 (etemesi254/zune-image) | none |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | Android + Linux | 516 (etemesi254/zune-image) | none |

## Appendix B: Maven artifacts (editor runtime, Gradle build classpath, tests)

License from the POM (or the parent POM). OSV via querybatch, ecosystem Maven.

| artifact | version | license (POM) | scope | OSV |
|---|---|---|---|---|
| androidx.activity:activity | 1.13.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.activity:activity-compose | 1.13.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.activity:activity-ktx | 1.13.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.annotation:annotation | 1.11.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.annotation:annotation-experimental | 1.4.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.annotation:annotation-jvm | 1.11.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.appcompat:appcompat | 1.8.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.appcompat:appcompat-resources | 1.8.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.arch.core:core-common | 2.2.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.arch.core:core-runtime | 2.2.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.autofill:autofill | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.collection:collection | 1.6.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.collection:collection-jvm | 1.6.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.collection:collection-ktx | 1.6.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose:compose-bom | 2026.12.00 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.animation:animation | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.animation:animation-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.animation:animation-core | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.animation:animation-core-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.foundation:foundation | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.foundation:foundation-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.foundation:foundation-layout | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.foundation:foundation-layout-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material:material-icons-core | 1.7.8 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material:material-icons-core-android | 1.7.8 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material:material-ripple | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material:material-ripple-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material3:material3 | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material3:material3-android | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material3:material3-ripple | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.material3:material3-ripple-android | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-annotation | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-annotation-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-retain | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-retain-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-saveable | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.runtime:runtime-saveable-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-geometry | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-geometry-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-graphics | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-graphics-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-text | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-text-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-unit | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-unit-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-util | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.compose.ui:ui-util-android | 1.13.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.concurrent:concurrent-futures | 1.1.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.core:core | 1.19.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.core:core-ktx | 1.19.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.core:core-viewtree | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.cursoradapter:cursoradapter | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.customview:customview | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.customview:customview-poolingcontainer | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-android | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-core | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-core-android | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-core-okio | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-core-okio-jvm | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-preferences | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-preferences-android | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-preferences-core | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-preferences-core-android | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.datastore:datastore-preferences-external-protobuf | 1.3.0 | BSD-3-Clause | editor APK runtime | none |
| androidx.datastore:datastore-preferences-proto | 1.3.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.drawerlayout:drawerlayout | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.emoji2:emoji2 | 1.7.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.emoji2:emoji2-views-helper | 1.7.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.fragment:fragment | 1.5.4 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.graphics:graphics-path | 1.1.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.graphics:graphics-shapes | 1.0.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.graphics:graphics-shapes-android | 1.0.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.interpolator:interpolator | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-common | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-common-java8 | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-common-jvm | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-livedata | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-livedata-core | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-livedata-core-ktx | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-process | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime-compose | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime-compose-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime-ktx | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-runtime-ktx-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-compose | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-compose-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-ktx | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-savedstate | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.lifecycle:lifecycle-viewmodel-savedstate-android | 2.11.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.loader:loader | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigation3:navigation3-runtime | 1.2.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigation3:navigation3-runtime-android | 1.2.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigation3:navigation3-ui | 1.2.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigation3:navigation3-ui-android | 1.2.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigationevent:navigationevent | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigationevent:navigationevent-android | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigationevent:navigationevent-compose | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.navigationevent:navigationevent-compose-android | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.profileinstaller:profileinstaller | 1.4.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.resourceinspection:resourceinspection-annotation | 1.0.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.savedstate:savedstate | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.savedstate:savedstate-android | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.savedstate:savedstate-compose | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.savedstate:savedstate-compose-android | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.savedstate:savedstate-ktx | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.startup:startup-runtime | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.tracing:tracing | 2.0.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.tracing:tracing-android | 2.0.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.vectordrawable:vectordrawable | 1.1.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.vectordrawable:vectordrawable-animated | 1.1.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.versionedparcelable:versionedparcelable | 1.1.1 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.viewpager:viewpager | 1.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.window:window | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.window:window-core | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| androidx.window:window-core-android | 1.5.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| com.google.guava:listenablefuture | 1.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| com.materialkolor:material-color-utilities | 6.1.0 | The MIT License; Apache License, Version 2.0 (upstream Material Color Utilities) | editor APK runtime | none |
| com.materialkolor:material-color-utilities-android | 6.1.0 | The MIT License; Apache License, Version 2.0 (upstream Material Color Utilities) | editor APK runtime | none |
| com.squareup.okio:okio | 3.17.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| com.squareup.okio:okio-jvm | 3.17.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| dev.drewhamilton.poko:poko-annotations | 0.23.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| dev.drewhamilton.poko:poko-annotations-jvm | 0.23.2 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| io.github.rosemoe:editor | 0.24.7 | LGPL v2.1 | editor APK runtime | none |
| org.jetbrains:annotations | 23.0.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlin:kotlin-stdlib | 2.4.21 | Apache-2.0 | editor APK runtime | none |
| org.jetbrains.kotlin:kotlin-stdlib-common | 2.4.21 | Apache-2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:atomicfu | 0.28.0 | Apache-2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:atomicfu-jvm | 0.28.0 | Apache-2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-android | 1.9.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-bom | 1.9.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-core | 1.9.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm | 1.9.0 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-serialization-bom | 1.7.3 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-serialization-core | 1.7.3 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jetbrains.kotlinx:kotlinx-serialization-core-jvm | 1.7.3 | The Apache Software License, Version 2.0 | editor APK runtime | none |
| org.jspecify:jspecify | 1.0.0 | The Apache License, Version 2.0 | editor APK runtime | none |
| androidx.databinding:databinding-common | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| androidx.databinding:databinding-compiler-common | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android:signflinger | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android:zipflinger | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.application:com.android.application.gradle.plugin | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.databinding:baseLibrary | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.library:com.android.library.gradle.plugin | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:annotations | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:common | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:dvlib | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:repository | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:sdk-common | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools:sdklib | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.analytics-library:crash | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.analytics-library:protos | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.analytics-library:shared | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.analytics-library:tracker | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:aapt2-proto | 9.5.3-16666295 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:aaptcompiler | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:apksig | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:apkzlib | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:builder | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:builder-model | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:builder-test-api | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:bundletool | 1.18.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:gradle | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:gradle-api | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:gradle-common-api | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:gradle-settings-api | 9.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build:manifest-merger | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build.jetifier:jetifier-core | 1.0.0-beta10 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.build.jetifier:jetifier-processor | 1.0.0-beta10 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.ddms:ddmlib | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.layoutlib:layoutlib-api | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.lint:lint-model | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.lint:lint-typedef-remover | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.android.tools.utp:gradle-work-action-api | 32.5.3 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.auto.value:auto-value-annotations | 1.6.2 | Apache 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.code.findbugs:jsr305 | 3.0.2 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.code.gson:gson | 2.11.0 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.crypto.tink:tink | 1.7.0 | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.dagger:dagger | 2.28.3 | Apache 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.errorprone:error_prone_annotations | 2.36.0 | Apache 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.flatbuffers:flatbuffers-java | 1.12.0 | Apache License V2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.guava:failureaccess | 1.0.2 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.guava:guava | 33.4.0-jre | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | GHSA-xxph-c9ww-hj94 |
| com.google.guava:listenablefuture | 9999.0-empty-to-avoid-conflict-with-guava | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.j2objc:j2objc-annotations | 3.0.0 | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.jimfs:jimfs | 1.1 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.protobuf:protobuf-java | 3.25.5 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| com.google.protobuf:protobuf-java-util | 3.25.5 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| com.googlecode.juniversalchardet:juniversalchardet | 1.0.3 | Mozilla Public License 1.1 (MPL 1.1) | Gradle build classpath (AGP/KGP), not shipped | none |
| com.squareup:javapoet | 1.13.0 | Apache 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.squareup:javawriter | 2.5.0 | Apache 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.sun.istack:istack-commons-runtime | 3.0.8 | Eclipse Distribution License - v 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| com.sun.xml.fastinfoset:FastInfoset | 1.2.16 | Apache License, Version 2.0; Eclipse Distribution License - v 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| commons-codec:commons-codec | 1.17.1 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| commons-io:commons-io | 2.16.1 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| commons-logging:commons-logging | 1.2 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| jakarta.activation:jakarta.activation-api | 1.2.1 | EDL 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| jakarta.xml.bind:jakarta.xml.bind-api | 2.3.2 | NO-POM | Gradle build classpath (AGP/KGP), not shipped | none |
| javax.inject:javax.inject | 1 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| net.java.dev.jna:jna | 5.6.0 | LGPL, version 2.1; Apache License v2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| net.java.dev.jna:jna-platform | 5.6.0 | LGPL, version 2.1; Apache License v2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| net.sf.jopt-simple:jopt-simple | 4.9 | The MIT License | Gradle build classpath (AGP/KGP), not shipped | none |
| net.sf.kxml:kxml2 | 2.3.0 | BSD style; Public Domain | Gradle build classpath (AGP/KGP), not shipped | none |
| org.apache.commons:commons-compress | 1.27.1 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.apache.commons:commons-lang3 | 3.16.0 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | GHSA-j288-q9x7-2f5v |
| org.apache.httpcomponents:httpclient | 4.5.14 | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.apache.httpcomponents:httpcore | 4.4.16 | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.apache.httpcomponents:httpmime | 4.5.6 | Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.bitbucket.b_c:jose4j | 0.9.5 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | GHSA-3677-xxcr-wjqv |
| org.bouncycastle:bcpkix-jdk18on | 1.80.2 | Bouncy Castle Licence | Gradle build classpath (AGP/KGP), not shipped | GHSA-wg6q-6289-32hp |
| org.bouncycastle:bcprov-jdk18on | 1.80.2 | Bouncy Castle Licence | Gradle build classpath (AGP/KGP), not shipped | GHSA-9pwp-9qqc-pr26, GHSA-qp49-qgx5-5m26 |
| org.bouncycastle:bcutil-jdk18on | 1.80.2 | Bouncy Castle Licence | Gradle build classpath (AGP/KGP), not shipped | none |
| org.checkerframework:checker-qual | 3.43.0 | The MIT License | Gradle build classpath (AGP/KGP), not shipped | none |
| org.glassfish.jaxb:jaxb-runtime | 2.3.2 | Eclipse Distribution License - v 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.glassfish.jaxb:txw2 | 2.3.2 | Eclipse Distribution License - v 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jdom:jdom2 | 2.0.6 | Similar to Apache License but with the acknowledgment clause removed | Gradle build classpath (AGP/KGP), not shipped | GHSA-2363-cqg2-863c |
| org.jetbrains:annotations | 13.0 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:compose-compiler-gradle-plugin | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:fus-statistics-gradle-plugin | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-build-statistics | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-build-tools-api | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-compiler-runner | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-daemon-client | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugin | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugin-annotations | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugin-api | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugin-idea | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugin-idea-proto | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-gradle-plugins-bom | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-klib-commonizer-api | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-native-utils | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-reflect | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-stdlib | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-stdlib-jdk7 | 2.2.10 | The Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-stdlib-jdk8 | 2.2.10 | The Apache License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-tooling-core | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-util-io | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-util-klib | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin:kotlin-util-klib-metadata | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlin.plugin.compose:org.jetbrains.kotlin.plugin.compose.gradle.plugin | 2.4.21 | Apache-2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-bom | 1.9.0 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-core | 1.9.0 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm | 1.9.0 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.jvnet.staxex:stax-ex | 1.8.1 | Eclipse Distribution License - v 1.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| org.ow2.asm:asm | 9.9 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| org.ow2.asm:asm-analysis | 9.9 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| org.ow2.asm:asm-commons | 9.9 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| org.ow2.asm:asm-tree | 9.9 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| org.ow2.asm:asm-util | 9.9 | BSD-3-Clause | Gradle build classpath (AGP/KGP), not shipped | none |
| org.slf4j:slf4j-api | 1.7.30 | MIT License | Gradle build classpath (AGP/KGP), not shipped | none |
| org.tensorflow:tensorflow-lite-metadata | 0.2.0 | The Apache Software License, Version 2.0 | Gradle build classpath (AGP/KGP), not shipped | none |
| junit:junit | 4.13.2 | Eclipse Public License 1.0 | unit tests only | none |
| org.hamcrest:hamcrest-core | 1.3 | New BSD License | unit tests only | none |

## Working files

All in `(temporary audit file)`: c_cargo_audit.txt, c_cargo_deny.txt, c_deny.toml (temporary config), c_osv_scanner.txt, c_osv_r.json / c_osv_mr.json (raw OSV responses), c_cratesio.txt (owners/versions), c_stars.tsv, c_gradle_*.txt (Gradle dependency reports), c_jarscan.txt, upstream_box2d/local.diff and dd8bd3fb.diff.
