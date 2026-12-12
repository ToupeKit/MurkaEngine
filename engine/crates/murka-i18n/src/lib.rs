//! The engine's message catalogue (docs/m15.1.md §10.2): every text the engine shows a game
//! maker (compile and run-time errors, hints, `murka check` output, export errors) has a stable
//! key with an English, Russian and Ukrainian text in `locales/<lang>/<area>.txt`.
//!
//! `build.rs` turns the English keys into the [`Msg`] enum (a key that does not exist is a
//! compile error) and embeds the three languages as pre-parsed tables. Messages are rendered
//! where they are made, in the process language ([`set_lang`], once per process: the editor,
//! the player and `murka` set it at start), so error types keep plain `String` fields.
//!
//! ```
//! use murka_i18n::{Lang, Msg, t, tr_in, Arg};
//!
//! // The process language is English unless something called `set_lang`.
//! assert_eq!(t!(LangNameUndefined, name = "spead"), "undefined name 'spead'");
//! assert_eq!(
//!     tr_in(Lang::Ru, Msg::LangCallArgsExact, &[("count", Arg::Int(3))]),
//!     "3 аргумента"
//! );
//! ```
//!
//! A leaf crate: it depends on nothing, so `murka-lang` may use it without knowing the engine.

use std::sync::atomic::{AtomicU8, Ordering};

/// A language of the engine's messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Ru,
    Uk,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Ru, Lang::Uk];

    /// The ISO 639-1 code: `en`, `ru`, `uk` (the editor's `AppLocale.code`).
    pub const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Uk => "uk",
        }
    }

    /// `en`, `ru`, `uk`, also with a region (`ru-RU`, `uk_UA`) and in any case. `None` for
    /// any other language.
    pub fn from_code(code: &str) -> Option<Lang> {
        let base = code.trim().split(['-', '_']).next().unwrap_or("");
        Lang::ALL
            .into_iter()
            .find(|l| l.code().eq_ignore_ascii_case(base))
    }

    /// How many plural forms the catalogue texts of this language have (`{n|one|other}`).
    pub const fn plural_forms(self) -> usize {
        match self {
            Lang::En => 2,
            Lang::Ru | Lang::Uk => 3,
        }
    }

    /// Which plural form a whole number takes (CLDR cardinal rules for integers): English
    /// one (1) / other; Russian and Ukrainian one (1, 21, 101, ...), few (2–4, 22–24, ...),
    /// many (0, 5–20, 25–30, 11–14, ...).
    pub fn plural_index(self, n: i64) -> usize {
        let n = n.unsigned_abs();
        match self {
            Lang::En => usize::from(n != 1),
            Lang::Ru | Lang::Uk => {
                let (m10, m100) = (n % 10, n % 100);
                if m10 == 1 && m100 != 11 {
                    0
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    1
                } else {
                    2
                }
            }
        }
    }

    fn from_u8(v: u8) -> Lang {
        match v {
            1 => Lang::Ru,
            2 => Lang::Uk,
            _ => Lang::En,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Ru => 1,
            Lang::Uk => 2,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// Sets the language of every message rendered from now on, process-wide. Call it once at
/// start, before the first message (the editor calls it again after a language change; a
/// message made earlier stays in its language).
pub fn set_lang(lang: Lang) {
    LANG.store(lang.to_u8(), Ordering::Relaxed);
}

/// The process language (English until [`set_lang`]).
pub fn lang() -> Lang {
    Lang::from_u8(LANG.load(Ordering::Relaxed))
}

/// The value of a placeholder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arg<'a> {
    Str(&'a str),
    /// Also chooses a plural form.
    Int(i64),
    /// Shown with Rust's `{}` formatting; a whole value chooses a plural form like an `Int`.
    Num(f64),
}

/// Turns a value into a placeholder value (used by [`t!`]; any `&T` works when `T` does).
pub trait ToArg {
    fn to_arg(&self) -> Arg<'_>;
}

impl ToArg for str {
    fn to_arg(&self) -> Arg<'_> {
        Arg::Str(self)
    }
}

impl ToArg for String {
    fn to_arg(&self) -> Arg<'_> {
        Arg::Str(self)
    }
}

impl<T: ToArg + ?Sized> ToArg for &T {
    fn to_arg(&self) -> Arg<'_> {
        (**self).to_arg()
    }
}

