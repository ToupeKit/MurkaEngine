//! M15.1 L1: the language of an exported game's messages travels in the first line of
//! `assets/game.index` (docs/m15.1.md §10.2, answer 99c).

use murka_export::pack::{GameFile, index_header, index_text_in, is_index_header};
use murka_i18n::Lang;

#[test]
fn the_index_header_carries_the_language() {
    assert_eq!(index_header(Lang::En), "murka-index 1");
    assert_eq!(index_header(Lang::Ru), "murka-index 1 lang=ru");
    assert_eq!(index_header(Lang::Uk), "murka-index 1 lang=uk");
    let files = [GameFile {
        path: "main.murka".into(),
        size: 1,
    }];
    assert_eq!(
        index_text_in(&files, Lang::Uk),
        "murka-index 1 lang=uk\nmain.murka\n"
    );
    for lang in Lang::ALL {
        assert!(is_index_header(&index_header(lang)));
    }
    assert!(is_index_header("murka-index 1 lang=ru other=x"));
    assert!(!is_index_header("murka-index 10"));
    assert!(!is_index_header("murka-index 1 ru"));
    assert!(!is_index_header("murka-index 2"));
    assert!(!is_index_header(""));
}
