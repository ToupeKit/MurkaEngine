//! `murka export` and `murka keygen` (`docs/ARCHITECTURE.md` §14.1): a game APK built on
//! this machine through the Gradle project in `android/` (user decision 10a), and a
//! keystore made with the JDK's `keytool`.
//!
//! - The project is checked first, like `murka check`; errors stop the export.
//! - The app's identity goes to Gradle as `-Pmurka.*` properties (package, label, version,
//!   orientation; `android/player/build.gradle.kts`). Text is sent as ASCII with `\uXXXX`
//!   escapes, so a Cyrillic name arrives intact whatever the locale of the Gradle JVM.
//! - Debug exports are signed by Gradle with the debug key. Release exports (`--keystore`)
//!   are built **unsigned** and signed here with the SDK's `zipalign` and `apksigner`, which
//!   read the passwords from environment variables of their own process (`env:` sources).
//!   The passwords therefore never reach Gradle (whose configuration cache and task history
//!   would keep its inputs on disk), the command lines (visible in `ps`), logs or the build
//!   folders.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::Instant;

use murka_core::Manifest;
use murka_core::manifest::{MANIFEST_FILE, Orientation};
use murka_lang::SourceMap;

/// Must match `android/player/build.gradle.kts` (a test compares them).
const COMPILE_SDK: u32 = 36;
const NDK_VERSION: &str = "27.2.12479018";
/// The build tools the Android plugin uses, and where `zipalign` and `apksigner` come from.
const BUILD_TOOLS: &str = "36.0.0";
const MIN_JDK: u32 = 17;
const RUST_TARGETS: [&str; 2] = ["aarch64-linux-android", "armv7-linux-androideabi"];

/// The passwords of a release export (and of `keygen`), read by `apksigner`/`keytool` from
/// their own environment.
pub(crate) const STORE_PASSWORD_ENV: &str = "MURKA_KEYSTORE_PASSWORD";
pub(crate) const KEY_PASSWORD_ENV: &str = "MURKA_KEY_PASSWORD";
/// Another `android/` folder than the one of this source checkout.
const ANDROID_DIR_ENV: &str = "MURKA_ANDROID_DIR";

/// The package names of MurkaEngine itself: a game must not take them.
const RESERVED_PACKAGES: [&str; 2] = ["com.kbs.murkaengine", "com.kbs.murkaengine.player"];
/// Reserved words of Java (and its literals): they are not valid package-name parts.
const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "_",
];
const PACKAGE_EXAMPLE: &str = "com.yourname.catgame";
const DEFAULT_ALIAS: &str = "game";

// ---- command line -----------------------------------------------------------------------

/// `murka export [--package ID] [--keystore FILE [--alias NAME]] <game_dir>`.
#[derive(Debug, PartialEq)]
pub(crate) struct ExportOptions {
    pub(crate) dir: PathBuf,
    pub(crate) package: Option<String>,
    pub(crate) keystore: Option<PathBuf>,
    pub(crate) alias: Option<String>,
}

/// `murka keygen [--alias NAME] [--name TEXT] <file>`.
#[derive(Debug, PartialEq)]
pub(crate) struct KeygenOptions {
    pub(crate) file: PathBuf,
    pub(crate) alias: String,
    pub(crate) name: String,
}

/// The value of `--flag VALUE`, given once.
fn flag_value(
    slot: &mut Option<OsString>,
    flag: &str,
    what: &str,
    value: Option<&OsString>,
) -> Result<(), String> {
    let value = value.ok_or(format!("'{flag}' needs {what}"))?;
    if slot.replace(value.clone()).is_some() {
        return Err(format!("'{flag}' is given twice"));
    }
    Ok(())
}

fn utf8(value: OsString, flag: &str) -> Result<String, String> {
    value
        .into_string()
        .map_err(|v| format!("'{flag}' {v:?} is not valid text"))
}

pub(crate) fn parse_export_args(args: &[OsString]) -> Result<ExportOptions, String> {
    let (mut dir, mut package, mut keystore, mut alias) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--package") => flag_value(
                &mut package,
                "--package",
                "a package name like com.yourname.catgame",
                it.next(),
            )?,
            Some("--keystore") => {
                flag_value(&mut keystore, "--keystore", "a keystore file", it.next())?
            }
            Some("--alias") => flag_value(
                &mut alias,
                "--alias",
                "the key's name in the keystore",
                it.next(),
            )?,
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {arg:?}")),
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg:?}")),
        }
    }
    if alias.is_some() && keystore.is_none() {
        return Err("'--alias' needs '--keystore FILE' (the key is in that keystore)".to_owned());
    }
    Ok(ExportOptions {
        dir: dir.ok_or("'export' needs <game_dir>")?,
        package: package.map(|p| utf8(p, "--package")).transpose()?,
        keystore: keystore.map(PathBuf::from),
        alias: alias.map(|a| utf8(a, "--alias")).transpose()?,
    })
}

pub(crate) fn parse_keygen_args(args: &[OsString]) -> Result<KeygenOptions, String> {
    let (mut file, mut alias, mut name) = (None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--alias") => flag_value(&mut alias, "--alias", "a name for the key", it.next())?,
            Some("--name") => flag_value(&mut name, "--name", "your name or studio", it.next())?,
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {arg:?}")),
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg:?}")),
        }
    }
    let alias = alias.map(|a| utf8(a, "--alias")).transpose()?;
    let alias = alias.unwrap_or_else(|| DEFAULT_ALIAS.to_owned());
    check_alias(&alias)?;
    Ok(KeygenOptions {
        file: file.ok_or("'keygen' needs <file>, for example my-games.jks")?,
        alias,
        name: name
            .map(|n| utf8(n, "--name"))
            .transpose()?
            .unwrap_or_else(|| "Unknown".to_owned()),
    })
}

fn check_alias(alias: &str) -> Result<(), String> {
    let ok = !alias.is_empty()
        && alias
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "key name {alias:?}: use Latin letters, digits, '_', '-' or '.' (example: --alias game)"
        ))
    }
}

// ---- package names and file names -----------------------------------------------------------