macro_rules! int_args {
    ($($t:ty),*) => {$(
        impl ToArg for $t {
            fn to_arg(&self) -> Arg<'_> {
                Arg::Int(i64::try_from(*self).unwrap_or(i64::MAX))
            }
        }
    )*};
}
int_args!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);

impl ToArg for f64 {
    fn to_arg(&self) -> Arg<'_> {
        Arg::Num(*self)
    }
}

impl ToArg for f32 {
    fn to_arg(&self) -> Arg<'_> {
        Arg::Num(f64::from(*self))
    }
}

/// One piece of a pre-parsed text (made by `build.rs`).
#[derive(Debug)]
enum Seg {
    Text(&'static str),
    Arg(&'static str),
    /// The placeholder and the forms in the language's order.
    Plural(&'static str, &'static [&'static str]),
}

include!(concat!(env!("OUT_DIR"), "/catalogue.rs"));

impl Msg {
    /// The catalogue key (`lang.name.undefined`).
    pub fn key(self) -> &'static str {
        KEYS[self as usize]
    }

    /// The message with this key, if there is one.
    pub fn from_key(key: &str) -> Option<Msg> {
        KEYS.iter().position(|k| *k == key).map(|i| Msg::ALL[i])
    }
}

/// The segments of `msg` in `lang`, falling back to English when the language has no text
/// yet (only possible without the `strict` feature). Also returns the language the text is
/// in, whose plural rules apply.
fn segs(lang: Lang, msg: Msg) -> (Lang, &'static [Seg]) {
    let i = msg as usize;
    let translated = match lang {
        Lang::En => None,
        Lang::Ru => RU[i],
        Lang::Uk => UK[i],
    };
    match translated {
        Some(s) => (lang, s),
        None => (Lang::En, EN[i]),
    }
}

/// Renders `msg` in the process language ([`lang`]). A placeholder without a value stays as
/// `{name}` in the text (the catalogue tests render every message with every placeholder).
pub fn tr(msg: Msg, args: &[(&str, Arg)]) -> String {
    tr_in(lang(), msg, args)
}

/// Renders `msg` in `lang` (tests and code that must not follow the process language).
pub fn tr_in(lang: Lang, msg: Msg, args: &[(&str, Arg)]) -> String {
    let (lang, segs) = segs(lang, msg);
    let find = |name: &str| args.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let mut out = String::new();
    for seg in segs {
        match *seg {
            Seg::Text(t) => out.push_str(t),
            Seg::Arg(name) => match find(name) {
                Some(Arg::Str(s)) => out.push_str(s),
                Some(Arg::Int(n)) => out.push_str(&n.to_string()),
                Some(Arg::Num(x)) => out.push_str(&x.to_string()),
                None => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            },
            Seg::Plural(name, forms) => {
                let index = match find(name) {
                    Some(Arg::Int(n)) => lang.plural_index(n),
                    Some(Arg::Num(x)) if x.is_finite() && x.fract() == 0.0 => {
                        // Saturates outside the i64 range; the form of a huge number is
                        // "many"/"other" either way.
                        lang.plural_index(x as i64)
                    }
                    // A fraction: English "other"; Russian and Ukrainian use the form of
                    // 2–4 for fractions ("1,5 минуты"). Both are the second form.
                    Some(Arg::Num(_)) => 1,
                    Some(Arg::Str(s)) => match s.trim().parse::<i64>() {
                        Ok(n) => lang.plural_index(n),
                        Err(_) => forms.len() - 1,
                    },
                    None => forms.len() - 1,
                };
                out.push_str(forms.get(index).copied().unwrap_or_default());
            }
        }
    }
    out
}

/// Renders a message in the process language: `t!(Key)` or `t!(Key, name = value, ...)`,
/// where `Key` is a [`Msg`] variant and every value implements [`ToArg`] (texts, whole
/// numbers, floats; by value or by reference).
///
/// ```
/// use murka_i18n::t;
/// let name = String::from("round");
/// assert_eq!(
///     t!(LangCallWrongCount, name = name, expected = "1 argument", given = 3_usize),
///     "round() takes 1 argument but 3 were given"
/// );
/// ```
#[macro_export]
macro_rules! t {
    ($msg:ident $(,)?) => {
        $crate::tr($crate::Msg::$msg, &[])
    };
    ($msg:ident, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::tr(
            $crate::Msg::$msg,
            &[$((stringify!($name), $crate::ToArg::to_arg(&$value))),+],
        )
    };
}

#[cfg(test)]
mod tests;
