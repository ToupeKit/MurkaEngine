//! `murka export` (APK, or an app bundle with `--aab`), `murka keygen`, `murka apk-check` and
//! `murka aab-check` (`docs/ARCHITECTURE.md` §14.1, `docs/export.md` §12, §16), built on the
//! `murka-export` crate: no JDK, `zipalign`, `apksigner`, `jarsigner` or `keytool` is needed.
//! Gradle is only used to build the player template (or the AAB kit) once, when none is given
//! or found.
//!
//! Passwords are asked on the terminal without echo (or read from `MURKA_KEYSTORE_PASSWORD` /
//! `MURKA_KEY_PASSWORD` for scripts), kept in wiped memory and never written anywhere.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::Instant;

use murka_core::manifest::MANIFEST_FILE;
use murka_export::aab::check_aab;
use murka_export::check::check_apk;
use murka_export::keys::{self, DEFAULT_DAYS};
use murka_export::names::{
    DEFAULT_ALIAS, aab_file_name, apk_file_name, check_alias, check_package,
};
use murka_export::{
    Abi, ApkRequest, ErrorKind, ExportError, KeySource, Progress, WarningKind, Zeroizing,
    build_aab, build_apk, fingerprint,
};

/// Must match `android/player/build.gradle.kts`.
const COMPILE_SDK: u32 = 36;
/// The build tools the Android plugin uses.
const BUILD_TOOLS: &str = "36.0.0";
const MIN_JDK: u32 = 17;
const MIN_PASSWORD: usize = 6;

pub(crate) const STORE_PASSWORD_ENV: &str = "MURKA_KEYSTORE_PASSWORD";
pub(crate) const KEY_PASSWORD_ENV: &str = "MURKA_KEY_PASSWORD";
/// Another `android/` folder than the one of this source checkout.
const ANDROID_DIR_ENV: &str = "MURKA_ANDROID_DIR";

/// Where Gradle puts the template, relative to `android/`.
const TEMPLATE_OUTPUT: &str = "player/build/outputs/apk/template/player-template-unsigned.apk";
const TEMPLATE_TASK: &str = ":player:assembleTemplate";
/// Where Gradle puts the AAB kit, relative to `android/`.
const KIT_OUTPUT: &str = "player/build/outputs/aab-kit/player-aab-kit.zip";
const KIT_TASK: &str = ":player:aabKit";
/// cargo-ndk's output folders of player-core, relative to `android/`.
const LIBS_RELEASE: &str = "player-core/build/rust/release";
const LIBS_DEBUG: &str = "player-core/build/rust/debug";

/// The Android SDK's debug key and the default key MurkaEngine makes when it is missing.
const DEBUG_PASSWORD: &str = "android";
const DEBUG_ALIAS: &str = "androiddebugkey";
const DEBUG_NAME: &str = "MurkaEngine Default Key";

// ---- command line -----------------------------------------------------------------------

/// `murka export [options] <game_dir>`.
#[derive(Debug, PartialEq)]
pub(crate) struct ExportOptions {
    pub(crate) dir: PathBuf,
    pub(crate) package: Option<String>,
    pub(crate) keystore: Option<PathBuf>,
    pub(crate) alias: Option<String>,
    pub(crate) abis: Vec<Abi>,
    pub(crate) template: Option<PathBuf>,
    pub(crate) libs: Option<PathBuf>,
    pub(crate) out: Option<PathBuf>,
    /// An app bundle (`.aab`) for Google Play instead of an APK; `template` is the AAB kit.
    pub(crate) aab: bool,
}

/// `murka keygen [--alias NAME] [--name TEXT] <file>`.
#[derive(Debug, PartialEq)]
pub(crate) struct KeygenOptions {
    pub(crate) file: PathBuf,
    pub(crate) alias: String,
    pub(crate) name: String,
}

/// `murka apk-check [--template] <file.apk>`.
#[derive(Debug, PartialEq)]
pub(crate) struct ApkCheckOptions {
    pub(crate) file: PathBuf,
    pub(crate) template: bool,
}

