package com.kbs.murkaengine.editor.settings

import org.junit.Assert.assertEquals
import org.junit.Test

/** M15.1 part T: language tags from the system and the settings (no Android needed). */
class M151TesterLanguageTest {
    @Test
    fun tagsMapToOurThreeLanguagesOrEnglish() {
        for ((tag, expected) in listOf(
            "ru" to AppLanguage.Russian,
            "ru-RU" to AppLanguage.Russian,
            "ru_RU" to AppLanguage.Russian,
            "RU" to AppLanguage.Russian,
            " uk-UA " to AppLanguage.Ukrainian,
            "uk" to AppLanguage.Ukrainian,
            "ru-RU,en-US" to AppLanguage.Russian,
            "en-GB" to AppLanguage.English,
            "en" to AppLanguage.English,
            // Anything else is English: no guessing from a similar language.
            "be" to AppLanguage.English,
            "ua" to AppLanguage.English,
            "ukr" to AppLanguage.English,
            "kk-KZ" to AppLanguage.English,
            "de" to AppLanguage.English,
            "" to AppLanguage.English,
            "-" to AppLanguage.English,
            "und" to AppLanguage.English,
            "zh-Hans-CN" to AppLanguage.English,
        )) {
            assertEquals("tag '$tag'", expected, AppLanguage.fromTag(tag))
        }
        assertEquals(AppLanguage.English, AppLanguage.fromTag(null))
    }

    @Test
    fun theCodesAreWhatTheEngineTakes() {
        assertEquals(listOf("en", "ru", "uk"), AppLanguage.entries.map { it.code })
        assertEquals(AppLanguage.English, AppLanguage.Default)
        // The engine's own parser (Lang::from_code) takes the same codes, which this list
        // mirrors; the settings default must stay English (answer 94b).
        assertEquals("en", AppSettings().languageCode)
    }

    @Test
    fun autoIndentIsOffByDefault() {
        assertEquals(false, AppSettings().autoIndent)
        assertEquals(true, AppSettings().sceneGrid)
    }
}