/// Checks an Android application id (`applicationId`): two or more parts separated by dots,
/// each starting with a Latin letter and made of Latin letters, digits and `_`. Returns
/// the warnings, or the error with an example.
pub(crate) fn check_package(id: &str) -> Result<Vec<String>, String> {
    // A very long name is not echoed whole in the messages.
    let shortened: String = if id.chars().count() > 60 {
        id.chars().take(60).chain(std::iter::once('…')).collect()
    } else {
        id.to_owned()
    };
    let shown = shortened.as_str();
    let fail = |problem: String| {
        Err(format!(
            "{problem}\n  example: package = \"{PACKAGE_EXAMPLE}\" in project.mproj, or \
             --package {PACKAGE_EXAMPLE}\n  note: the package name is the game's id on the \
             phone and in Google Play: two or more parts with dots between them, each \
             starting with a Latin letter; only a-z, A-Z, 0-9 and _"
        ))
    };
    if id.trim().is_empty() {
        return fail("the game has no package name".to_owned());
    }
    if id.chars().any(char::is_whitespace) {
        return fail(format!("package name {shown:?} has a space in it"));
    }
    if RESERVED_PACKAGES.contains(&id) || id.starts_with("com.kbs.murkaengine.") {
        return fail(format!(
            "package name {shown:?} belongs to MurkaEngine itself; choose your own"
        ));
    }
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() < 2 {
        return fail(format!(
            "package name {shown:?} needs at least two parts with a dot between them"
        ));
    }
    for part in &parts {
        let Some(first) = part.chars().next() else {
            return fail(format!(
                "package name {shown:?} has an empty part (two dots together, or a dot at the start or end)"
            ));
        };
        if let Some(bad) = part
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || *c == '_'))
        {
            return fail(format!(
                "package name {shown:?}: '{bad}' is not allowed, only Latin letters, digits and _"
            ));
        }
        if !first.is_ascii_alphabetic() {
            return fail(format!(
                "package name {shown:?}: the part '{part}' must start with a Latin letter"
            ));
        }
    }
    if id.len() > 150 {
        return fail(format!(
            "package name {shown:?} is too long ({} characters, at most 150)",
            id.len()
        ));
    }
    let mut warnings = Vec::new();
    if parts[0] == "com" && parts[1] == "example" {
        warnings.push(format!(
            "package name {shown:?} is fine for testing, but Google Play does not accept \
             com.example: choose your own before publishing (like {PACKAGE_EXAMPLE})"
        ));
    }
    if let Some(word) = parts
        .iter()
        .find(|p| JAVA_KEYWORDS.contains(&p.to_ascii_lowercase().as_str()))
    {
        warnings.push(format!(
            "package name {shown:?} has the part '{word}', a reserved word of Java; it may \
             break some Android tools: choose a different word (like {PACKAGE_EXAMPLE})"
        ));
    }
    if id.chars().any(|c| c.is_ascii_uppercase()) {
        warnings.push(format!(
            "package name {shown:?} has capital letters; package names are usually all lowercase"
        ));
    }
    Ok(warnings)
}

/// `<name>-<version>.apk` (debug: `<name>-<version>-debug.apk`). Characters that file
/// systems or shells dislike become `_`; letters of any script stay (`Котик_и_рыбки`).
pub(crate) fn apk_file_name(name: &str, version: &str, debug: bool) -> String {
    let suffix = if debug { "-debug" } else { "" };
    format!(
        "{}-{}{suffix}.apk",
        file_part(name, "game"),
        file_part(version, "0")
    )
}

fn file_part(text: &str, fallback: &str) -> String {
    const MAX_CHARS: usize = 80;
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_control() || c.is_whitespace() || "/\\:*?\"<>|'`$&;!#%{}[]~".contains(c) {
            '_'
        } else {
            c
        };
        if !(c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    let trimmed: String = out
        .trim_matches(['_', '.', '-'])
        .chars()
        .take(MAX_CHARS)
        .collect();
    let trimmed = trimmed.trim_end_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

// ---- Gradle --------------------------------------------------------------------------------

/// What one export asks Gradle to build. It holds no secrets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GradlePlan {
    /// Absolute path of the game project.
    pub(crate) game_dir: String,
    pub(crate) application_id: String,
    pub(crate) label: String,
    pub(crate) version_name: String,
    pub(crate) version_code: i64,
    pub(crate) orientation: Orientation,
    /// An unsigned release APK (signed afterwards by [`sign_apk`]) instead of a debug APK.
    pub(crate) release: bool,
}

impl GradlePlan {
    fn task(&self) -> &'static str {
        if self.release {
            ":player:assembleRelease"
        } else {
            ":player:assembleDebug"
        }
    }

    /// Where the Android plugin puts the APK, relative to `android/`.
    fn output(&self) -> &'static str {
        if self.release {
            "player/build/outputs/apk/release/player-release-unsigned.apk"
        } else {
            "player/build/outputs/apk/debug/player-debug.apk"
        }
    }
}