/// `murka aab-check [--kit] <file.aab>`.
#[derive(Debug, PartialEq)]
pub(crate) struct AabCheckOptions {
    pub(crate) file: PathBuf,
    pub(crate) kit: bool,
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

fn parse_abi(value: &str) -> Result<Vec<Abi>, String> {
    match value {
        "both" => Ok(Abi::ALL.to_vec()),
        other => Abi::from_name(other).map(|a| vec![a]).ok_or_else(|| {
            format!(
                "'--abi' is arm64-v8a, armeabi-v7a or both, not {other:?} (example: --abi both)"
            )
        }),
    }
}

pub(crate) fn parse_export_args(args: &[OsString]) -> Result<ExportOptions, String> {
    let (mut dir, mut package, mut keystore, mut alias) = (None, None, None, None);
    let (mut abi, mut template, mut libs, mut out) = (None, None, None, None);
    let mut aab = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--package") => flag_value(
                &mut package,
                "--package",
                "a package name like com.yourname.catgame",
                it.next(),
            )?,
            Some("--keystore") => flag_value(
                &mut keystore,
                "--keystore",
                "a key file (make one with: murka keygen my-games.p12)",
                it.next(),
            )?,
            Some("--alias") => flag_value(
                &mut alias,
                "--alias",
                "the key's name in the keystore",
                it.next(),
            )?,
            Some("--abi") => flag_value(
                &mut abi,
                "--abi",
                "arm64-v8a, armeabi-v7a or both",
                it.next(),
            )?,
            Some("--template") => flag_value(
                &mut template,
                "--template",
                "the player template APK (player-template.apk), or with --aab the AAB kit (player-aab-kit.zip)",
                it.next(),
            )?,
            Some("--aab") if aab => return Err("'--aab' is given twice".to_owned()),
            Some("--aab") => aab = true,
            Some("--libs") => flag_value(
                &mut libs,
                "--libs",
                "an APK with lib/<abi>/libmurka.so, or a folder with <abi>/libmurka.so",
                it.next(),
            )?,
            Some("--out") => flag_value(
                &mut out,
                "--out",
                "the file to write (.apk, or .aab with --aab)",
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
    let abis = match abi {
        Some(a) => parse_abi(&utf8(a, "--abi")?)?,
        None => Abi::ALL.to_vec(),
    };
    Ok(ExportOptions {
        dir: dir.ok_or("'export' needs <game_dir>")?,
        package: package.map(|p| utf8(p, "--package")).transpose()?,
        keystore: keystore.map(PathBuf::from),
        alias: alias.map(|a| utf8(a, "--alias")).transpose()?,
        abis,
        template: template.map(PathBuf::from),
        libs: libs.map(PathBuf::from),
        out: out.map(PathBuf::from),
        aab,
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
        file: file.ok_or("'keygen' needs <file>, for example my-games.p12")?,
        alias,
        name: name
            .map(|n| utf8(n, "--name"))
            .transpose()?
            .unwrap_or_else(|| "Unknown".to_owned()),
    })
}

pub(crate) fn parse_apk_check_args(args: &[OsString]) -> Result<ApkCheckOptions, String> {
    let (mut file, mut template) = (None, false);
    for arg in args {
        match arg.to_str() {
            Some("--template") => template = true,
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {arg:?}")),
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg:?}")),
        }
    }
    Ok(ApkCheckOptions {
        file: file.ok_or("'apk-check' needs <file.apk>, for example export/Cat-1.0.apk")?,
        template,
    })
}

