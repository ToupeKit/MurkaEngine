# MurkaEngine export (M15): APK, AAB, project zip

Design by the architect, 2026-12-05. Status: **draft, waiting for the user's answers (§22)**.
Source documents: `docs/ARCHITECTURE.md` §11.4, §13.1, §13.4, §13.5, §14.1, §17, §19;
`docs/editor-ui.md` "Project settings"; mockup `примеры/photo_2026-12-03_14-35-42.jpg`.

M15 is the last milestone of version 1: an exported APK installs and runs on a phone without
the editor.

---

## 1. Summary of the decisions

| # | Topic | Decision |
|---|-------|----------|
| X1 | Where the packaging code lives | A new platform-independent Rust crate **`murka-export`**: ZIP read/write with alignment, binary manifest patch, icon, game packing, APK Signature Scheme v2 + v3, keystore reading (PKCS#12, JKS), key creation. Used by the desktop CLI and (over JNI) by the editor. No Gradle, aapt2, zipalign, apksigner or keytool at export time. |
| X2 | Player template | A **template build type** of `android/player`: release, not debuggable, unsigned, R8 on, **without native libraries** and without a packed game. Shipped in the editor's assets as `player/player-template.apk` (about 0.5 MB). |
| X3 | Native libraries | Taken **from the editor's own installed APK** (`lib/<abi>/libmurka.so`): the editor already ships the very same `libmurka.so` for both ABIs. No second copy in the editor; the exported game runs exactly the engine the user tested with. |
| X4 | Signing | v2 + v3 (minSdk 26 needs no v1). RSA keys only in v1 of the feature (what Android Studio and `keytool` make by default). |
| X5 | Keys | The user's own key (PKCS#12 `.p12`/`.pfx`, `.jks`, `.keystore` in PKCS#12 or JKS format), imported into the editor's private storage, or a **default key** made on the phone at the first export ("for testing"). Keys can be **created on the phone** (PKCS#12). Passwords are never written to disk. |
| X6 | Output | The APK is built in the editor's cache, then the result sheet offers **Install / Save to… / Share** (question 71, 73). |
| X7 | AAB | Feasible on the device with a prebuilt "AAB kit" and a JAR (v1) signer; proposed as a **separate step after APK works** (question 70). |
| X8 | Project zip | Export/import in Kotlin (`java.util.zip`), with zip-slip and size protection. |
| X9 | License notices | `assets/engine/NOTICES.txt` + `assets/engine/fonts/OFL.txt` in every exported game; a `check.sh` step proves every Rust crate in `libmurka.so` is listed. |

---

## 2. The export pipeline

```
 project folder (internal, or the run mirror of a folder project)
        │  (editor saves changed files, runs checkProject; errors stop the export)
        ▼
 murka-export::build_apk(request, progress)
   1. read the template APK (central directory only)          player-template.apk
   2. read project.mproj (murka-core manifest)                package, name, version, orientation, icon
   3. list game files (pack rules §6) → assets/game/**, assets/game.index
   4. patch AndroidManifest.xml (binary XML, §7)
   5. make icon PNGs (§8)                                       res/mipmap-xxxhdpi-v4/ic_launcher_*.png
   6. write the unsigned APK into <output>.part (§9):
        template entries (raw copy, except manifest / icon / old game),
        libmurka.so for the chosen ABIs (raw copy from the libs source, 16 KB aligned),
        game files (deflated or stored, 4-byte aligned when stored)
   7. sign: SHA-256 chunk digests, v2 + v3 blocks, insert APK Signing Block (§10)
   8. rename <output>.part → <output>; report (size, package, cert SHA-256, warnings)
```

Everything is streamed: memory use stays at a few MB whatever the game size. Cancelling (a
flag checked between entries and between 1 MB digest chunks) deletes the `.part` file.

---

## 3. Where the code lives (X1)

### 3.1 New crate `murka-export`

```
murka-cli ─────┐
               ├──► murka-export ──► murka-core   (manifest parsing, PNG/JPEG decoding)
murka-android ─┘
```

- `murka-export` is platform-independent (no JNI, no GL, no `std::process`). It never runs
  script checks itself: the callers already have them (`murka check` / `checkProject`) and run
  them before exporting.
- It is linked into `libmurka.so` (the editor calls it over JNI). Because the player and the
  editor share one `libmurka.so` (§13.1 of ARCHITECTURE), exported games carry the exporter
  too: about 0.3–0.5 MB per ABI (RSA and ciphers). Accepted for v1; if it matters later, a
  separate `libmurka_editor.so` can hold the editor-only code.
- Module layout:

| Module | Content |
|--------|---------|
| `lib.rs` | `build_apk`, `ApkRequest`, `ApkReport`, `ExportError`, `Progress` |
| `names.rs` | package / alias / file-name rules moved from `murka-cli/src/export.rs` (`check_package`, `check_alias`, `apk_file_name`, `file_part`, `dname`), unchanged texts |
| `zip/read.rs`, `zip/write.rs` | minimal ZIP reader (central directory, raw entry data) and writer (local headers made from scratch, alignment padding, deflate with `flate2`, CRC with `crc32fast`) |
| `pack.rs` | which project files ship, `game.index`, compression choice (§6) |
| `axml.rs` | binary XML reader/patcher (§7) |
| `icon.rs` | launcher icon PNGs (§8) |
| `sign/v2.rs` | APK Signing Block, v2 + v3 signers (§10) |
| `sign/verify.rs` | a v2/v3 verifier (tests, `murka apk-check`) |
| `keys/pkcs12.rs`, `keys/jks.rs`, `keys/mod.rs` | keystore reading, PKCS#12 writing, `KeyInfo` (§11) |
| `keys/cert.rs` | self-signed X.509 certificate for new keys |
| `der.rs` | small DER helpers on top of the `der` crate |
| `aab/mod.rs`, `aab/proto_xml.rs`, `aab/jar_sign.rs` | E9: `build_aab`, `check_aab`; protobuf manifest patch; JAR (v1) signing and its verifier (§16, §21.2) |

### 3.2 Why Rust, not Kotlin or the Android SDK tools

- One implementation for the phone and the desktop; everything is testable headlessly on the
  desktop (`cargo test`), including signature verification.
- Rejected: **Google's `apksig` (Java) in the editor.** Apache-2.0 and solid, but it only signs:
  ZIP writing, the manifest patch and alignment would still be needed, the desktop CLI could not
  share it, and tests would need a JVM.
- Rejected: **aapt2/Gradle on the phone.** No supported way to run them on Android; huge.
- Rejected: **`zip` crate** (MIT, maintained): it re-reads and re-writes entries and its
  alignment support does not cover the 16 KB `.so` rule plus the APK Signing Block insertion we
  need; a 300-line writer that copies raw entry bytes is simpler and never recompresses the
  template.
- Rejected: **`p12-keystore`** (MIT/Apache-2.0, reads and writes PKCS#12): it pulls about 50 more
  crates (`x509-parser`, `nom`, `asn1-rs`, `time`, `cms`, `scrypt`, `aes-gcm`, ...). We need a
  narrow subset; the RustCrypto primitives plus ~500 lines of our own code cover it (§11). It
  stays the fallback if our PKCS#12 reader proves troublesome.

---

## 4. Rust API (interface sketch for the coder)

```rust
pub enum Abi { Arm64V8a, ArmeabiV7a }            // "arm64-v8a", "armeabi-v7a"

pub struct ApkRequest {
    pub project: PathBuf,              // real directory (run mirror for folder projects)
    pub template: PathBuf,             // player-template.apk
    pub libs: Vec<PathBuf>,            // APKs/zips or folders holding lib/<abi>/libmurka.so
    pub abis: Vec<Abi>,                // at least one
    pub package_override: Option<String>, // `murka export --package`
    pub key: KeySource,
    pub output: PathBuf,
}

pub enum KeySource {
    File { path: PathBuf, alias: Option<String>,
           store_password: Zeroizing<String>, key_password: Option<Zeroizing<String>> },
}

pub struct Progress { /* AtomicU32 permille, AtomicU8 stage, AtomicBool cancel */ }

pub fn build_apk(req: &ApkRequest, progress: &Progress) -> Result<ApkReport, ExportError>;

pub struct ApkReport {
    pub output: PathBuf, pub size: u64, pub package: String, pub version_name: String,
    pub version_code: i64, pub abis: Vec<Abi>, pub cert_sha256: [u8; 32],
    pub warnings: Vec<Warning>,   // Warning { kind: WarningKind, message: String }
}

pub struct ExportError { pub kind: ErrorKind, pub message: String, pub hints: Vec<String> }
pub enum ErrorKind {
    BadProject, BadPackage, WrongPassword, KeyPasswordNeeded, AliasNotFound { aliases: Vec<String> },
    UnsupportedKey, BrokenTemplate, MissingAbi(Abi), TooBig, Io, Cancelled,
}

/// Signing is behind a trait so a hardware-backed or ECDSA signer can be added later.
pub trait Signer {
    fn algorithm(&self) -> SignatureAlgorithm;          // RsaPkcs1Sha256 (0x0103) now
    fn certificate_der(&self) -> &[u8];
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, ExportError>;
}

pub mod keys {
    pub fn inspect(file: &[u8], store_password: &str) -> Result<Vec<KeyInfo>, ExportError>;
    pub fn open_signer(file: &[u8], alias: Option<&str>, store_password: &str,
                       key_password: Option<&str>) -> Result<Box<dyn Signer>, ExportError>;
    pub fn create_pkcs12(name: &str, alias: &str, password: &str, years: u32)
        -> Result<Vec<u8>, ExportError>;                // RSA 2048, self-signed
    pub struct KeyInfo { pub alias: String, pub algorithm: String, pub bits: u32,
                         pub subject: String, pub not_after: String, pub cert_sha256: [u8; 32] }
}
```

Every `ExportError` follows the project's error rule (beginner hints): a message, then
`hints` with the correct usage or the fix (examples in §17).

---

## 5. The player template (X2, X3)

### 5.1 Build

- `android/player` gets a **`template` build type** (`initWith(release)`, not debuggable, no
  signing config, `isMinifyEnabled = true` with player-core's `consumer-rules.pro` so the dex is
  a few dozen KB instead of the whole Kotlin standard library). Output:
  `player-template-unsigned.apk`.
- No native libraries in it: `player-core` gets a matching `template` build type for which the
  `cargoNdk` task is **not registered** (building it costs no Rust compile), and the player's
  `template` variant does not register `packGame` (no `assets/game/`). `packEngineAssets` stays:
  the template carries `assets/engine/fonts/NotoSans-Regular.ttf`, `OFL.txt` and `NOTICES.txt`.
- Manifest placeholders for the template: package `com.kbs.murkaengine.player`, label
  `MurkaGame`, `sensorPortrait`, `versionCode 1`, `versionName "0.1.0"`; all patched by export.
- Icon resources become PNG layers that export can replace (minSdk 26 = adaptive icons only, so
  no legacy PNG icons are needed):
  - `res/mipmap-anydpi-v26/ic_launcher.xml`: `<adaptive-icon>` with
    `<background android:drawable="@mipmap/ic_launcher_background"/>` and
    `<foreground android:drawable="@mipmap/ic_launcher_foreground"/>`, **no `<monochrome>`**
    (a themed icon would otherwise show the MurkaEngine placeholder instead of the game's icon).
  - `res/mipmap-xxxhdpi/ic_launcher_background.png` and `ic_launcher_foreground.png`, 432 × 432
    (108 dp at 4×; Android scales down for other densities). The default content is a neutral
    MurkaEngine game icon, used when the project has no icon.
- The editor registers a task that copies the template APK into its generated assets as
  `player/player-template.apk` (builder decides the exact Gradle wiring; configuration cache
  must stay on).
- **Template check** (Rust test that runs when `MURKA_TEMPLATE_APK` points to a built template,
  and a `murka apk-check --template` mode): the template has `AndroidManifest.xml`,
  `classes.dex`, `resources.arsc` (stored), the two icon entries with exactly these names (aapt2
  adds `-v4`: `res/mipmap-xxxhdpi-v4/ic_launcher_background.png`), no `lib/`, no
  `assets/game/`, no `android:debuggable`, no `META-INF/` signature files, and no manifest value
  derived from the package name (§7.3). If AGP ever shortens resource paths (`res/a1.png`), this
  check fails loudly instead of export silently keeping the placeholder icon.

### 5.2 Native libraries from the editor (X3)

- The editor passes `applicationInfo.sourceDir` and `splitSourceDirs` (readable by the app
  itself). Rust looks for `lib/<abi>/libmurka.so` in them and copies the entry **raw** (it is
  stored and 16 KB aligned in the editor APK because `useLegacyPackaging = false`); a deflated
  entry (an editor installed with legacy packaging) is inflated and stored.
- An ABI that is not in the editor's APK (an editor installed from an AAB gets only the device's
  ABI) is shown disabled in the dialog with the reason. The editor is distributed as a
  universal APK, so normally both are there.
- An editor **debug build** contains a dev-profile `libmurka.so` (slower, bigger). The dialog
  shows a small note "Engine: debug build (slower); release builds of MurkaEngine export a fast
  engine" when the editor is debuggable. This is fine for the user's own testing.
- Template and libraries always come from the same editor build, so `NativeBridge`'s Java
  signatures and the library's `RegisterNatives` table always match. On the desktop the CLI may
  combine a template and libraries from different builds; a mismatch shows up as the player's
  "RegisterNatives failed" error, and `murka export` prints which files it used.

Rejected: shipping a complete template with both ABIs inside the editor (+4 MB compressed in the
editor APK, +8 MB installed, and a second engine build that could differ from the one the user
tested with).

---

## 6. Packing the game

- Files: the project folder, minus hidden files and folders (`.murka/` included), the top-level
  `export/` folder, signing keys (`*.jks *.keystore *.p12 *.pfx *.pem *.key`, any depth, any case)
  and the manifest's **`exportExclude`** globs (`mscn.md` §8.1; `*` within a path part, `**`
  across parts, `?`; matched against `/`-separated relative paths). The rules move from the
  Gradle `PackGame` task into `murka-export::pack`; `PackGame` keeps its Kotlin copy for the
  `player` debug builds, and a Rust test lists the same cases so both stay aligned.
- `assets/game/<path>` for every file and `assets/game.index` (`murka-index 1`, plus ` lang=ru|uk`
  when the exporting editor or `murka --lang` is not English (the game's message language,
  `docs/m15.1.md` §10.2), sorted paths, §13.5 of ARCHITECTURE). Old `assets/game/**` and `assets/game.index` entries of the template
  are dropped.
- Names are UTF-8 (ZIP flag bit 11 for non-ASCII names, so `котик.png` works). A name with a
  line break or another control character is a `BadProject` error with a rename hint (it would
  split a line of `assets/game.index`; the AAB path refuses it as well); so is a name that is
  not valid UTF-8.
- **Links** (fixes after the M15 tests). Links are followed, so a linked folder of pictures is
  packed like a real one, but only when the link's real target (all links resolved) is inside
  the project folder. A link that leads outside the project is a `BadProject` error naming the
  link, with the hint to copy the file (or folder) into the project instead: a shared project
  zip or folder must never pack other files of the computer or phone. A link inside the project
  whose target is a signing key is left out like the key itself. A folder link that leads back
  into one of its own parents (also a link to itself, which the OS reports as `ELOOP`) is a
  `BadProject` error with the hint "a folder link that points to its own parent? Remove it";
  excluded paths (hidden, `export/`, `exportExclude`) are never looked at.
- Compression: **stored** for `png jpg jpeg webp gif ogg mp3 wav mp4 m4a`
  (aapt's no-compress list; audio is streamed with seeks, pictures do not shrink), **deflated**
  (level 6) for everything else (scripts, `.mscn`, `.mcol`, fonts, text).
- Limits: at most 60 000 entries and 2 GB in total (no ZIP64); beyond that a clear error.
- Script source is shipped as is (D17). `.mbc` bytecode comes later.

---

## 7. Manifest patch (binary XML)

### 7.1 Format handled

`axml.rs` parses the chunks of a compiled manifest: `RES_XML_TYPE` header, the string pool
(UTF-8 or UTF-16 flag), the resource map, `START_NAMESPACE`, `START_ELEMENT` (attributes:
namespace, name, raw value, typed value `{size, type, data}`), `END_ELEMENT`, `END_NAMESPACE`,
`CDATA`. Attributes of the `android:` namespace are identified by their **resource id** from
the resource map (`label` 0x01010001, `screenOrientation` 0x0101001e, `versionCode`
0x0101021b, `versionName` 0x0101021c), never by their string, which aapt2 may change.

### 7.2 Patches

| Where | Attribute | Value |
|-------|-----------|-------|
| `<manifest>` | `package` (no namespace) | the game's package |
| `<manifest>` | `android:versionCode` | `versionCode` (`TYPE_INT_DEC`) |
| `<manifest>` | `android:versionName` | `version` (string) |
| `<application>` | `android:label` | `name` (string, any Unicode) |
| `<activity>` | `android:screenOrientation` | `sensorLandscape` = 6 / `sensorPortrait` = 7 / `fullUser` = 13 (`display.orientation = "auto"`, M15.1) |

New strings are **appended** to the string pool (indices of the resource-mapped strings must not
move); the pool and all chunk sizes are rewritten with their 4-byte padding. The unused old
strings stay (harmless, a few bytes). `resources.arsc` is not touched: its package name does not
have to match the manifest's (the same is true for `--rename-manifest-package` builds).

### 7.3 Guards

- The patcher refuses a template with `android:debuggable` or `android:testOnly`.
- After patching, **no string value** in the manifest may equal the placeholder package or start
  with `com.kbs.murkaengine.player.` except the fully qualified component class names it knows
  (`com.kbs.murkaengine.player.core.PlayerActivity`). A future template that gains a provider
  authority or a permission derived from the package fails the export (and the template test)
  instead of making two exported games conflict on install.
- A round-trip test: parse → write without changes = identical bytes; patch → parse = the new
  values; `apksigner verify` / Android's parser accept the result.

---

## 8. Game icon

- Source: `icon = res("icon.png")` in `project.mproj` (the editor's project settings already
  store a 512 × 512 center-cropped PNG; `murka export` accepts any PNG/JPEG there and crops the
  middle square). No icon: the template's placeholder stays.
- Rust decodes it with `murka-core`'s decoders, resamples with a simple area/bilinear filter and
  encodes PNG with the `png` crate (already a dependency).
- Layout (question 72):
  - **Fill (recommended):** the picture covers the icon's visible 72 dp square, i.e. the central
    288 × 288 px of the 432 px **background** layer; the 72 px margin around it repeats the edge
    pixels (the launcher's parallax and masks never show a gap). The foreground layer is a
    transparent PNG. Round masks cut the picture's corners, like every adaptive icon.
  - **Fit:** the whole picture inside the 66 dp safe circle on the foreground layer, the
    background a solid color taken from the picture's border.
- The same picture is also the editor's project card thumbnail (unchanged).

---

## 9. ZIP writing and alignment

- Entries are written with **new local headers** built from the central-directory data (no data
  descriptors, DOS time 1981-01-01 00:00 like AGP, so output is deterministic) and the original
  compressed bytes copied raw.
- Alignment through the local header's extra field, the same way `zipalign` and `apksigner` do
  it (extra id `0xD935`: `u16` alignment + zero padding):
  - `lib/**.so`: stored, data offset multiple of **16384** (16 KB page devices, Android 15+; the
    ELF side is already linked with `max-page-size=16384`);
  - `resources.arsc`: stored, multiple of 4 (required for targetSdk ≥ 30, install fails
    otherwise);
  - every other stored entry: multiple of 4.
- Order: template entries (manifest first), icon entries, `lib/`, `assets/game.index`,
  `assets/game/**`.
- No ZIP64; entry count and offsets are checked (§6 limits).

---

## 10. Signing (X4)

- **APK Signature Scheme v2 and v3** (`source.android.com/docs/security/features/apksigning/v2`,
  `/v3`). minSdk 26 ≥ 24, so **no v1 JAR signature** is needed for APKs (apksigner itself skips
  v1 for minSdk ≥ 24).
- Steps: write entries + central directory + EOCD to `<output>.part`; compute SHA-256 chunk
  digests (1 MB chunks, `0xa5` prefix per chunk, `0x5a` top-level) over the entries, the central
  directory and the EOCD **with its central-directory offset replaced by the offset of the
  signing block**; build the signed data; sign with RSASSA-PKCS1-v1_5 SHA-256 (algorithm id
  `0x0103`); write the APK Signing Block (`APK Sig Block 42`) with
  - v2 block id `0x7109871a`, its signed data carrying the **stripping-protection attribute**
    `0xbeeff00d` = 3 (says "v3 is also present");
  - v3 block id `0xf05368c0`, minSdk 26, maxSdk `i32::MAX`, no rotation lineage;
  - a verity padding block is not needed;
  then shift the central directory behind it and fix the EOCD offset.
- Only RSA keys (≥ 2048 bits) are accepted in M15. EC keys get a clear "not supported yet"
  error (adding them = the `p256`/`ecdsa` crates and algorithm `0x0201`, behind the `Signer`
  trait).
- `sign/verify.rs` re-reads an APK, checks digests and signatures of both blocks with the `rsa`
  crate, and reports the signer's certificate SHA-256. Used by tests and `murka apk-check`.

---

## 11. Keys (X5)

### 11.1 Formats

| Format | How we read it | Notes |
|--------|----------------|-------|
| **PKCS#12** (`.p12`, `.pfx`, and most `.jks`/`.keystore` made by JDK 9+ `keytool`, which defaults to PKCS#12) | Rust: `der` + PBES2 (PBKDF2-HMAC-SHA1/SHA-256, AES-128/192/256-CBC) and the legacy PKCS#12 PBE (SHA-1 KDF with 3DES or RC2-40/128); MAC HMAC-SHA1/SHA-256 | Both the modern (OpenSSL 3, recent JDK) and legacy (old JDK, Android's own `KeyStore.store`) encodings |
| **JKS** (magic `FEEDFEED`, old `keytool`, older Android Studio keys) | Rust: the JKS key protector (SHA-1 keystream, OID 1.3.6.1.4.1.42.2.17.1.1) and the `"Mighty Aphrodite"` integrity hash | About 150 lines; **Android itself cannot read JKS** (its `KeyStore` types are AndroidCAStore, AndroidKeyStore, BKS, BouncyCastle, PKCS12; checked on developer.android.com, `java.security.KeyStore`), so doing it in Rust is the only way that works on the phone |
| JCEKS (`CECECECE`), BKS | not supported | error with the `keytool -importkeystore ... -deststoretype pkcs12` conversion command |

The format is detected by the file's first bytes, never by its extension.

Rejected: reading PKCS#12 with Android's `java.security.KeyStore` and handing the key to Rust: it
would not cover JKS, behaves differently across Android versions for PBES2 files, and the desktop
would need a second implementation.

### 11.2 Keys on the phone

- **Import key** (system file picker, any file): the editor copies the file into
  `noBackupFilesDir/keys/<id>.<ext>` (so export never depends on a SAF permission or on the
  original file staying where it was), asks the password once to show the entries
  (`keys::inspect`: alias, RSA bits, name, valid until, SHA-256 fingerprint), and records it in
  `noBackupFilesDir/keys/keys.json` (id, display name, file, format, alias, fingerprint). The
  file stays encrypted with its password; the password is not stored.
- **Create key:** name ("Your name or studio"), password (twice, at least 6 characters, the
  `keytool` rule), key name (alias, default `game`), validity 10 000 days (about 27 years; Google
  Play requires validity past 2033). `keys::create_pkcs12` takes **1 to 36 500 days**
  (`keys::VALIDITY_DAYS`, about 100 years) and refuses anything else with a hint naming the
  range, so the end date always fits the certificate's date format (years up to 9999); the JNI
  `keystoreCreate` checks the editor's `int` the same way (0 and negative values are errors, not
  clamped to 1). The CLI always uses 10 000 days. Rust makes an RSA 2048 key and a self-signed certificate
  and writes PKCS#12 (PBES2 PBKDF2-HMAC-SHA256 + AES-256-CBC, MAC HMAC-SHA256, 10 000
  iterations; readable by `keytool`, `apksigner` and Android Studio). Key generation takes a few
  seconds on a slow phone (progress indicator). Right after creating, the editor asks to **save a
  backup copy** (SAF "Save as" `<name>.p12`) and explains in one sentence: without this file and
  password the game can never be updated.
- **Key list** (a sheet opened from the dialog's key card): each key with name, alias and short
  fingerprint; actions "Save a copy…", "Delete" (warning: updates of games signed with it become
  impossible unless a copy exists).
- **Default key ("for testing")**: made on the first export without an own key, stored as
  `noBackupFilesDir/keys/default.p12` with the well-known password `android` and alias
  `androiddebugkey`, `CN=MurkaEngine Default Key` — the same idea and the same weakness as the
  Android SDK's `debug.keystore`. It belongs to this editor install: after reinstalling the
  editor, games installed with the old default key must be uninstalled before an update. The
  mockup's "Reset own key" button returns the project to this default key.
- The chosen key is remembered **per project** in the editor's DataStore (key id), not in the
  project (the project must not depend on one phone).

### 11.3 Passwords

- Typed into a password field (`KeyboardType.Password`, no autocorrect, kept with `remember`,
  **never `rememberSaveable`**, which could put it into the saved-instance Bundle on disk).
- Passed over JNI as `CharArray`; Kotlin overwrites the array right after the call; Rust copies it
  into `Zeroizing<String>`, which is wiped on drop.
- Kept **in memory for the editor session** (per key id), so a second export in the same session
  does not ask again; gone when the editor process ends. Never in files, logs, crash reports,
  Intents or DataStore.
- One password field. If the store opens but the key needs a different password (possible only
  in JKS), Rust answers `KeyPasswordNeeded` and the dialog asks for the key password.

---

## 12. Desktop CLI (`murka-cli`)

`murka export` is rebuilt on `murka-export`; Gradle is used only to build the template once.

```
murka export [--aab] [--package ID] [--keystore FILE [--alias NAME]]
             [--abi arm64-v8a|armeabi-v7a|both] [--template APK|KIT] [--libs APK|DIR]
             [--out FILE] <game_dir>
murka keygen [--alias NAME] [--name TEXT] <file.p12>
murka apk-check [--template] <file.apk>
murka aab-check [--kit] <file.aab>              (E9, §21.2)
```

- The checks of `murka check` first (unchanged), then the package rules (moved to
  `murka-export::names`, same texts).
- Template: `--template`, else `android/player/build/outputs/apk/template/player-template-unsigned.apk`,
  else built with `./gradlew :player:assembleTemplate` (the existing tool checks of §14.1; this
  build compiles no Rust).
- Libraries: `--libs` (an APK such as the editor's, or a folder with `<abi>/libmurka.so` like
  cargo-ndk's output), else `android/player-core/build/rust/release/`, else `.../debug/` with the
  warning "debug engine", else an error with the command that builds them.
- Key: `--keystore` (passwords asked without echo or from `MURKA_KEYSTORE_PASSWORD` /
  `MURKA_KEY_PASSWORD`, as now); without it the SDK's `~/.android/debug.keystore` (password
  `android`), or, if missing, `~/.local/share/murka/debug-key.p12` made on first use. Output
  names unchanged (`-debug` suffix for the default key).
- `murka keygen` creates the PKCS#12 in Rust (no JDK needed any more), same rules and warning.
- `murka apk-check FILE`: package, version, label, ABIs, alignment of every entry, v2/v3 signature
  check, signer SHA-256; exit code 1 on any problem. `--template` adds the template checks of §5.1.
- No JDK, `zipalign`, `apksigner` or `keytool` is needed any more for exporting; the M12.1
  "Gradle builds the whole game APK" path is removed.

---

## 13. Android editor

### 13.1 JNI (`NativeBridge` / `EngineBridge`), new functions

```
exportCreate(): Long                                  // handle: Progress + cancel flag
exportRun(h: Long, request: String, storePassword: CharArray?, keyPassword: CharArray?): String
exportProgress(h: Long): Int                          // stage * 10000 + permille
exportCancel(h: Long)
exportClose(h: Long)
keystoreInspect(path: String, password: CharArray): String
keystoreCreate(path: String, password: CharArray, alias: String, name: String, days: Int): String
```

- `request` is a flat file in the engine's **value syntax** (written by the existing
  `DataSyntax.kt`, parsed by `murka-core`'s `parse_flat`; unknown keys are refused):

  ```
  mexport 1

  project = "/data/.../projects/<id>"
  template = "/data/.../cache/template/player-template.apk"
  libs = ["/data/app/.../base.apk"]
  abis = ["arm64-v8a", "armeabi-v7a"]
  key = "/data/.../no_backup/keys/<id>.p12"
  alias = "game"                      # optional: the only key of the file when left out
  outputDir = "/data/.../cache/export/<id>"
  defaultKey = false
  ```

  Rust names the output file (`apk_file_name(name, version, defaultKey)`), so the editor passes
  a folder, not a file. Package, name, version, orientation and icon are read by Rust from
  `project.mproj` (single source of truth; the editor saves first).
- Answers are JSON from `murka-core`'s writer: `{ok: true, output, size, package, versionName,
  versionCode, abis, certSha256, warnings, warningKinds}` (plus `name`; `warnings` are the
  CLI's texts, `warningKinds` their `WarningKind::name()` in the same order: `examplePackage`,
  `javaKeywordPackage`, `uppercasePackage`, `noIcon`; the editor words the known kinds itself,
  e.g. "choose one in Project settings → Game icon") or `{ok: false, kind, message, hints}`
  (plus `aliases` for `aliasNotFound`). `kind` is `ErrorKind::name()` in camelCase
  (`wrongPassword`, `keyPasswordNeeded`, `cancelled`, ...).
- `exportRun` blocks; it runs on `Dispatchers.IO`, the UI polls `exportProgress` every 100 ms.
  The functions are stateless or handle-based and callable on any thread, like the collision
  functions; one export at a time (`exportLock` in `EngineBridge`).
- E9: an optional `format = "aab"` (default `"apk"`) makes an app bundle; `template` is then
  the AAB kit, the output `<name>-<version>[-debug].aab`, and the answer has `format: "aab"`
  (every answer carries `format`).

### 13.2 Kotlin structure (`com.kbs.murkaengine.editor`)

| File | Role |
|------|------|
| `export/ExportRunner.kt` | saves files, syncs the run mirror (`WorkspaceSession.rustProjectDir()`), runs `checkProject`, copies the template asset to `cacheDir/template/player-template.apk` (again when the editor is updated), builds the request, calls JNI, polls progress, cancels |
| `export/KeyRegistry.kt` | `keys.json`, import/copy/delete, default key creation |
| `export/PasswordCache.kt` | in-memory passwords per key id (CharArray, wiped on clear) |
| `export/ApkInstaller.kt` | `PackageInstaller` session install, status receiver, user-action intent, error texts |
| `export/ProjectZip.kt` | project zip export/import (§14) |
| `settings/AppSettings.kt` | + last ABI choice (global), chosen key per project |
| `ui/export/ExportApkDialog.kt` | the mockup dialog (§13.3) |
| `ui/export/KeySheet.kt`, `CreateKeyDialog.kt`, `PasswordDialog.kt` | key choice, creation, passwords |
| `ui/export/ExportProgressSheet.kt`, `ExportResultSheet.kt` | progress with Cancel; result with Install / Save to… / Share |
| `ui/projects/ProjectSettingsScreen.kt` | the Export section: Build APK, Export project (.zip) (Build AAB comes with E9) |
| `ui/projects/ProjectListScreen.kt` | "Import project (.zip)" (top bar and empty list), "Export as .zip" in the card menu |
| `ui/projects/ProjectZipUi.kt` | zip export launcher, `ImportProjectDialog` |
| `util/JsonWriter.kt` | small JSON writer for `keys.json` |
| `engine/EngineBridge.kt`, player-core `NativeBridge.kt` | the new externals |

### 13.3 UI flow (mockup, built as proper Material 3 Expressive)

1. Project settings → **Build APK**. Changed files are saved first (like Run).
2. **Export APK dialog**:
   - **ABI** (connected button group): arm64-v8a / armeabi-v7a / **Both** (default on the first
     export; the last choice is remembered for all projects). An ABI missing from the editor APK
     is disabled with the reason. Choosing armeabi-v7a alone shows: "Google Play needs
     arm64-v8a, and many new phones run only 64-bit apps." On a 64-bit-only phone
     (`Build.SUPPORTED_32_BIT_ABIS` empty) the note says the APK will not install on this phone.
   - **Build type**: Bytecode VM (selected) / AOT (disabled, "not available yet").
   - **Signing**: a card "Default key (for testing)" or the chosen key (name, alias), with ">"
     opening the key sheet (choose, Import key…, Create key…). **Under the card, always visible
     (user request 2026-12-05): two buttons "Create key" (opens the Create key dialog, §11.2;
     the new key becomes the project's key) and "Choose key" (opens the key sheet: saved keys +
     "Import key file…")**; "Reset to default key" under them when an own key is chosen.
   - Debug-engine note when the editor is a debug build (§5.2).
   - Cancel / **Export APK**.
3. Password dialog if the chosen key has no password in the session.
4. **Progress sheet** (not dismissable, Cancel): "Checking scripts", "Packing files", "Adding the
   engine", "Signing". Script errors stop here and list the problems (tap = open the file at the
   line, like the console).
5. **Result sheet**: "Cat Runner 1.0.0 is ready (6.1 MB)", warnings (e.g. `com.example`), and
   **Install** / **Save to…** / **Share** (question 71, 73).

### 13.4 Install, save, share

- **Install**: `PackageInstaller` session (Google's recommended API; `ACTION_INSTALL_PACKAGE` is
  deprecated). Needs `<uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES"/>`
  in the editor manifest ("Apps targeting APIs greater than 25 must hold this permission",
  developer.android.com `Manifest.permission`). If `packageManager.canRequestPackageInstalls()`
  is false, a dialog explains and opens `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES` for
  MurkaEngine. Results are turned into plain messages: signature conflict ("A game with this
  package is installed with a different key: uninstall it first (its saves are lost), or export
  with the same key"), incompatible ABI, not enough space, cancelled.
  Google Play restricts this permission to some app categories; the editor is distributed
  outside Play for now, so it is fine (android-expert re-checks before any Play release).
- **Save to…**: `ACTION_CREATE_DOCUMENT`, MIME `application/vnd.android.package-archive`, the
  suggested name `<name>-<version>.apk` from Rust's `apk_file_name`.
- **Share**: `ACTION_SEND` through the editor's `FileProvider` (`androidx.core`, already in the
  editor; authority `com.kbs.murkaengine.files`, path `cache/export/`).
- The built APK stays at `cacheDir/export/<project id>/<file>.apk` until the next export of that
  project or the project's deletion (one APK per project; the system may clear the cache).

---

## 14. Project `.zip` export and import (moved from M13)

- **Export** (project settings and the project card menu): `ACTION_CREATE_DOCUMENT`
  (`application/zip`, `<name>.zip`), written with `java.util.zip.ZipOutputStream` straight from
  `ProjectStorage` (works for both backends). Left out: `.murka/`, the top-level `export/` and
  signing keys (the result mentions skipped keys). Hidden files such as `.gitignore` are kept
  (it is a backup).
- **Import** (project list): `ACTION_OPEN_DOCUMENT` for a zip. `project.mproj` must be at the root
  or inside exactly one top folder (zips made by PC tools). A dialog shows the game name (from
  the manifest, editable) and the storage choice "In the app" / "In a folder…" (D11). Safety:
  entry names with `..`, absolute paths or drive letters are refused (zip slip); backslashes
  become `/`; at most 60 000 entries; the declared total size is checked against free space
  (+50 MB) and written bytes are counted, stopping at the declared size of each entry (zip
  bombs); a failed import deletes the half-made project. A new project id is always made;
  a duplicate display name gets " (2)".
- Kotlin, not Rust: SAF streams and `ProjectStorage` are Kotlin-side, the desktop does not need
  it, and plain JVM unit tests cover it.

---

## 15. License notices in exported games

- `engine/assets/NOTICES.txt` (copied into `assets/engine/` of the template by
  `packEngineAssets`): MurkaEngine runtime, GPLv3 with the Game Exception (the text of
  `LICENSE-ADDITIONAL-TERMS.md` §1, so a game's own license is clearly allowed), then every
  third-party component in `libmurka.so` and the dex with its license text: Box2D (MIT),
  symphonia (MPL-2.0, with the source location `https://github.com/pdeljanov/Symphonia`, which
  MPL-2.0 §3.2 requires), the RustCrypto crates, glow, fontdue, png, zune-jpeg, etc.
  (MIT/Apache-2.0/Zlib; Apache-2.0 NOTICE texts where a crate has one), and the Kotlin standard
  library (Apache-2.0) left in the dex after R8. Noto Sans keeps its own `fonts/OFL.txt`.
- A file inside the APK satisfies MIT/Apache/Zlib/MPL/OFL ("included with all copies"). A
  visible licenses screen in games is not required and not added.
- `tools/check.sh` gets a step: `cargo tree -p murka-android --target aarch64-linux-android -e
  normal --prefix none` → crate names; fail if one is missing from `NOTICES.txt`.

---

## 16. AAB (feasibility, question 70)

Google Play accepts only AABs for new apps, so AAB matters for publishing; APK is what the user
tests with. What an AAB needs and how hard each part is on the phone:

| Part | Needed | Effort on the phone |
|------|--------|---------------------|
| `base/manifest/AndroidManifest.xml` in **protobuf XML** (aapt2 `--proto-format`) | patch package, version, label, orientation | Medium: a hand-written protobuf wire reader/writer for `XmlNode`/`XmlAttribute` (~300 lines, no `prost`) |
| `base/resources.pb` (proto resource table) + `base/res/**` | unchanged; icon PNGs replaced | Easy (prebuilt) |
| `base/dex/`, `base/assets/`, `base/lib/<abi>/` | from the template / editor / game | Easy (same as APK) |
| `BundleConfig.pb` | prebuilt by bundletool (`uncompressNativeLibraries`, 16 KB alignment) | Easy (prebuilt) |
| Signature | **JAR (v1) signing with `jarsigner`** — "You cannot use apksigner to sign your app bundle" (developer.android.com, build from the command line) | Medium: `META-INF/MANIFEST.MF`, `*.SF`, `*.RSA` (PKCS#7 SignedData written with `der`, ~250 lines) |
| Converting the APK's binary resources to proto on the phone | — | **Too heavy; avoided** by the prebuilt kit |

Plan if approved: Gradle builds the template's AAB (`bundleTemplate`); a task extracts an
**AAB kit** `player/player-aab-kit.zip` (proto manifest, `resources.pb`, `res/`, `BundleConfig.pb`,
dex, engine assets; ~0.5 MB, no libs) into the editor's assets. `murka-export::build_aab` = kit +
libs from the editor + game assets + proto manifest patch + JAR signature. Tests use
`bundletool validate` and `bundletool build-apks --mode=universal` + `apksigner verify` when a
`bundletool` jar is available (opt-in; it is ~30 MB, so not downloaded by default).
Estimated effort: about 60% of the APK work again, mostly the proto patcher and the JAR signer.

---

## 17. Error messages (examples)

Every error has a "what to do" line (the user's error-hints rule):

- `the password does not open this key file` → `hint: type the keystore password you chose when
  the key was made; passwords are case-sensitive`.
- `the key file has no key named "release"` → `hint: keys in this file: upload, game`.
- `this key file is a JCEKS keystore, which MurkaEngine cannot read` → `hint: convert it on a
  computer: keytool -importkeystore -srckeystore old.keystore -destkeystore new.p12
  -deststoretype pkcs12`.
- `the key is an EC key; MurkaEngine can sign only with RSA keys for now` → `hint: create a new
  key in MurkaEngine (Keys → Create key)`.
- `package name "my game" has a space in it` (the existing texts of `check_package`).
- `this MurkaEngine has no engine for armeabi-v7a` → `hint: choose arm64-v8a, or install the
  universal MurkaEngine APK`.
- `the game has 71 203 files; an APK can hold at most 60 000` → `hint: remove unused files or
  list them in exportExclude in project.mproj`.
- `the link art/cat.png points outside the project (to /home/me/cat.png)` → `hint: copy the
  file into the project instead of linking it, then delete the link art/cat.png`.
- `murka export` with a missing folder, a file or a folder without `project.mproj`: `the folder
  games/cat does not exist` → `hint: give the game's folder, the one that holds project.mproj`,
  `usage: murka export [options] <game_dir>`, `example: murka export examples/catgame`.

---

## 18. Size and disk use

| Item | Size |
|------|------|
| Template in the editor APK (no libs, R8 dex, font, notices) | ~0.5 MB (instead of ~4 MB compressed with libs) |
| `libmurka.so` release, per ABI (estimate from the debug build: arm64 5.9 MB, armv7 4.3 MB stripped; release + LTO smaller) | ~4–5 MB arm64, ~3–3.5 MB armv7 |
| Crypto code added to `libmurka.so` | ~0.3–0.5 MB per ABI |
| Exported APK, both ABIs | ~8–9 MB + game files (`.so` are stored uncompressed; the download from a store compresses them) |
| Exported APK, one ABI | ~4–5 MB + game |
| Phone disk during export | the output APK in `cacheDir` + the template copy (~0.5 MB); inputs are read in place |
| Dev machine tests | no Gradle in `cargo test`; the new crates add ~40–80 MB to `engine/target` |

---

## 19. Testing plan

**Rust, headless (`cargo test -p murka-export`, always run):**

1. ZIP: write → read round trip; every stored entry 4-aligned, `lib/**.so` 16384-aligned,
   `resources.arsc` stored and aligned; UTF-8 names; deterministic output (same input = same
   bytes); raw copy keeps CRC and sizes.
2. AXML: on a committed fixture `tests/fixtures/AndroidManifest.bin` made by `aapt2` (script
   `tools/gen-export-fixtures.sh`, run once by the coder, output committed, ~2 KB): unchanged
   write = identical bytes; each patch reads back; Cyrillic label; UTF-8 and UTF-16 pools;
   guard against package-derived values (a fixture with a provider authority must fail).
3. Pack rules: hidden, `export/`, keys, `exportExclude` globs, `game.index` content and order.
4. Signing: sign a mini APK (fixture template + fake lib), verify with our verifier; tamper one
   byte in each section → verification fails.
5. Keys: our PKCS#12 writer → our reader (always). Interop **when the tools exist** (skipped with
   a message otherwise): `keytool -genkeypair` JKS (`-storetype JKS`), PKCS#12 modern and legacy
   (`-J-Dkeystore.pkcs12.legacy`), `openssl pkcs12 -export` with and without `-legacy`; our file
   read by `keytool -list`. Key files are generated into a temp dir at test time (never
   committed: `.gitignore` blocks them on purpose).
6. Icon: output PNGs are 432 × 432, centre pixel = picture centre, margins = edge colors.
7. End to end: `build_apk` on `engine/tests/projects/two-buttons` with the fixture template;
   `murka apk-check` passes; **`apksigner verify --verbose --min-sdk-version 26`** and
   `zipalign -c -P 16 -v 4` from `$ANDROID_HOME/build-tools/36.0.0` when found (skip otherwise).
8. With a real template (`MURKA_TEMPLATE_APK=...`, opt-in): the template checks of §5.1.

**Kotlin unit tests (JVM, `:editor:testDebugUnitTest`):** project zip export/import (zip slip,
one top folder, size limits, skipped keys, name conflicts), key registry JSON, password cache
wiping, export dialog state (remembered ABI, disabled ABIs, AOT disabled), request writing.

**CLI tests (`murka-cli/tests/m15_export.rs`):** argument parsing, error texts, export of a fixture
project with `--template`/`--libs` fixtures, `murka keygen` + `murka export --keystore` with
`MURKA_KEYSTORE_PASSWORD`.

**Manual phone check (the user):** in the editor, BackTest → Build APK (Both, default key) →
Install → the game starts from the launcher with its name and icon, runs, survives rotation and
Back; Build APK again with version 2 → Install updates it; create own key → export → Install
shows the signature conflict message → uninstall → install works; armeabi-v7a-only export on the
phone; Save to… Downloads and install from the Files app; Share; project zip export → import into
"In the app" → runs.

---

## 20. Dependencies and licenses

All checked on crates.io (API, 2026-12-05) and in each repository's `Cargo.toml`/README; all are
in the `deny.toml` allowlist.

| Crate | Version | License | Why |
|-------|---------|---------|-----|
| `rsa` (RustCrypto) | 0.10 | MIT OR Apache-2.0 | RSA signing and key generation. 0.10 fixes RUSTSEC-2023-0071 (Marvin timing attack) by moving to `crypto-bigint` |
| `sha2`, `sha1` | 0.11 | MIT OR Apache-2.0 | SHA-256 digests; SHA-1 for JKS and legacy PKCS#12 |
| `hmac` | 0.13 | MIT OR Apache-2.0 | PKCS#12 MAC, PBKDF2 |
| `pbkdf2` | 0.13 | MIT OR Apache-2.0 | PBES2 key derivation |
| `aes`, `cbc` | 0.9, 0.2 | MIT OR Apache-2.0 | PBES2 AES-CBC |
| `des`, `rc2` | 0.9 | MIT OR Apache-2.0 | legacy PKCS#12 (3DES keys, RC2-40 certificates) |
| `getrandom` | 0.4 | MIT OR Apache-2.0 | randomness for keys, salts, IVs |
| `zeroize` | 1 | Apache-2.0 OR MIT | wiping passwords (already pulled by `rsa`) |
| `der` (via `rsa`'s `encoding`) | 0.8 | Apache-2.0 OR MIT | ASN.1 DER read/write |
| `flate2` (rust backend `miniz_oxide`), `crc32fast` | 1.1, 1.5 | MIT OR Apache-2.0 (`miniz_oxide`: MIT OR Zlib OR Apache-2.0) | deflate and CRC; **already in the tree** through `png` |

`cargo tree` of this set: 43 crates in total, about 30 new, all RustCrypto support crates
(`crypto-bigint`, `crypto-primes`, `cipher`, `digest`, `hybrid-array`, `pkcs1`, `pkcs8`, `spki`,
`const-oid`, `base64ct`, `pem-rfc7468`, `signature`, `typenum`, `cmov`, `ctutils`, `cpubits`, ...),
licensed MIT OR Apache-2.0 (`r-efi`, UEFI-only and never built: MIT OR Apache-2.0 OR
LGPL-2.1-or-later). Every license is GPLv3-compatible. The Android side adds no library
(`PackageInstaller`, `FileProvider` from `androidx.core` already present, `java.util.zip`).
Optional test tools, not linked: `keytool` (OpenJDK, GPLv2 + Classpath Exception), `openssl`
(Apache-2.0), `apksigner`/`zipalign` (Apache-2.0), `bundletool` (Apache-2.0).

---

## 21. Implementation phases

### E1 — Rust: crate, ZIP, packing

- New: `engine/crates/murka-export/{Cargo.toml, src/lib.rs, src/names.rs, src/zip/{mod,read,write}.rs, src/pack.rs}`.
- Change: `engine/Cargo.toml` (member + workspace deps), `deny.toml` if needed,
  `murka-cli/src/export.rs` (use `names.rs`; texts unchanged).
- Tests: `murka-export/tests/zip.rs`, `tests/pack.rs`.

### E2 — Rust: manifest, icon, unsigned APK

- New: `src/axml.rs`, `src/icon.rs`, `src/apk.rs` (`build_apk` without signing),
  `tools/gen-export-fixtures.sh`, `tests/fixtures/` (binary manifest, mini template APK),
  `tests/axml.rs`, `tests/icon.rs`.

### E3 — Rust: signing and keys

- New: `src/sign/{mod,v2,verify}.rs`, `src/keys/{mod,pkcs12,jks,cert}.rs`, `src/der.rs`,
  `tests/sign.rs`, `tests/keys.rs`, `tests/end_to_end.rs`.

### E4 — Desktop CLI and notices

- Change: `murka-cli/src/export.rs` (new export, keygen in Rust, Gradle only for the template),
  `murka-cli/src/main.rs` (`apk-check`, new flags, help), `murka-cli/tests/m15_export.rs`.
- New: `engine/assets/NOTICES.txt`; `tools/check.sh` notices step.
- Docs: ARCHITECTURE §14.1, §17 (crate table), §4 (crate list and graph), §3 layout; CLAUDE.md
  repository layout (architect).

### E5 — Gradle: template

- Change: `android/player/build.gradle.kts` (template build type, no `packGame` for it, label
  placeholder), `android/player/src/main/res/` (PNG icon layers, adaptive icon XML without
  monochrome), `android/player-core/build.gradle.kts` (template build type without `cargoNdk`),
  `android/editor/build.gradle.kts` (copy task into generated assets).
- Check: `murka apk-check --template` on the built template.

### E6 — Android: JNI and plumbing

- Change: `murka-android/Cargo.toml` (+ `murka-export`), `murka-android/src/export.rs` (new,
  platform-independent request parsing, answers JSON, handle), `src/android/jni.rs` (7 natives),
  `player-core/.../NativeBridge.kt`, `editor/.../engine/EngineBridge.kt`.
- New Kotlin: `export/ExportRunner.kt`, `export/KeyRegistry.kt`, `export/PasswordCache.kt`.

### E7 — Android: UI, install, save, share

- New: `ui/export/{ExportApkDialog, KeySheet, CreateKeyDialog, PasswordDialog,
  ExportProgressSheet, ExportResultSheet}.kt`, `export/ApkInstaller.kt`,
  `res/xml/file_paths.xml`.
- Change: `ProjectSettingsScreen.kt` (Export section), `AppSettings.kt`, `AndroidManifest.xml`
  (`REQUEST_INSTALL_PACKAGES` if 71a, `FileProvider`), `strings.xml`.

### E8 — Project zip

- New: `export/ProjectZip.kt`, `ui/projects/ImportProjectDialog.kt`, tests
  `ProjectZipTest.kt`. Change: `ProjectListScreen.kt`, `ProjectSettingsScreen.kt`,
  `ProjectRepository.kt`.

### E9 — AAB (only if question 70 = a or b)

- New: `src/aab/{mod,proto_xml,jar_sign}.rs`, Gradle `bundleTemplate` + kit task, "Build AAB"
  button and dialog (same as APK without Install).

Then the manual phone check (§19) and the docs pass (ARCHITECTURE §13.4/§19,
`editor-ui.md`).

### 21.1 Implementation notes (E5–E8, 2026-12-05)

Built as designed, with these differences and details:

- **Template (E5).** AGP shortens resource paths in release-like builds (`res/Gx.png`), which
  breaks the icon replacement; `android/gradle.properties` sets
  `android.enableResourceOptimizations=false` (AGP prints a deprecation warning; if AGP ever
  drops the flag, `apk-check --template` fails loudly). The template has 19 entries, about
  270 KB (classes.dex about 21 KB after R8). The player's `template` variant uses player-core's
  own `template` build type (no `matchingFallbacks`). The icon PNG layers are
  `res/mipmap-xxxhdpi/ic_launcher_{background,foreground}.png`; the old vector foreground and
  `values/colors.xml` are gone. The editor's `PlayerTemplateAsset` task copies
  `player-template-unsigned.apk` into generated assets as `player/player-template.apk`.
  **The template and the editor's `libmurka.so` must come from the same source** (R8 keeps
  `NativeBridge` by name, `RegisterNatives` must find every method).
- **JNI (E6).** As §13.1; `murka-android/src/export.rs` is platform-independent and unit-tested
  (request parsing, answers, progress codes, key creation, a full export with a runtime key in a
  temp dir). Passwords cross JNI as `char[]`, are copied into `Zeroizing` buffers and wiped on
  both sides. `keystoreCreate` refuses an existing file and writes `<file name>.part` (`k.p12.part`,
  created new, never over another file) then renames.
  `murka-android` now declares `rust-version = "1.89"` like `murka-export`.
- **Keys (E6).** `noBackupFilesDir/keys/`: `default.p12` (alias `androiddebugkey`, password
  `android`, made on the first export without an own key; not in the list) and `keys.json`
  (`{version: 1, keys: [...]}`; file names with `/`, `\` or a leading `.` are dropped when
  read). Imported files are copied first (at most 1 MB), then inspected with the password;
  only RSA keys of 2048 bits or more are offered; a file with several keys asks which one.
  The chosen key per project and the last ABI choice live in DataStore (`exportKey:<id>`,
  `exportAbi`); passwords only in `PasswordCache` (memory, `CharArray`, wiped on forget/clear;
  a wrong password forgets the cached one).
- **UI (E7).** `ExportApkFlow` hosts the dialog, the key sheet, Create key, the backup prompt,
  the password dialog and the progress/result sheets; the export itself runs in the app scope
  (`ExportRunner.state`), so rotation or leaving the screen does not stop it and its result
  shows when the project settings come back. Password fields are `OutlinedSecureTextField` with
  a plain `remember { TextFieldState() }` (never `rememberTextFieldState`, which is saveable),
  cleared when they leave the screen and copied into a `CharArray` on confirm. Compose puts the
  real text into the node's `EditableText` (read by accessibility services and UI dumps), so
  `PasswordField` overrides it with bullets of the same length while the password is hidden,
  like a View password field. The ABI buttons use `ChoiceGroup(singleLineLabels = true)`:
  without icons when a label does not fit next to one, stacked when it does not fit at all.
  The dialog has
  two columns from 600 dp width (landscape phones), one scrolling column otherwise. The
  "Create key" / "Choose key" buttons are always visible under the signing card; "Reset to
  default key" appears for an own key. After Create key a prompt offers "Save a copy…".
  A failed export with `wrongPassword` / `keyPasswordNeeded` offers "Try again", which asks the
  password again (with the key password field for JKS keys that have their own).
  Script errors open a problem list; a tap opens the file at the line in the workspace.
- **Install (E7).** `ApkInstaller`: `PackageInstaller` session (`MODE_FULL_INSTALL`,
  `openWrite("base.apk")`, `fsync`, commit with the IntentSender of a **mutable explicit**
  `PendingIntent` to the non-exported `InstallResultReceiver`: since target SDK 35 an immutable
  one makes `commit` throw, and Android 14 forbids mutable implicit ones).
  `STATUS_PENDING_USER_ACTION` is shown by the visible result sheet (`startActivity` of
  `EXTRA_INTENT` from the activity, `LocalActivity`), never from the receiver. The sheet reads
  one `StateFlow<InstallState>` (APK path, session id, status) on every composition: a status
  that is read only when a separately stored path matches is never subscribed to, and the
  sheet stays on Idle. Results of an older session are ignored; after the confirmation was
  started (`Confirming`) Install stays enabled, since a closed confirmation may send nothing.
  The system message is looked at before the status
  code (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` / `INCONSISTENT_CERTIFICATES` = another key,
  `VERSION_DOWNGRADE`, `NO_MATCHING_ABIS`).
- **Project zip (E8).** The zip has one top folder named after the game (unsafe characters
  become `_`), so unpacking it on a computer gives a folder. Import also ignores `__MACOSX/`
  and `.DS_Store`, skips `.murka/` and signing keys (the dialog says how many keys were left
  out), and on Android 14+ a `ZipException` from `ZipFile` for `..` or absolute entry names is
  reported as an unsafe zip. `ProjectStorage` gained streaming `writeFrom`/`readTo` (internal:
  temp file + fsync + rename; SAF: `openOutputStream("wt")`). The zip is first copied to
  `cacheDir/import/` (ZipFile needs a seekable file) and deleted when the dialog closes.
  `ProjectRepository.importZip` deletes a half-made project on failure and writes the manifest
  last. Deleting a project also deletes `cacheDir/export/<id>`.
- **Not done (then):** E9 (AAB, the "Build AAB" button); done in §21.2.

### 21.2 Implementation notes (E9, AAB, 2026-12-05)

User answer 70a: APK first, then AAB inside M15. Built as §16 planned, with these details:

- **Signature (checked against the official docs).** developer.android.com, *Build your app
  from the command line*: "You can sign your app from the command line, using `apksigner` for
  APKs or `jarsigner` for app bundles" and "You cannot use `apksigner` to sign your app bundle";
  Play Console help, *Use Play App Signing*: the upload key "must be an RSA key of 2048 bits or
  more" and is used "to sign your app bundle before uploading it". So an AAB carries a **JAR
  (v1) signature**, no APK Signing Block. `aab/jar_sign.rs` writes it the way the JAR File
  Specification describes: `META-INF/MANIFEST.MF` (a SHA-256 of every entry's uncompressed
  bytes), `META-INF/CERT.SF` (SHA-256 of the whole manifest, of its main section and of each
  entry's manifest section including its blank line) and `META-INF/CERT.RSA` (PKCS#7
  SignedData, detached, the certificate, `rsaEncryption` PKCS#1 v1.5 over the `.SF`, **no
  signed attributes**, like `apksigner`'s v1 signer; JDK 21's `jarsigner` adds signed
  attributes and SHA-384, both forms verify). CR LF line ends, 72-byte lines, continuation
  lines never split a UTF-8 character. The signature files are the **first entries** (some JAR
  readers find the manifest only there), so the entries are digested in a first pass and
  written in a second one; a file that changes in between stops the export. The output is
  deterministic (no time in the signature). The keys, the 2048-bit minimum and the passwords
  work exactly as for APKs.
- **Kit.** `:player:aabKit` (player `build.gradle.kts`, task class `AabKit`) takes the
  template variant's `SingleArtifact.BUNDLE` (`bundleTemplate`), checks it (manifest,
  `resources.pb`, dex, `BundleConfig.pb`, both icon layers; no `base/lib/`, no game) and
  rewrites it without JAR signature files and with fixed entry times as
  `player/build/outputs/aab-kit/player-aab-kit.zip`, **285 KB** (25 entries; the 222 KB
  font and the 17 KB notices are most of it; `BUNDLE-METADATA/` keeps the R8 mapping and the
  dependency list for Play). `BundleConfig.pb` comes from AGP: `uncompress_native_libraries`
  with `PAGE_ALIGNMENT_16K` and the usual no-compress globs (png, ogg, mp3, wav, ...), so the
  APKs Play makes match our APK rules. The editor's `PlayerTemplateAsset` task copies it next
  to the template as `player/player-aab-kit.zip`; `ExportRunner` copies it to
  `cacheDir/template/` (own install-time stamp).
- **Building (`aab/mod.rs`).** The protobuf manifest patch (`aab/proto_xml.rs`) keeps messages
  as raw field lists, so untouched parts round-trip byte for byte; attributes are found by
  resource id; text values get `value` (and a compiled `str` if aapt2 wrote one), numbers
  `value` + `prim.int_decimal_value` (`versionCode`, `screenOrientation` as
  `sensorLandscape`/`sensorPortrait`/`fullUser` + 6/7/13). The same guards as the binary patch: no
  debuggable/test-only kit, no value derived from the placeholder package. Export writes
  `base/assets.pb` (every asset folder, empty targeting, as AGP does) and `base/native.pb`
  (`lib/<abi>` with `Abi.alias` 3 / 2), so bundletool makes per-ABI split APKs. Libraries come
  from the editor APK (`--libs` on the desktop) and are deflated in the bundle (bundletool stores
  them again in the APKs). A game folder name with `#` is refused (bundletool reads it as
  device targeting, `textures#tcf_astc`); so are file names with line breaks. A bundle without
  arm64-v8a gets the warning `no64Bit`.
- **Checks.** `check_aab` / `murka aab-check [--kit]` (§12). Tests: `murka-export/tests/aab.rs`
  (fixtures `AndroidManifest*.pb` and `aab-kit.zip` from `tools/gen-export-fixtures.sh` with
  aapt2 `--proto-format`), unit tests in `aab/`, CLI tests in `murka-cli/tests/m15_export.rs`,
  `murka-android` request tests. Tool-gated: `jarsigner -verify` (JDK) always when installed;
  `bundletool validate` + `build-apks --mode=universal` + `apksigner verify` when
  `MURKA_BUNDLETOOL` names a bundletool jar or classpath (the Android Gradle plugin's own copy,
  `com.android.tools.build:bundletool:1.18.3` in the Gradle cache, Apache-2.0, works offline
  with its dependencies from the same cache; the Maven build has no aapt2 inside, so the SDK's
  aapt2 is passed). With the real kit (`MURKA_AAB_KIT`) all of them pass, and the universal APK
  has the game's package, label and 16 KB-aligned stored libraries.
- **Editor.** "Build AAB" next to "Build APK"; the same `ExportApkFlow` with an
  `ExportFormat` (Apk/Aab): dialog "Export AAB" with the upload-key notes, progress "Building the
  AAB", result sheet Save to… (`application/octet-stream`, `<name>-<version>.aab`) / Share, no
  Install. `ExportState.Running/Failed` and `ApkResult` carry the format. The request writes
  `format` only for bundles, so APK requests are unchanged.

---

## 22. Questions for the user

**70. When do we make AAB export (the file Google Play needs for new games)?**
- a) ⭐ First APK (E1–E8); right after it works, AAB as an extra step E9 inside M15 — *the APK
  proves the whole pipeline on the phone, AAB then reuses most of it.*
- b) APK and AAB together from the start.
- c) Only APK in version 1; AAB after version 1.