/// `\uXXXX` for everything that is not printable ASCII, and for `\` itself, so the value is
/// plain ASCII and `build.gradle.kts` decodes exactly the original text.
pub(crate) fn escape_property(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_ascii() && !c.is_ascii_control() && c != '\\' {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// The arguments of `gradlew` for `plan`.
pub(crate) fn gradle_args(plan: &GradlePlan) -> Vec<String> {
    let p = |name: &str, value: &str| format!("-Pmurka.{name}={}", escape_property(value));
    vec![
        "--console=plain".to_owned(),
        plan.task().to_owned(),
        p("game", &plan.game_dir),
        p("applicationId", &plan.application_id),
        p("label", &plan.label),
        p("versionName", &plan.version_name),
        p("versionCode", &plan.version_code.to_string()),
        p("orientation", plan.orientation.as_str()),
    ]
}

/// The `gradlew` process: the arguments of [`gradle_args`], `ANDROID_HOME` when only the
/// default SDK folder was found, and without the signing passwords (Gradle never needs
/// them).
fn gradle_command(android: &Path, tools: &Toolchain, plan: &GradlePlan) -> Command {
    let mut cmd = Command::new(android.join("gradlew"));
    cmd.current_dir(android)
        .args(gradle_args(plan))
        .env_remove(STORE_PASSWORD_ENV)
        .env_remove(KEY_PASSWORD_ENV)
        .env("CARGO_INCREMENTAL", "0")
        .stdin(Stdio::null());
    if tools.set_android_home {
        cmd.env("ANDROID_HOME", &tools.sdk);
    }
    if let Some(java_home) = &tools.java_home {
        cmd.env("JAVA_HOME", java_home);
    }
    cmd.env("PATH", tools.path_with_cargo());
    cmd
}

/// One line of Gradle's output, for [`Progress`].
enum Line {
    Out(String),
    Err(String),
}

/// A short live view of a long Gradle run: on a terminal one status line that is rewritten,
/// otherwise the tasks that really run, one per line.
struct Progress {
    tty: bool,
    start: Instant,
    told_cargo: bool,
}

impl Progress {
    fn elapsed(&self) -> String {
        let s = self.start.elapsed().as_secs();
        format!("{}:{:02}", s / 60, s % 60)
    }

    fn status(&self, text: &str) {
        let mut err = std::io::stderr();
        let text: String = text.chars().take(70).collect();
        let _ = write!(err, "\r\x1b[2K  [{}] {text}", self.elapsed());
        let _ = err.flush();
    }

    fn line(&mut self, line: &Line) {
        let (text, is_err) = match line {
            Line::Out(t) => (t.trim(), false),
            Line::Err(t) => (t.trim(), true),
        };
        if let Some(task) = text.strip_prefix("> Task ") {
            let mut parts = task.split_whitespace();
            let name = parts.next().unwrap_or_default();
            let skipped = parts.next().is_some();
            if name.contains("cargoNdk") && !self.told_cargo && !skipped {
                self.told_cargo = true;
                self.say(
                    "building the engine library for arm64-v8a and armeabi-v7a (cargo-ndk); \
                     the first time this takes a few minutes",
                );
            }
            if self.tty {
                self.status(name);
            } else if !skipped {
                eprintln!("  [{}] {name}", self.elapsed());
            }
        } else if is_err && self.tty {
            // cargo's progress ("Compiling murka-core ...") comes on stderr.
            if text.starts_with("Compiling") || text.starts_with("Building") {
                self.status(&format!("cargo: {text}"));
            }
        }
    }

    fn say(&self, text: &str) {
        if self.tty {
            eprint!("\r\x1b[2K");
        }
        eprintln!("  {text}");
    }

    fn done(&self) {
        if self.tty {
            eprint!("\r\x1b[2K");
        }
    }
}

/// Runs Gradle with a short progress view; on failure shows the end of its output.
fn run_gradle(mut cmd: Command) -> Result<(), String> {
    const KEEP_LINES: usize = 60;
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!(
                "cannot start Gradle ({}): {e}",
                cmd.get_program().to_string_lossy()
            )
        })?;
    let (tx, rx) = mpsc::channel();
    let readers = [
        child
            .stdout
            .take()
            .map(|s| reader(s, tx.clone(), Line::Out)),
        child
            .stderr
            .take()
            .map(|s| reader(s, tx.clone(), Line::Err)),
    ];
    drop(tx);
    let mut progress = Progress {
        tty: std::io::stderr().is_terminal(),
        start: Instant::now(),
        told_cargo: false,
    };
    let mut tail: std::collections::VecDeque<String> = Default::default();
    for line in rx {
        progress.line(&line);
        let (Line::Out(text) | Line::Err(text)) = line;
        if tail.len() == KEEP_LINES {
            tail.pop_front();
        }
        tail.push_back(text);
    }
    for r in readers.into_iter().flatten() {
        let _ = r.join();
    }
    let status = child.wait().map_err(|e| format!("Gradle: {e}"))?;
    progress.done();
    if status.success() {
        eprintln!("  Gradle finished in {}", progress.elapsed());
        return Ok(());
    }
    eprintln!("---- the last lines of Gradle's output ----");
    for line in &tail {
        eprintln!("{line}");
    }
    eprintln!("----");
    Err(format!(
        "the Gradle build failed ({status}); see its output above"
    ))
}

fn reader<R: Read + Send + 'static>(
    stream: R,
    tx: mpsc::Sender<Line>,
    wrap: fn(String) -> Line,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).split(b'\n') {
            let Ok(bytes) = line else { break };
            if tx
                .send(wrap(String::from_utf8_lossy(&bytes).into_owned()))
                .is_err()
            {
                break;
            }
        }
    })
}

// ---- tools on this machine ---------------------------------------------------------------------

/// The Android SDK, JDK and Rust tools an export needs.
#[derive(Debug)]
pub(crate) struct Toolchain {
    sdk: PathBuf,
    /// The SDK was found in its default folder, not through `ANDROID_HOME` or
    /// `local.properties`: Gradle must be told.
    set_android_home: bool,
    java_home: Option<PathBuf>,
    cargo_bin: Option<PathBuf>,
}

impl Toolchain {
    fn build_tool(&self, name: &str) -> PathBuf {
        self.sdk.join("build-tools").join(BUILD_TOOLS).join(name)
    }