pub(crate) fn parse_aab_check_args(args: &[OsString]) -> Result<AabCheckOptions, String> {
    let (mut file, mut kit) = (None, false);
    for arg in args {
        match arg.to_str() {
            Some("--kit") => kit = true,
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {arg:?}")),
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg:?}")),
        }
    }
    Ok(AabCheckOptions {
        file: file.ok_or("'aab-check' needs <file.aab>, for example export/Cat-1.0.aab")?,
        kit,
    })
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
fn read_secret(prompt: &str, env: &str) -> Result<Zeroizing<String>, String> {
    if let Some(value) = std::env::var_os(env) {
        return value
            .into_string()
            .map(Zeroizing::new)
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
    let mut line = Zeroizing::new(String::new());
    let read = std::io::stdin().read_line(&mut line);
    drop(guard);
    eprintln!();
    read.map_err(|e| format!("cannot read the password: {e}"))?;
    let password = Zeroizing::new(line.trim_end_matches(['\n', '\r']).to_owned());
    if password.is_empty() {
        return Err("no password typed".to_owned());
    }
    Ok(password)
}

// ---- Gradle (the template only) ----------------------------------------------------------

/// One line of Gradle's output.
enum Line {
    Out(String),
    Err(String),
}

/// A short live view of a Gradle run: one rewritten status line on a terminal, otherwise the
/// tasks that really run.
struct GradleView {
    tty: bool,
    start: Instant,
}

impl GradleView {
    fn elapsed(&self) -> String {
        let s = self.start.elapsed().as_secs();
        format!("{}:{:02}", s / 60, s % 60)
    }

    fn line(&self, line: &Line) {
        let text = match line {
            Line::Out(t) | Line::Err(t) => t.trim(),
        };
        if let Some(task) = text.strip_prefix("> Task ") {
            let mut parts = task.split_whitespace();
            let name = parts.next().unwrap_or_default();
            let skipped = parts.next().is_some();
            if self.tty {
                let name: String = name.chars().take(70).collect();
                eprint!("\r\x1b[2K  [{}] {name}", self.elapsed());
                let _ = std::io::stderr().flush();
            } else if !skipped {
                eprintln!("  [{}] {name}", self.elapsed());
            }
        }
    }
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

/// Runs Gradle; on failure shows the end of its output.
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
    let view = GradleView {
        tty: std::io::stderr().is_terminal(),
        start: Instant::now(),
    };
    let mut tail: std::collections::VecDeque<String> = Default::default();
    for line in rx {
        view.line(&line);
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
    if view.tty {
        eprint!("\r\x1b[2K");
    }
    if status.success() {
        eprintln!("  Gradle finished in {}", view.elapsed());
        return Ok(());
    }
    eprintln!("---- the last lines of Gradle's output ----");
    for line in &tail {
        eprintln!("{line}");
    }
    eprintln!("----");
    Err(format!(
        "the Gradle build of the player template failed ({status}); see its output above\n  \
         hint: or give a template you have: murka export --template player-template.apk <game_dir>"
    ))
}

/// The JDK and SDK parts the template build needs.
#[derive(Debug)]
struct Toolchain {
    sdk: PathBuf,
    /// Found in the default folder, not through `ANDROID_HOME` or `local.properties`.
    set_android_home: bool,
    java_home: Option<PathBuf>,
}

impl Toolchain {
    /// Finds everything, or explains every missing part and how to install it.
    fn find(android: &Path) -> Result<Toolchain, String> {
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
                 \"build-tools;{BUILD_TOOLS}\"\n    and set ANDROID_HOME=~/Android/Sdk"
            )),
            Some(sdk) => {
                for (path, package, what) in [
                    (
                        sdk.join(format!("platforms/android-{COMPILE_SDK}/android.jar")),
                        format!("platforms;android-{COMPILE_SDK}"),
                        format!("Android platform {COMPILE_SDK}"),
                    ),
                    (
                        sdk.join(format!("build-tools/{BUILD_TOOLS}/aapt2")),
                        format!("build-tools;{BUILD_TOOLS}"),
                        format!("Android build tools {BUILD_TOOLS}"),
                    ),
                ] {
                    if !path.exists() {
                        missing.push(format!(
                            "{what} is missing in {}: install it with\n    {sdkmanager} \"{package}\"",
                            sdk.display()
                        ));
                    }
                }
            }
        }
        if missing.is_empty() {
            Ok(Toolchain {
                sdk: sdk.unwrap_or_default(),
                set_android_home,
                java_home,
            })
        } else {
            Err(format!(
                "this machine cannot build the player template yet:\n  - {}\n  hint: or give a \
                 template you have: murka export --template player-template.apk <game_dir>",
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

/// The Gradle project: `MURKA_ANDROID_DIR`, or `android/` of the source checkout this binary
/// was built from.
fn android_dir() -> Result<PathBuf, String> {
    let dir = std::env::var_os(ANDROID_DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android"));
    if dir.join("gradlew").is_file() && dir.join("player/build.gradle.kts").is_file() {
        Ok(dir.canonicalize().unwrap_or(dir))
    } else {
        Err(format!(
            "no player template: the MurkaEngine Android build project (android/gradlew) that \
             builds it is not at {}\n  hint: give a template: murka export --template \
             player-template.apk <game_dir>, or set {ANDROID_DIR_ENV} to the android/ folder of \
             a MurkaEngine source checkout",
            dir.display()
        ))
    }
}

/// The `gradlew` process that builds the template (or the AAB kit, `task`); no Rust is
/// compiled for it.
fn template_command(android: &Path, tools: &Toolchain, task: &str) -> Command {
    let mut cmd = Command::new(android.join("gradlew"));
    cmd.current_dir(android)
        .args(["--console=plain", task])
        .env_remove(STORE_PASSWORD_ENV)
        .env_remove(KEY_PASSWORD_ENV)
        .stdin(Stdio::null());
    if tools.set_android_home {
        cmd.env("ANDROID_HOME", &tools.sdk);
    }
    if let Some(java_home) = &tools.java_home {
        cmd.env("JAVA_HOME", java_home);
    }
    cmd
}

/// `--template`, else the one Gradle built before, else built now. With `aab`, the AAB kit.
fn find_template(given: Option<&Path>, aab: bool) -> Result<PathBuf, String> {
    let (what, output, task) = if aab {
        ("AAB kit", KIT_OUTPUT, KIT_TASK)
    } else {
        ("template", TEMPLATE_OUTPUT, TEMPLATE_TASK)
    };
    if let Some(path) = given {
        return if path.is_file() {
            Ok(path.to_owned())
        } else {
            Err(format!(
                "the {what} {} does not exist\n  hint: build it with ./gradlew {task} \
                 in android/ (it is then found by itself), or leave out --template",
                path.display()
            ))
        };
    }
    let android = android_dir()?;
    let built = android.join(output);
    if built.is_file() {
        return Ok(built);
    }
    let tools = Toolchain::find(&android)?;
    eprintln!(
        "building the player {what} once with Gradle ({task}) in {} ...",
        android.display()
    );
    run_gradle(template_command(&android, &tools, task))?;
    if built.is_file() {
        Ok(built)
    } else {
        Err(format!("Gradle did not make {}", built.display()))
    }
}

/// `--libs`, else player-core's release libraries, else its debug ones (with a warning).
fn find_libs(given: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = given {
        return if path.exists() {
            Ok(path.to_owned())
        } else {
            Err(format!(
                "the engine libraries {} do not exist\n  hint: give an APK with \
                 lib/<abi>/libmurka.so (like the MurkaEngine editor APK) or a folder with \
                 <abi>/libmurka.so (cargo-ndk's output)",
                path.display()
            ))
        };
    }
    let android = android_dir().ok();
    if let Some(android) = &android {
        let release = android.join(LIBS_RELEASE);
        if release.is_dir() {
            return Ok(release);
        }
        let debug = android.join(LIBS_DEBUG);
        if debug.is_dir() {
            eprintln!(
                "warning: using the debug engine from {} (slower and bigger); build the \
                 release engine with the command below",
                debug.display()
            );
            return Ok(debug);
        }
    }
    let target = android
        .map(|a| a.join(LIBS_RELEASE).display().to_string())
        .unwrap_or_else(|| format!("../android/{LIBS_RELEASE}"));
    Err(format!(
        "no engine libraries (libmurka.so) found\n  hint: build them in engine/: cargo ndk \
         --platform 26 -t arm64-v8a -t armeabi-v7a -o {target} build -p murka-android \
         --release\n  hint: or give some: murka export --libs MurkaEngine.apk <game_dir>"
    ))
}

// ---- keys --------------------------------------------------------------------------------

/// `$XDG_DATA_HOME/murka` (`~/.local/share/murka`), where the default test key lives
/// (docs/export.md §12).
fn data_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    xdg.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("murka"))
}

/// Writes a new key file that only its owner can read; never replaces a file (or follows a
/// link).
fn write_new_key(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| {
            let _ = std::fs::remove_file(path);
            format!("{}: {e}", path.display())
        })
}

/// The SDK's `~/.android/debug.keystore`, else MurkaEngine's default key (made on first use).
fn default_key() -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let sdk_key = home.join(".android/debug.keystore");
        if sdk_key.is_file() {
            return Ok(sdk_key);
        }
    }
    let dir = data_dir().ok_or("no home folder (HOME) for the default test key")?;
    let path = dir.join("debug-key.p12");
    if path.is_file() {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    eprintln!("making the default test key {} (once) ...", path.display());
    let bytes = keys::create_pkcs12(DEBUG_NAME, DEBUG_ALIAS, DEBUG_PASSWORD, DEFAULT_DAYS)
        .map_err(|e| e.to_string())?;
    write_new_key(&path, &bytes)?;
    Ok(path)
}

/// The key of an export, its passwords checked (the key password is asked when the key needs
/// its own).
fn choose_key(o: &ExportOptions) -> Result<KeySource, String> {
    let Some(keystore) = &o.keystore else {
        let path = default_key()?;
        return Ok(KeySource::File {
            path,
            alias: None,
            store_password: Zeroizing::new(DEBUG_PASSWORD.to_owned()),
            key_password: None,
        });
    };
    let bytes = std::fs::read(keystore).map_err(|e| format!("{}: {e}", keystore.display()))?;
    let store = read_secret("Keystore password", STORE_PASSWORD_ENV)?;
    let mut key = match std::env::var_os(KEY_PASSWORD_ENV) {
        Some(_) => Some(read_secret("Key password", KEY_PASSWORD_ENV)?),
        None => None,
    };
    loop {
        match keys::open_signer(
            &bytes,
            o.alias.as_deref(),
            &store,
            key.as_ref().map(|k| k.as_str()),
        ) {
            Ok(_) => break,
            Err(e) if e.kind == ErrorKind::KeyPasswordNeeded && key.is_none() => {
                eprintln!("{e}");
                key = Some(read_secret("Key password", KEY_PASSWORD_ENV)?);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(KeySource::File {
        path: keystore.clone(),
        alias: o.alias.clone(),
        store_password: store,
        key_password: key,
    })
}

// ---- murka export --------------------------------------------------------------------------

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

/// The usage lines of a wrong `<game_dir>` (the error-hints rule).
const GAME_DIR_USAGE: &str = "  hint: give the game's folder, the one that holds project.mproj\n  \
     usage: murka export [options] <game_dir>\n  \
     example: murka export examples/catgame";

/// `<game_dir>` of `murka export`, with links resolved: an existing folder that holds
/// project.mproj.
fn game_dir(dir: &Path) -> Result<PathBuf, String> {
    let shown = dir.display();
    if dir.is_file() {
        let hint = if dir.file_name().is_some_and(|n| n == MANIFEST_FILE) {
            "\n  hint: give the folder of project.mproj, not the file itself"
        } else {
            ""
        };
        return Err(format!(
            "{shown} is a file, not a game folder{hint}\n{GAME_DIR_USAGE}"
        ));
    }
    let real = dir.canonicalize().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("the folder {shown} does not exist\n{GAME_DIR_USAGE}")
        } else {
            format!("{shown}: {e}\n{GAME_DIR_USAGE}")
        }
    })?;
    if !real.join(MANIFEST_FILE).is_file() {
        return Err(format!(
            "{shown} has no {MANIFEST_FILE}, so it is not a game folder\n{GAME_DIR_USAGE}"
        ));
    }
    Ok(real)
}

fn try_export(o: &ExportOptions) -> Result<(), String> {
    let dir = game_dir(&o.dir)?;
    eprintln!("checking {} ...", o.dir.display());
    if !crate::check_game_ok(&dir) {
        return Err("the project has errors (above); fix them and export again".to_owned());
    }
    let manifest = murka_export::apk::read_manifest(&dir).map_err(|e| e.to_string())?;
    let package = o
        .package
        .clone()
        .unwrap_or_else(|| manifest.package.clone());
    let package_warnings = check_package(&package)?;
    for warning in &package_warnings {
        eprintln!("warning: {warning}");
    }
    if let Some(keystore) = &o.keystore {
        if !keystore.is_file() {
            return Err(format!(
                "keystore {} not found\n  hint: make one with: murka keygen my-games.p12",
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
    let template = find_template(o.template.as_deref(), o.aab)?;
    let libs = find_libs(o.libs.as_deref())?;
    let key = choose_key(o)?;
    let debug = o.keystore.is_none();
    let output = match &o.out {
        Some(out) => out.clone(),
        None => {
            let export_dir = dir.join("export");
            std::fs::create_dir_all(&export_dir)
                .map_err(|e| format!("{}: {e}", export_dir.display()))?;
            let name = if o.aab {
                aab_file_name(&manifest.name, &manifest.version, debug)
            } else {
                apk_file_name(&manifest.name, &manifest.version, debug)
            };
            export_dir.join(name)
        }
    };
    let request = ApkRequest {
        project: dir.clone(),
        template: template.clone(),
        libs: vec![libs],
        abis: o.abis.clone(),
        package_override: o.package.clone(),
        key,
        output,
    };
    eprintln!(
        "exporting {}{package} {} ({}) ...",
        if o.aab { "an app bundle of " } else { "" },
        manifest.version,
        request
            .abis
            .iter()
            .map(|a| a.name())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let build = if o.aab { build_aab } else { build_apk };
    let report = build(&request, &Progress::new()).map_err(|e: ExportError| e.to_string())?;
    for warning in report
        .warnings
        .iter()
        .filter(|w| !package_warnings.contains(w))
    {
        eprintln!("warning: {warning}");
    }
    println!("{}", report.output.display());
    eprintln!(
        "done: {} ({:.1} MB), package {}, version {} ({})",
        report.output.display(),
        report.size as f64 / 1_000_000.0,
        report.package,
        report.version_name,
        report.version_code
    );
    eprintln!(
        "  {}: {}",
        if o.aab { "AAB kit" } else { "template" },
        template.display()
    );
    for (abi, source) in &report.lib_sources {
        eprintln!("  engine {abi}: {}", source.display());
    }
    eprintln!("  signer SHA-256: {}", fingerprint(&report.cert_sha256));
    if o.aab {
        eprintln!(
            "upload it in the Google Play Console (signed with your upload key: JAR signature, \
             SHA-256); check it with: murka aab-check \"{}\"",
            report.output.display()
        );
        if report
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::No64Bit)
        {
            eprintln!("note: Google Play needs arm64-v8a: leave out --abi or use --abi both");
        }
    } else {
        eprintln!(
            "install on a phone (USB debugging on): adb install -r \"{}\"",
            report.output.display()
        );
    }
    if debug && o.aab {
        eprintln!(
            "note: signed with the default test key, which Google Play should never get as \
             your upload key: murka export --aab --keystore my-games.p12 {}",
            o.dir.display()
        );
    } else if debug {
        eprintln!(
            "note: signed with the default test key; to publish, sign with your own key: \
             murka export --keystore my-games.p12 {}",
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
    if o.file.exists() || o.file.symlink_metadata().is_ok() {
        return Err(format!(
            "{} already exists; a keystore is never overwritten (losing a key means you can \
             never update your games)\n  hint: choose a new file name, like my-games-2.p12",
            o.file.display()
        ));
    }
    if let Some(parent) = o.file.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !parent.is_dir() {
            return Err(format!(
                "the folder {} does not exist\n  hint: make it first, or choose another place",
                parent.display()
            ));
        }
    }
    let password = match std::env::var_os(STORE_PASSWORD_ENV) {
        Some(_) => read_secret("Password", STORE_PASSWORD_ENV)?,
        None => {
            eprintln!(
                "Choose a password for the keystore (at least {MIN_PASSWORD} characters; it is not shown)."
            );
            let first = read_secret("Password", STORE_PASSWORD_ENV)?;
            let again = read_secret("Password again", STORE_PASSWORD_ENV)?;
            if first != again {
                return Err("the two passwords are different; nothing was made".to_owned());
            }
            first
        }
    };
    if password.trim().chars().count() < MIN_PASSWORD {
        return Err(format!(
            "the password must have at least {MIN_PASSWORD} characters (the keytool rule)\n  \
             example: MURKA_KEYSTORE_PASSWORD='a-long-secret' murka keygen my-games.p12"
        ));
    }
    eprintln!("making an RSA 2048 key ...");
    let bytes = keys::create_pkcs12(&o.name, &o.alias, &password, DEFAULT_DAYS)
        .map_err(|e| e.to_string())?;
    write_new_key(&o.file, &bytes)?;
    let sha = keys::inspect(&bytes, &password)
        .ok()
        .and_then(|k| k.first().map(|k| fingerprint(&k.cert_sha256)))
        .unwrap_or_default();
    eprintln!(
        "\n\
         ==========================================================================\n\
         Made the keystore {} (key name '{}', PKCS#12).\n\
         SHA-256: {sha}\n\
         \n\
         KEEP IT SAFE. Back up this file and its password now (another disk, a USB\n\
         stick, a password manager). If you lose either, you can NEVER publish an\n\
         update of a game signed with it. Never share it, never put it in a game\n\
         folder or a git repository (*.jks, *.keystore and *.p12 are ignored there).\n\
         \n\
         Use it: murka export --keystore {} <game_dir>\n\
         ==========================================================================",
        o.file.display(),
        o.alias,
        o.file.display()
    );
    Ok(())
}

// ---- murka apk-check -----------------------------------------------------------------------

/// The manifest lines of `apk-check` and `aab-check`.
fn print_manifest(m: &murka_export::axml::ManifestInfo, abis: &[String]) {
    let or_none = |v: &Option<String>| v.clone().unwrap_or_else(|| "(none)".into());
    println!("  package       {}", or_none(&m.package));
    println!(
        "  version       {} (code {})",
        or_none(&m.version_name),
        m.version_code.map_or("(none)".into(), |c| c.to_string())
    );
    println!("  label         {}", or_none(&m.label));
    println!(
        "  min SDK       {}",
        m.min_sdk.map_or("(none)".into(), |v| v.to_string())
    );
    println!(
        "  orientation   {}",
        m.orientations
            .iter()
            .map(|o| match o {
                6 => "sensorLandscape".to_owned(),
                7 => "sensorPortrait".to_owned(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "  ABIs          {}",
        if abis.is_empty() {
            "(none)".to_owned()
        } else {
            abis.join(", ")
        }
    );
}

pub(crate) fn apk_check(o: &ApkCheckOptions) -> ExitCode {
    let c = match check_apk(&o.file, o.template) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("murka apk-check: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("{}", o.file.display());
    print_manifest(&c.manifest, &c.abis);
    println!(
        "  entries       {} ({} game files)",
        c.entries, c.game_files
    );
    match &c.signature {
        Some(s) => {
            let schemes: Vec<&str> = [(s.v2, "v2"), (s.v3, "v3")]
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, n)| *n)
                .collect();
            println!("  signature     {} verified", schemes.join(" + "));
            println!("  signer SHA-256 {}", fingerprint(&s.cert_sha256));
        }
        None if o.template => println!("  signature     none (a template is unsigned)"),
        None => println!("  signature     none"),
    }
    if c.problems.is_empty() {
        println!(
            "ok: {}",
            if o.template {
                "a usable player template"
            } else {
                "aligned and signed"
            }
        );
        ExitCode::SUCCESS
    } else {
        for p in &c.problems {
            println!("problem: {p}");
        }
        eprintln!(
            "murka apk-check: {} problem(s){}",
            c.problems.len(),
            if o.template {
                "\n  hint: rebuild the template with ./gradlew :player:assembleTemplate"
            } else {
                "\n  hint: export the game again with murka export"
            }
        );
        ExitCode::FAILURE
    }
}

// ---- murka aab-check -----------------------------------------------------------------------

pub(crate) fn aab_check(o: &AabCheckOptions) -> ExitCode {
    let c = match check_aab(&o.file, o.kit) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("murka aab-check: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("{}", o.file.display());
    print_manifest(&c.manifest, &c.abis);
    println!(
        "  entries       {} ({} game files)",
        c.entries, c.game_files
    );
    match &c.signature {
        Some(s) => {
            println!(
                "  signature     JAR (v1) verified, {} entries signed",
                s.entries
            );
            println!("  signer SHA-256 {}", fingerprint(&s.cert_sha256));
        }
        None if o.kit => println!("  signature     none (a kit is unsigned)"),
        None => println!("  signature     none"),
    }
    if c.problems.is_empty() {
        println!(
            "ok: {}",
            if o.kit {
                "a usable AAB kit"
            } else {
                "a complete, signed app bundle"
            }
        );
        ExitCode::SUCCESS
    } else {
        for p in &c.problems {
            println!("problem: {p}");
        }
        eprintln!(
            "murka aab-check: {} problem(s){}",
            c.problems.len(),
            if o.kit {
                "\n  hint: rebuild the kit with ./gradlew :player:aabKit"
            } else {
                "\n  hint: export the game again with murka export --aab"
            }
        );
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_export_keygen_and_apk_check_options() {
        let o = parse_export_args(&os(&["--package", "com.a.b", "game"])).unwrap();
        assert_eq!(
            o,
            ExportOptions {
                dir: "game".into(),
                package: Some("com.a.b".into()),
                keystore: None,
                alias: None,
                abis: vec![Abi::Arm64V8a, Abi::ArmeabiV7a],
                template: None,
                libs: None,
                out: None,
                aab: false,
            }
        );
        let o = parse_export_args(&os(&["--aab", "g", "--template", "kit.zip"])).unwrap();
        assert!(o.aab);
        assert_eq!(o.template, Some("kit.zip".into()));
        assert!(parse_export_args(&os(&["--aab", "--aab", "g"])).is_err());
        let o = parse_export_args(&os(&[
            "g",
            "--keystore",
            "k.p12",
            "--alias",
            "x",
            "--abi",
            "armeabi-v7a",
            "--template",
            "t.apk",
            "--libs",
            "libs",
            "--out",
            "o.apk",
        ]))
        .unwrap();
        assert_eq!(o.keystore, Some("k.p12".into()));
        assert_eq!(o.alias.as_deref(), Some("x"));
        assert_eq!(o.abis, [Abi::ArmeabiV7a]);
        assert_eq!(
            (o.template, o.libs, o.out),
            (
                Some("t.apk".into()),
                Some("libs".into()),
                Some("o.apk".into())
            )
        );
        assert_eq!(
            parse_export_args(&os(&["--abi", "both", "g"]))
                .unwrap()
                .abis
                .len(),
            2
        );
        assert!(
            parse_export_args(&os(&["--abi", "x86", "g"]))
                .unwrap_err()
                .contains("--abi both")
        );
        assert!(parse_export_args(&os(&[])).is_err());
        assert!(parse_export_args(&os(&["g", "--package"])).is_err());
        assert!(parse_export_args(&os(&["g", "--alias", "x"])).is_err());
        assert!(parse_export_args(&os(&["g", "h"])).is_err());
        assert!(parse_export_args(&os(&["g", "--fast"])).is_err());
        assert!(parse_export_args(&os(&["--package", "a.b", "--package", "c.d", "g"])).is_err());
        assert!(parse_export_args(&os(&["g", "--out"])).is_err());

        let k = parse_keygen_args(&os(&["my.p12"])).unwrap();
        assert_eq!((k.alias.as_str(), k.name.as_str()), ("game", "Unknown"));
        let k =
            parse_keygen_args(&os(&["--alias", "studio", "my.p12", "--name", "Мурка"])).unwrap();
        assert_eq!((k.alias.as_str(), k.name.as_str()), ("studio", "Мурка"));
        assert!(parse_keygen_args(&os(&[])).is_err());
        assert!(parse_keygen_args(&os(&["--alias", "a b", "k.p12"])).is_err());

        let c = parse_apk_check_args(&os(&["--template", "t.apk"])).unwrap();
        assert_eq!((c.file.as_path(), c.template), (Path::new("t.apk"), true));
        assert!(!parse_apk_check_args(&os(&["a.apk"])).unwrap().template);
        assert!(
            parse_apk_check_args(&os(&[]))
                .unwrap_err()
                .contains("<file.apk>")
        );
        assert!(parse_apk_check_args(&os(&["a", "b"])).is_err());
        assert!(parse_apk_check_args(&os(&["--sign", "a"])).is_err());

        let c = parse_aab_check_args(&os(&["--kit", "k.zip"])).unwrap();
        assert_eq!((c.file.as_path(), c.kit), (Path::new("k.zip"), true));
        assert!(!parse_aab_check_args(&os(&["a.aab"])).unwrap().kit);
        assert!(
            parse_aab_check_args(&os(&[]))
                .unwrap_err()
                .contains("<file.aab>")
        );
        assert!(parse_aab_check_args(&os(&["a", "b"])).is_err());
        assert!(parse_aab_check_args(&os(&["--template", "a"])).is_err());
    }

    #[test]
    fn java_versions() {
        assert_eq!(
            parse_java_version("openjdk version \"21.0.13.0.3\" 2026-10-24"),
            Some(21)
        );
        assert_eq!(parse_java_version("java version \"1.8.0_402\""), Some(8));
        assert_eq!(parse_java_version("nothing"), None);
    }

    #[test]
    fn the_template_build_gets_no_passwords() {
        let tools = Toolchain {
            sdk: "/sdk".into(),
            set_android_home: true,
            java_home: None,
        };
        let cmd = template_command(Path::new("/a"), &tools, TEMPLATE_TASK);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--console=plain", TEMPLATE_TASK]);
        let envs: Vec<_> = cmd.get_envs().collect();
        for var in [STORE_PASSWORD_ENV, KEY_PASSWORD_ENV] {
            assert!(envs.contains(&(std::ffi::OsStr::new(var), None)), "{var}");
        }
    }

    // The template build's settings are the ones the Gradle project uses.
    #[test]
    fn versions_match_the_gradle_build() {
        let gradle = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android/player/build.gradle.kts"),
        )
        .unwrap();
        assert!(gradle.contains(&format!("compileSdk = {COMPILE_SDK}")));
    }
}