**71. Should the editor be able to install the exported game by itself ("Install" button)?**
- a) ⭐ Yes: MurkaEngine asks once for "Install unknown apps" permission, then one tap installs
  or updates the game — *fastest way to test on the phone; the editor is not on Google Play, so
  the permission is no problem.*
- b) No: save the APK and install it from the Files app (no extra permission).

**72. How should the game picture fill the launcher icon?**
- a) ⭐ The picture fills the whole icon; round icon shapes cut off its corners — *looks like a
  normal app icon on every phone.*
- b) The whole picture smaller, inside a circle, on a background color — *nothing is cut, but the
  picture looks small.*

**73. Where does the finished APK go?**
- a) ⭐ A result window with three buttons: Install, Save to… (you pick the folder), Share —
  *you choose each time; nothing piles up in your folders.*
- b) Always saved automatically into `Download/MurkaEngine/`, then the same buttons.
- c) A "Save as" window appears right away, before anything else.

### 22.1 User answers (2026-12-05)

- **70a:** APK first (E1–E8); AAB as step E9 inside M15 right after the APK works.
- **71a:** "Install" button; the editor asks once for "Install unknown apps".
- **72a:** the picture fills the whole adaptive icon; round masks cut its corners.
- **73a:** a result window with Install / Save to… / Share; nothing is saved automatically.