    /// `PATH` with `~/.cargo/bin` in front, as `player-core`'s cargo-ndk task uses it.
    fn path_with_cargo(&self) -> OsString {
        let mut dirs: Vec<PathBuf> = self.cargo_bin.iter().cloned().collect();
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        std::env::join_paths(dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
    }

    /// Finds everything, or explains every missing part and how to install it.
    fn find(android: &Path, release: bool) -> Result<Toolchain, String> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut missing = Vec::new();

        let java_home = std::env::var_os("JAVA_HOME").map(PathBuf::from);
        let java = java_home
            .as_ref()
            .map(|h| h.join("bin/java"))
            .unwrap_or_else(|| PathBuf::from("java"));
        match java_major(&java) {
            Some(v) if v >= MIN_JDK => {}
            Some(v) => missing.push(format!(
                "Java {v} is too old: the Android build needs JDK {MIN_JDK} or newer\n    \
                 install it: sudo pacman -S jdk21-openjdk (then: sudo archlinux-java set java-21-openjdk)"
            )),
            None => missing.push(
                "no Java (JDK) found: install it with\n    sudo pacman -S jdk21-openjdk".to_owned(),
            ),
        }

        let (sdk, set_android_home) = find_sdk(android, home.as_deref());
        let sdkmanager = format!(
            "{}/cmdline-tools/latest/bin/sdkmanager",
            sdk.as_ref()
                .map_or("~/Android/Sdk".into(), |s| s.display().to_string())
        );
        match &sdk {
            None => missing.push(format!(
                "no Android SDK found (looked at ANDROID_HOME, ANDROID_SDK_ROOT, \
                 android/local.properties and ~/Android/Sdk)\n    install the command-line \
                 tools into ~/Android/Sdk/cmdline-tools/latest (developer.android.com/studio, \
                 \"Command line tools only\"), then:\n    {sdkmanager} \"platforms;android-{COMPILE_SDK}\" \
                 \"build-tools;{BUILD_TOOLS}\" \"ndk;{NDK_VERSION}\"\n    and set ANDROID_HOME=~/Android/Sdk"
            )),
            Some(sdk) => {
                for (path, package, what) in [
                    (
                        sdk.join(format!("platforms/android-{COMPILE_SDK}/android.jar")),
                        format!("platforms;android-{COMPILE_SDK}"),
                        format!("Android platform {COMPILE_SDK}"),
                    ),
                    (
                        sdk.join(format!("build-tools/{BUILD_TOOLS}/apksigner")),
                        format!("build-tools;{BUILD_TOOLS}"),
                        format!("Android build tools {BUILD_TOOLS}"),
                    ),
                    (
                        sdk.join(format!("ndk/{NDK_VERSION}/source.properties")),
                        format!("ndk;{NDK_VERSION}"),
                        format!("Android NDK {NDK_VERSION}"),
                    ),
                ] {
                    if !path.exists() {
                        missing.push(format!(
                            "{what} is missing in {}: install it with\n    {sdkmanager} \"{package}\"",
                            sdk.display()
                        ));
                    }
                }
                if release {
                    let zipalign = sdk.join(format!("build-tools/{BUILD_TOOLS}/zipalign"));
                    if !zipalign.exists() {
                        missing.push(format!(
                            "zipalign is missing in build tools {BUILD_TOOLS}: reinstall them with\n    \
                             {sdkmanager} \"build-tools;{BUILD_TOOLS}\""
                        ));
                    }
                }
            }
        }

        let cargo_bin = home
            .as_ref()
            .map(|h| h.join(".cargo/bin"))
            .filter(|d| d.join("cargo").exists());
        let tools = Toolchain {
            sdk: sdk.clone().unwrap_or_default(),
            set_android_home,
            java_home,
            cargo_bin,
        };
        let path = tools.path_with_cargo();
        let runs = |program: &str, args: &[&str]| -> Option<String> {
            let out = Command::new(program)
                .args(args)
                .env("PATH", &path)
                .stdin(Stdio::null())
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        };
        if runs("cargo", &["--version"]).is_none() {
            missing.push(
                "Rust (cargo) is missing: install rustup with\n    sudo pacman -S rustup && \
                 rustup default stable"
                    .to_owned(),
            );
        } else if runs("cargo", &["ndk", "--version"]).is_none() {
            missing.push(
                "cargo-ndk is missing: install it with\n    cargo install cargo-ndk".to_owned(),
            );
        }
        if let Some(installed) = runs("rustup", &["target", "list", "--installed"]) {
            let absent: Vec<&str> = RUST_TARGETS
                .into_iter()
                .filter(|t| !installed.lines().any(|l| l.trim() == *t))
                .collect();
            if !absent.is_empty() {
                missing.push(format!(
                    "Rust targets for Android are missing: install them with\n    rustup target add {}",
                    absent.join(" ")
                ));
            }
        }
        if missing.is_empty() {
            Ok(tools)
        } else {
            Err(format!(
                "this machine cannot build Android apps yet:\n  - {}",
                missing.join("\n  - ")
            ))
        }
    }
}

/// The major version of `java -version` (`"21.0.1"` → 21, `"1.8.0"` → 8).
fn java_major(java: &Path) -> Option<u32> {
    let out = Command::new(java)
        .arg("-version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_java_version(&String::from_utf8_lossy(&out.stderr))
}

fn parse_java_version(text: &str) -> Option<u32> {
    let quoted = text.split('"').nth(1)?;
    let mut numbers = quoted.split(['.', '_', '-', '+']);
    let first: u32 = numbers.next()?.parse().ok()?;
    if first == 1 {
        numbers.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// The SDK folder and whether Gradle must be told about it (`ANDROID_HOME`).
fn find_sdk(android: &Path, home: Option<&Path>) -> (Option<PathBuf>, bool) {
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(dir) = std::env::var_os(var).map(PathBuf::from) {
            if dir.is_dir() {
                return (Some(dir), false);
            }
        }
    }
    if let Ok(text) = std::fs::read_to_string(android.join("local.properties")) {
        if let Some(dir) = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("sdk.dir="))
            .map(|d| PathBuf::from(d.trim()))
            .filter(|d| d.is_dir())
        {
            return (Some(dir), false);
        }
    }
    let default = home.map(|h| h.join("Android/Sdk")).filter(|d| d.is_dir());
    let found = default.is_some();
    (default, found)
}

/// The Gradle project: `MURKA_ANDROID_DIR`, or `android/` of the source checkout this
/// binary was built from.
fn android_dir() -> Result<PathBuf, String> {
    let dir = std::env::var_os(ANDROID_DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android"));
    if dir.join("gradlew").is_file() && dir.join("player/build.gradle.kts").is_file() {
        Ok(dir.canonicalize().unwrap_or(dir))
    } else {
        Err(format!(
            "the MurkaEngine Android build project (android/gradlew) is not at {}; \
             murka export works from a MurkaEngine source folder (set {ANDROID_DIR_ENV} to \
             its android/ folder)",
            dir.display()
        ))
    }
}

// ---- passwords ---------------------------------------------------------------------------

/// Turns terminal echo back on when dropped.
struct EchoOff;

impl Drop for EchoOff {
    fn drop(&mut self) {
        let _ = Command::new("stty")
            .arg("echo")
            .stdin(Stdio::inherit())
            .status();
    }
}

/// A password from `env`, or typed on the terminal without echo.
fn read_secret(prompt: &str, env: &str) -> Result<String, String> {
    if let Some(value) = std::env::var_os(env) {
        return value
            .into_string()
            .map_err(|_| format!("{env} is not valid text"));
    }
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "{prompt}: no terminal to ask on; set the environment variable {env}"
        ));
    }
    eprint!("{prompt}: ");
    let _ = std::io::stderr().flush();
    let hidden = Command::new("stty")
        .arg("-echo")
        .stdin(Stdio::inherit())
        .status()
        .is_ok_and(|s| s.success());
    if !hidden {
        eprintln!();
        return Err(format!(
            "cannot hide the typed password (stty failed); set the environment variable {env} instead"
        ));
    }
    let guard = EchoOff;
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    drop(guard);
    eprintln!();
    read.map_err(|e| format!("cannot read the password: {e}"))?;
    let password = line.trim_end_matches(['\n', '\r']).to_owned();
    if password.is_empty() {
        return Err("no password typed".to_owned());
    }
    Ok(password)
}

