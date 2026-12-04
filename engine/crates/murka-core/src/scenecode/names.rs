//! Names the editor writes (`docs/scene-editor.md` §4.5): identifiers that no keyword,
//! built-in or module-level name of the scene script would hide, and free names for new
//! objects.

use std::cell::RefCell;
use std::collections::HashSet;

use murka_lang::lexer::{is_ident_continue, is_ident_start};
use murka_lang::token::keyword;

use crate::vfs::MemoryVfs;

thread_local! {
    static BUILTINS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// The names every game script sees without defining them. They are the same for every
/// project, so they are read once from an empty project.
pub(crate) fn builtins() -> Vec<String> {
    BUILTINS.with(|cell| {
        if let Some(names) = cell.borrow().as_ref() {
            return names.clone();
        }
        let vfs = MemoryVfs::new()
            .with_file(
                "project.mproj",
                "mproj 1\nname = \"Names\"\npackage = \"com.example.names\"\n\
                 mainScene = \"Main\"\nscenes = {Main: {}}\n",
            )
            .ok();
        let names = vfs
            .and_then(|v| crate::script::project_name_uses(Box::new(v), &HashSet::new()).ok())
            .map(|u| u.builtins)
            .unwrap_or_default();
        *cell.borrow_mut() = Some(names.clone());
        names
    })
}

/// Why `name` cannot be an object name the editor writes (`None`: it can).
/// `module_names`: the top-level names of the scene script.
pub(crate) fn name_problem(name: &str, module_names: &[String]) -> Option<String> {
    let mut chars = name.chars();
    let ident = chars
        .next()
        .is_some_and(|c| c.is_ascii() && is_ident_start(c))
        && chars.all(|c| c.is_ascii() && is_ident_continue(c));
    if name.is_empty() {
        return Some("the name is empty".to_owned());
    }
    if !ident {
        return Some(format!(
            "'{name}' is not a plain name: use letters, digits and _ (no spaces), starting \
             with a letter"
        ));
    }
    if keyword(name).is_some() {
        return Some(format!("'{name}' is a MurkaPL keyword"));
    }
    if builtins().iter().any(|b| b == name) {
        return Some(format!("'{name}' is a built-in name of the engine"));
    }
    if module_names.iter().any(|m| m == name) {
        return Some(format!(
            "'{name}' is a variable, function, class or import of the scene script, which \
             would hide the object"
        ));
    }
    None
}

/// The lowest `base1`, `base2`, ... (or `base` itself when `plain_first`) that is free.
pub(crate) fn free_name(
    base: &str,
    plain_first: bool,
    taken: &dyn Fn(&str) -> bool,
    module_names: &[String],
) -> String {
    let ok = |n: &str| !taken(n) && name_problem(n, module_names).is_none();
    if plain_first && ok(base) {
        return base.to_owned();
    }
    let start = if plain_first { 2 } else { 1 };
    for i in start..100_000u32 {
        let n = format!("{base}{i}");
        if ok(&n) {
            return n;
        }
    }
    format!("{base}_")
}

/// A picture file's name in CamelCase (`pictures/cat_idle.png` → `CatIdle`); `None` when
/// nothing usable is left (`2.png`).
pub(crate) fn picture_name(path: &str) -> Option<String> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    let mut out = String::new();
    let mut upper = true;
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            if upper {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c);
            }
            upper = false;
        } else {
            upper = true;
        }
    }
    let first = out.chars().next()?;
    if first.is_ascii_digit() {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_rules() {
        let module = vec!["speed".to_owned()];
        assert!(name_problem("Cat", &module).is_none());
        assert!(name_problem("Score Label", &module).is_some());
        assert!(name_problem("Кот", &module).is_some());
        assert!(name_problem("end", &module).is_some());
        assert!(name_problem("camera", &module).is_some());
        assert!(name_problem("print", &module).is_some());
        assert!(name_problem("speed", &module).is_some());
        assert!(name_problem("", &module).is_some());
    }

    #[test]
    fn free_names_and_picture_names() {
        let taken = |n: &str| n == "Square1" || n == "Player";
        assert_eq!(free_name("Square", false, &taken, &[]), "Square2");
        assert_eq!(free_name("Player", true, &taken, &[]), "Player2");
        assert_eq!(free_name("Cat", true, &taken, &[]), "Cat");
        assert_eq!(
            picture_name("pictures/cat_idle.png").as_deref(),
            Some("CatIdle")
        );
        assert_eq!(picture_name("2.png"), None);
        assert_eq!(picture_name("my-hero.v2.png").as_deref(), Some("MyHero"));
    }
}