// ---- release signing -----------------------------------------------------------------------

/// The `apksigner sign` arguments: the passwords come from apksigner's environment
/// (`env:` sources), never from the command line.
pub(crate) fn apksigner_args(
    keystore: &Path,
    alias: Option<&str>,
    input: &Path,
    output: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["sign".into(), "--ks".into(), keystore.into()];
    // Without an alias apksigner takes the keystore's only key.
    if let Some(alias) = alias {
        args.extend(["--ks-key-alias".into(), alias.into()]);
    }
    args.extend([
        "--ks-pass".into(),
        format!("env:{STORE_PASSWORD_ENV}").into(),
        "--key-pass".into(),
        format!("env:{KEY_PASSWORD_ENV}").into(),
        "--out".into(),
        output.into(),
        input.into(),
    ]);
    args
}

const MIN_PASSWORD: usize = 6;

struct Passwords {
    store: String,
    key: String,
}

fn ask_passwords() -> Result<Passwords, String> {
    let store = read_secret("Keystore password", STORE_PASSWORD_ENV)?;
    let key = if std::env::var_os(KEY_PASSWORD_ENV).is_some() {
        read_secret("Key password", KEY_PASSWORD_ENV)?
    } else if std::env::var_os(STORE_PASSWORD_ENV).is_some() || !std::io::stdin().is_terminal() {
        // Scripted: the key has the keystore's password unless MURKA_KEY_PASSWORD says
        // otherwise (keystores made by `murka keygen` always do).
        store.clone()
    } else {
        match read_secret(
            "Key password (just Enter: the same as the keystore password)",
            KEY_PASSWORD_ENV,
        ) {
            Ok(key) => key,
            Err(e) if e == "no password typed" => store.clone(),
            Err(e) => return Err(e),
        }
    };
    Ok(Passwords { store, key })
}

/// zipalign (4-byte entries, 16 KB pages for the native libraries) and then apksigner
/// (v2 + v3 for minSdk 26), then a verification.
fn sign_apk(
    tools: &Toolchain,
    unsigned: &Path,
    out: &Path,
    keystore: &Path,
    alias: Option<&str>,
    passwords: &Passwords,
) -> Result<(), String> {
    let aligned = out.with_extension("aligned.tmp");
    let status = Command::new(tools.build_tool("zipalign"))
        .args(["-P", "16", "-f", "4"])
        .arg(unsigned)
        .arg(&aligned)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run zipalign: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&aligned);
        return Err(format!("zipalign failed ({status})"));
    }
    let mut sign = Command::new(tools.build_tool("apksigner"));
    sign.args(apksigner_args(keystore, alias, &aligned, out))
        .env(STORE_PASSWORD_ENV, &passwords.store)
        .env(KEY_PASSWORD_ENV, &passwords.key)
        .stdin(Stdio::null());
    if let Some(java_home) = &tools.java_home {
        sign.env("JAVA_HOME", java_home);
    }
    let signed = sign.output();
    let _ = std::fs::remove_file(&aligned);
    let signed = signed.map_err(|e| format!("cannot run apksigner: {e}"))?;
    if !signed.status.success() {
        let _ = std::fs::remove_file(out);
        // apksigner prints Java stack traces; their "at ..." lines say nothing to a user.
        let text: String = String::from_utf8_lossy(&signed.stderr)
            .lines()
            .filter(|l| !l.trim_start().starts_with("at ") && !l.trim_start().starts_with("..."))
            .collect::<Vec<_>>()
            .join("\n");
        let hint = if text.contains("password") || text.contains("Password") {
            "\n  note: a wrong keystore or key password?"
        } else if text.contains("alias") || text.contains("more than one") {
            "\n  note: the keystore has several keys: choose one with --alias NAME"
        } else {
            ""
        };
        return Err(format!("signing failed: {}{hint}", text.trim()));
    }
    let verified = Command::new(tools.build_tool("apksigner"))
        .args(["verify"])
        .arg(out)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run apksigner: {e}"))?;
    if !verified.status.success() {
        return Err(format!(
            "the signed APK does not verify: {}",
            String::from_utf8_lossy(&verified.stderr).trim()
        ));
    }
    Ok(())
}

// ---- murka export --------------------------------------------------------------------------

fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut sources = SourceMap::new();
    let id = sources.add(MANIFEST_FILE, text.clone());
    Manifest::parse(id, &text)
        .map(|(m, _)| m)
        .map_err(|d| murka_lang::render_diagnostics(&d, &sources))
}

/// Is `inner` inside `outer` (both made absolute when they exist)?
fn is_inside(inner: &Path, outer: &Path) -> bool {
    match (inner.canonicalize(), outer.canonicalize()) {
        (Ok(i), Ok(o)) => i.starts_with(o),
        _ => false,
    }
}

pub(crate) fn export(o: &ExportOptions) -> ExitCode {
    match try_export(o) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("murka export: {message}");
            ExitCode::FAILURE
        }
    }
}

fn try_export(o: &ExportOptions) -> Result<(), String> {
    let dir = o
        .dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", o.dir.display()))?;
    eprintln!("checking {} ...", o.dir.display());
    if !crate::check_game_ok(&dir) {
        return Err("the project has errors (above); fix them and export again".to_owned());
    }
    let manifest = read_manifest(&dir)?;
    let package = o
        .package
        .clone()
        .unwrap_or_else(|| manifest.package.clone());
    for warning in check_package(&package)? {
        eprintln!("warning: {warning}");
    }
    if manifest.name.trim().is_empty() {
        return Err(
            "project.mproj has no game name: write one, like name = \"My Game\"".to_owned(),
        );
    }
    if manifest.version.trim().is_empty() {
        return Err("project.mproj has no version: write one, like version = \"1.0.0\"".to_owned());
    }
    let game_dir = dir
        .to_str()
        .ok_or(format!(
            "the folder {} has a name that is not valid text",
            dir.display()
        ))?
        .to_owned();
    if let Some(keystore) = &o.keystore {
        if !keystore.is_file() {
            return Err(format!(
                "keystore {} not found (make one with: murka keygen my-games.jks)",
                keystore.display()
            ));
        }
        if is_inside(keystore, &dir) {
            eprintln!(
                "warning: the keystore is inside the game folder; it is never packed into the \
                 APK, but keep it somewhere else so it is not shared with the project"
            );
        }
    }
    let android = android_dir()?;
    let release = o.keystore.is_some();
    let tools = Toolchain::find(&android, release)?;
    // Asked before the long build, so nobody comes back to a waiting prompt.
    let passwords = if release {
        let passwords = ask_passwords()?;
        for (what, value) in [("keystore", &passwords.store), ("key", &passwords.key)] {
            if value.chars().count() < MIN_PASSWORD {
                return Err(format!(
                    "the {what} password is empty or too short (at least {MIN_PASSWORD} \
                     characters, the same rule as `murka keygen`); nothing was built"
                ));
            }
        }
        Some(passwords)
    } else {
        None
    };

    let plan = GradlePlan {
        game_dir,
        application_id: package.clone(),
        label: manifest.name.clone(),
        version_name: manifest.version.clone(),
        version_code: manifest.version_code,
        orientation: manifest.display.orientation,
        release,
    };
    eprintln!(
        "building {} {} ({}, {}) with Gradle in {} ...",
        package,
        manifest.version,
        if release { "release" } else { "debug" },
        plan.orientation.as_str(),
        android.display()
    );
    run_gradle(gradle_command(&android, &tools, &plan))?;

    let built = android.join(plan.output());
    if !built.is_file() {
        return Err(format!("Gradle did not make {}", built.display()));
    }
    let export_dir = dir.join("export");
    std::fs::create_dir_all(&export_dir).map_err(|e| format!("{}: {e}", export_dir.display()))?;
    let out = export_dir.join(apk_file_name(&manifest.name, &manifest.version, !release));
    match (&o.keystore, &passwords) {
        (Some(keystore), Some(passwords)) => {
            eprintln!("signing with {} ...", keystore.display());
            sign_apk(
                &tools,
                &built,
                &out,
                keystore,
                o.alias.as_deref(),
                passwords,
            )?;
        }
        _ => {
            std::fs::copy(&built, &out).map_err(|e| format!("{}: {e}", out.display()))?;
        }
    }
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!("{}", out.display());
    eprintln!(
        "done: {} ({:.1} MB), package {package}, version {} ({})",
        out.display(),
        size as f64 / 1_000_000.0,
        manifest.version,
        manifest.version_code
    );
    eprintln!(
        "install on a phone (USB debugging on): adb install -r \"{}\"",
        out.display()
    );
    if !release {
        eprintln!(
            "note: a debug build, for testing; to publish, sign a release build with your own \
             key: murka export --keystore my-games.jks {}",
            o.dir.display()
        );
    }
    if o.package.is_some() && o.package.as_deref() != Some(manifest.package.as_str()) {
        eprintln!(
            "note: to keep this package name, write package = \"{package}\" in project.mproj"
        );
    }
    Ok(())
}

// ---- murka keygen --------------------------------------------------------------------------

/// The distinguished name of the certificate: `CN=<name>`, with RFC 2253 escapes.
pub(crate) fn dname(name: &str) -> String {
    let mut out = String::from("CN=");
    for c in name.trim().chars().filter(|c| !c.is_control()) {
        if ",+\"\\<>;=#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    if out == "CN=" {
        out.push_str("Unknown");
    }
    out
}

pub(crate) fn keygen(o: &KeygenOptions) -> ExitCode {
    match try_keygen(o) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("murka keygen: {message}");
            ExitCode::FAILURE
        }
    }
}

fn try_keygen(o: &KeygenOptions) -> Result<(), String> {
    if o.file.exists() {
        return Err(format!(
            "{} already exists; a keystore is never overwritten (losing a key means you can \
             never update your games)",
            o.file.display()
        ));
    }
    if let Some(parent) = o.file.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !parent.is_dir() {
            return Err(format!("the folder {} does not exist", parent.display()));
        }
    }
    let keytool = std::env::var_os("JAVA_HOME")
        .map(|h| PathBuf::from(h).join("bin/keytool"))
        .filter(|k| k.exists())
        .unwrap_or_else(|| PathBuf::from("keytool"));
    let password = match std::env::var_os(STORE_PASSWORD_ENV) {
        Some(_) => read_secret("Password", STORE_PASSWORD_ENV)?,
        None => {
            eprintln!(
                "Choose a password for the keystore (at least 6 characters; it is not shown)."
            );
            let first = read_secret("Password", STORE_PASSWORD_ENV)?;
            let again = read_secret("Password again", STORE_PASSWORD_ENV)?;
            if first != again {
                return Err("the two passwords are different; nothing was made".to_owned());
            }
            first
        }
    };
    if password.chars().count() < 6 {
        return Err("the password must have at least 6 characters".to_owned());
    }
    let out = Command::new(&keytool)
        .args(keytool_args(o))
        .env(STORE_PASSWORD_ENV, &password)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            format!("cannot run keytool ({e}); it comes with the JDK: sudo pacman -S jdk21-openjdk")
        })?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&o.file);
        return Err(format!(
            "keytool failed: {}{}",
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    restrict_to_owner(&o.file);
    eprintln!(
        "\n\
         ==========================================================================\n\
         Made the keystore {} (key name '{}').\n\
         \n\
         KEEP IT SAFE. Back up this file and its password now (another disk, a USB\n\
         stick, a password manager). If you lose either, you can NEVER publish an\n\
         update of a game signed with it. Never share it, never put it in a game\n\
         folder or a git repository (*.jks and *.keystore are ignored there).\n\
         \n\
         Use it: murka export --keystore {} <game_dir>\n\
         ==========================================================================",
        o.file.display(),
        o.alias,
        o.file.display()
    );
    Ok(())
}

/// `keytool -genkeypair` for a PKCS12 keystore (the key has the keystore's password); the
/// password is read from keytool's environment.
pub(crate) fn keytool_args(o: &KeygenOptions) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-genkeypair",
        "-noprompt",
        "-storetype",
        "PKCS12",
        "-keyalg",
        "RSA",
        "-keysize",
        "2048",
        // About 27 years: Google Play needs keys valid until after 2033.
        "-validity",
        "10000",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.extend([
        "-keystore".into(),
        o.file.clone().into(),
        "-alias".into(),
        o.alias.clone().into(),
        "-dname".into(),
        dname(&o.name).into(),
        "-storepass:env".into(),
        STORE_PASSWORD_ENV.into(),
        "-keypass:env".into(),
        STORE_PASSWORD_ENV.into(),
    ]);
    args
}

#[cfg(unix)]
fn restrict_to_owner(file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_to_owner(_file: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_export_and_keygen_options() {
        let o = parse_export_args(&os(&["--package", "com.a.b", "game"])).unwrap();
        assert_eq!(
            o,
            ExportOptions {
                dir: "game".into(),
                package: Some("com.a.b".into()),
                keystore: None,
                alias: None,
            }
        );
        let o = parse_export_args(&os(&["g", "--keystore", "k.jks", "--alias", "x"])).unwrap();
        assert_eq!(o.keystore, Some("k.jks".into()));
        assert_eq!(o.alias.as_deref(), Some("x"));
        assert!(parse_export_args(&os(&[])).is_err());
        assert!(parse_export_args(&os(&["g", "--package"])).is_err());
        assert!(parse_export_args(&os(&["g", "--alias", "x"])).is_err());
        assert!(parse_export_args(&os(&["g", "h"])).is_err());
        assert!(parse_export_args(&os(&["g", "--fast"])).is_err());
        assert!(parse_export_args(&os(&["--package", "a.b", "--package", "c.d", "g"])).is_err());

        let k = parse_keygen_args(&os(&["my.jks"])).unwrap();
        assert_eq!((k.alias.as_str(), k.name.as_str()), ("game", "Unknown"));
        let k =
            parse_keygen_args(&os(&["--alias", "studio", "my.jks", "--name", "Мурка"])).unwrap();
        assert_eq!((k.alias.as_str(), k.name.as_str()), ("studio", "Мурка"));
        assert!(parse_keygen_args(&os(&[])).is_err());
        assert!(parse_keygen_args(&os(&["--alias", "a b", "k.jks"])).is_err());
    }

    #[test]
    fn package_names() {
        for good in [
            "com.yourname.catgame",
            "org.games.cat_2",
            "a.b",
            "Com.Big.Game",
        ] {
            assert!(check_package(good).is_ok(), "{good}");
        }
        assert!(check_package("com.yourname.catgame").unwrap().is_empty());
        let warn = check_package("com.example.catgame").unwrap();
        assert!(
            warn.len() == 1 && warn[0].contains("Google Play"),
            "{warn:?}"
        );
        assert!(check_package("Com.Big.Game").unwrap()[0].contains("lowercase"));
        for (bad, why) in [
            ("", "no package name"),
            ("   ", "no package name"),
            ("catgame", "at least two parts"),
            ("com..cat", "empty part"),
            (".com.cat", "empty part"),
            ("com.cat.", "empty part"),
            ("com.1cat", "must start with a Latin letter"),
            ("com._cat", "must start with a Latin letter"),
            ("com.котик", "'к' is not allowed"),
            ("com.cat-game", "'-' is not allowed"),
            ("com.my game", "space"),
            ("com.kbs.murkaengine", "MurkaEngine itself"),
            ("com.kbs.murkaengine.player", "MurkaEngine itself"),
            ("com.kbs.murkaengine.editor2", "MurkaEngine itself"),
        ] {
            let e = check_package(bad).expect_err(bad);
            assert!(e.contains(why), "{bad}: {e}");
            // Every error shows how to write it.
            assert!(
                e.contains("example: package = \"com.yourname.catgame\""),
                "{e}"
            );
        }
        let long = format!("com.{}", "a".repeat(200));
        assert!(check_package(&long).unwrap_err().contains("too long"));
    }

    #[test]
    fn apk_file_names() {
        assert_eq!(
            apk_file_name("Котик и рыбки", "1.0.0", true),
            "Котик_и_рыбки-1.0.0-debug.apk"
        );
        assert_eq!(apk_file_name("Cat", "2.1", false), "Cat-2.1.apk");
        assert_eq!(apk_file_name("a/b\\c:d*e?", "1", false), "a_b_c_d_e-1.apk");
        assert_eq!(apk_file_name("../../etc", "1", false), "etc-1.apk");
        assert_eq!(apk_file_name("  ", "", false), "game-0.apk");
        assert_eq!(
            apk_file_name("\"$HOME\"; rm -rf", "1 beta", false),
            "HOME_rm_-rf-1_beta.apk"
        );
        let long = apk_file_name(&"я".repeat(300), "1", false);
        assert!(long.chars().count() < 100 && long.len() < 255, "{long}");
        assert!(!apk_file_name(".hidden", "1", false).starts_with('.'));
    }

    #[test]
    fn properties_are_ascii_and_round_trip() {
        assert_eq!(escape_property("Cat"), "Cat");
        assert_eq!(escape_property("Кот"), "\\u041a\\u043e\\u0442");
        assert_eq!(escape_property("a\\u0041"), "a\\u005cu0041");
        assert_eq!(escape_property("🐱"), "\\ud83d\\udc31");
        assert_eq!(escape_property("a\nb"), "a\\u000ab");
        // The decoding of build.gradle.kts, in Rust.
        let decode = |s: &str| {
            let mut units = Vec::new();
            let mut rest = s;
            while !rest.is_empty() {
                if let Some(hex) = rest.strip_prefix("\\u") {
                    units.push(u16::from_str_radix(&hex[..4], 16).unwrap());
                    rest = &hex[4..];
                } else {
                    let c = rest.chars().next().unwrap();
                    units.push(c as u16);
                    rest = &rest[c.len_utf8()..];
                }
            }
            String::from_utf16(&units).unwrap()
        };
        for text in [
            "Котик и рыбки",
            "a\\u0041 \\ b",
            "🐱 cat's \"game\" & <x>",
            "/home/я/игры",
        ] {
            let escaped = escape_property(text);
            assert!(escaped.is_ascii(), "{escaped}");
            assert_eq!(decode(&escaped), text);
        }
    }

    fn plan(release: bool) -> GradlePlan {
        GradlePlan {
            game_dir: "/home/u/Игры/cat".into(),
            application_id: "com.yourname.cat".into(),
            label: "Котик".into(),
            version_name: "1.2.0".into(),
            version_code: 7,
            orientation: Orientation::Landscape,
            release,
        }
    }

    #[test]
    fn gradle_arguments() {
        let args = gradle_args(&plan(false));
        assert_eq!(
            args,
            [
                "--console=plain",
                ":player:assembleDebug",
                "-Pmurka.game=/home/u/\\u0418\\u0433\\u0440\\u044b/cat",
                "-Pmurka.applicationId=com.yourname.cat",
                "-Pmurka.label=\\u041a\\u043e\\u0442\\u0438\\u043a",
                "-Pmurka.versionName=1.2.0",
                "-Pmurka.versionCode=7",
                "-Pmurka.orientation=landscape",
            ]
        );
        assert_eq!(gradle_args(&plan(true))[1], ":player:assembleRelease");
        assert!(gradle_args(&plan(true)).iter().all(|a| a.is_ascii()));
        assert!(plan(true).output().ends_with("player-release-unsigned.apk"));
    }

    #[test]
    fn secrets_stay_out_of_command_lines_and_gradle() {
        let secret = "hunter2-very-secret";
        let tools = Toolchain {
            sdk: "/sdk".into(),
            set_android_home: true,
            java_home: None,
            cargo_bin: None,
        };
        let cmd = gradle_command(Path::new("/a"), &tools, &plan(true));
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.iter()
                .all(|a| !a.contains(secret) && !a.to_lowercase().contains("password"))
        );
        let envs: Vec<_> = cmd.get_envs().collect();
        // Removed from Gradle's environment even when the user exported them.
        for var in [STORE_PASSWORD_ENV, KEY_PASSWORD_ENV] {
            assert!(envs.contains(&(std::ffi::OsStr::new(var), None)), "{var}");
        }
        assert!(envs.contains(&(
            std::ffi::OsStr::new("ANDROID_HOME"),
            Some(std::ffi::OsStr::new("/sdk"))
        )));

        let signer = apksigner_args(
            Path::new("k.jks"),
            Some("game"),
            Path::new("in.apk"),
            Path::new("out.apk"),
        );
        let signer: Vec<String> = signer
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            signer,
            [
                "sign",
                "--ks",
                "k.jks",
                "--ks-key-alias",
                "game",
                "--ks-pass",
                "env:MURKA_KEYSTORE_PASSWORD",
                "--key-pass",
                "env:MURKA_KEY_PASSWORD",
                "--out",
                "out.apk",
                "in.apk",
            ]
        );
        assert!(
            !apksigner_args(Path::new("k"), None, Path::new("i"), Path::new("o"))
                .contains(&OsString::from("--ks-key-alias"))
        );

        let keygen = KeygenOptions {
            file: "k.jks".into(),
            alias: "game".into(),
            name: "Me".into(),
        };
        let args: Vec<String> = keytool_args(&keygen)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let at = args.iter().position(|a| a == "-storepass:env").unwrap();
        assert_eq!(args[at + 1], STORE_PASSWORD_ENV);
        assert!(args.contains(&"CN=Me".to_owned()));
    }

    #[test]
    fn certificate_names_are_escaped() {
        assert_eq!(dname("Мурка Studio"), "CN=Мурка Studio");
        assert_eq!(dname("A, B=C"), "CN=A\\, B\\=C");
        assert_eq!(dname("  "), "CN=Unknown");
    }

    #[test]
    fn java_versions() {
        assert_eq!(
            parse_java_version("openjdk version \"21.0.13.0.3\" 2026-10-24"),
            Some(21)
        );
        assert_eq!(parse_java_version("java version \"1.8.0_402\""), Some(8));
        assert_eq!(
            parse_java_version("openjdk version \"17\" 2021-09-14"),
            Some(17)
        );
        assert_eq!(parse_java_version("nothing"), None);
    }

    // The versions checked here are the ones the Gradle build uses.
    #[test]
    fn versions_match_the_gradle_build() {
        let gradle = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android/player/build.gradle.kts"),
        )
        .unwrap();
        assert!(gradle.contains(&format!("compileSdk = {COMPILE_SDK}")));
        assert!(gradle.contains(&format!("ndkVersion = \"{NDK_VERSION}\"")));
        // The properties `gradle_args` sets are the ones the build reads.
        for name in [
            "game",
            "applicationId",
            "label",
            "versionName",
            "versionCode",
            "orientation",
        ] {
            assert!(
                gradle.contains(&format!("murkaProperty(\"{name}\")")),
                "{name}"
            );
        }
        // Release builds stay unsigned (signed by `sign_apk`) and unminified.
        assert!(!gradle.contains("signingConfig"));
        assert!(gradle.contains("isMinifyEnabled = false"));
    }
}
