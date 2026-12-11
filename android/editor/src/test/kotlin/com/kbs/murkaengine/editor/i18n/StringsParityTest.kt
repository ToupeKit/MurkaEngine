package com.kbs.murkaengine.editor.i18n

import com.kbs.murkaengine.editor.settings.AppLanguage
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Part L4/L5 of docs/m15.1.md: `values-ru` and `values-uk` must hold exactly the keys of
 * `values`, with the same format placeholders and the right plural forms. A language whose
 * folder does not exist yet is skipped, so this passes before the translations (L5) arrive and
 * guards them afterwards.
 */
class StringsParityTest {
    /** The resource folders with strings: the editor's and the game player's error screen. */
    private val resDirs = listOf(
        File("src/main/res"),
        File("../player-core/src/main/res"),
    )

    private fun load(res: File, folder: String): StringResources? =
        File(res, "$folder/strings.xml").takeIf { it.isFile }?.let(StringResources::parse)

    @Test
    fun resourceFoldersAreFound() {
        // A wrong working directory would make every other test skip silently.
        for (dir in resDirs) assertTrue("$dir is not a directory (cwd ${File(".").absoluteFile})", dir.isDirectory)
        assertTrue(load(resDirs[0], "values")!!.keys.size > 100)
    }

    @Test
    fun translationsMatchEnglish() {
        val problems = mutableListOf<String>()
        for (res in resDirs) {
            val english = load(res, "values") ?: continue
            for (language in AppLanguage.entries.filter { it != AppLanguage.English }) {
                val translation = load(res, "values-${language.code}") ?: continue
                problems += StringParity.compare(language.code, english, translation).map { "${res.path}: $it" }
            }
        }
        assertTrue(problems.joinToString("\n"), problems.isEmpty())
    }

    @Test
    fun noValuesFolderOfAnUnknownLanguage() {
        // A values-de/ left by accident would ship a language the settings cannot choose.
        val known = AppLanguage.entries.map { "values-${it.code}" }.toSet() + "values" + "values-night"
        for (res in resDirs) {
            val extra = res.listFiles { f -> f.isDirectory && f.name.startsWith("values") }.orEmpty()
                .map { it.name }.filter { it !in known && !it.startsWith("values-v") }
            assertEquals("${res.path}: $extra", emptyList<String>(), extra)
        }
    }

    @Test
    fun localesConfigListsEveryLanguage() {
        val xml = File("src/main/res/xml/locales_config.xml").readText()
        val listed = Regex("""<locale\s+android:name="([^"]+)"""").findAll(xml).map { it.groupValues[1] }.toList()
        assertEquals(AppLanguage.entries.map { it.code }, listed)
    }

    // ---- the comparison itself, on synthetic resources ----------------------------------------

    private val english = StringResources.parse(
        """
        <resources>
            <string name="app_name" translatable="false">MurkaEngine</string>
            <string name="hello">Hello</string>
            <string name="opened">Opened %1${'$'}s in %2${'$'}d ms</string>
            <plurals name="files">
                <item quantity="one">%1${'$'}d file</item>
                <item quantity="other">%1${'$'}d files</item>
            </plurals>
        </resources>
        """.trimIndent(),
    )

    private val ukrainian = """
        <resources>
            <string name="hello">Привіт</string>
            <string name="opened">%2${'$'}d мс: відкрито %1${'$'}s</string>
            <plurals name="files">
                <item quantity="one">файл</item>
                <item quantity="few">%1${'$'}d файли</item>
                <item quantity="many">%1${'$'}d файлів</item>
                <item quantity="other">%1${'$'}d файлу</item>
            </plurals>
        </resources>
    """.trimIndent()

    @Test
    fun aCorrectTranslationHasNoProblems() {
        assertEquals(emptyList<String>(), StringParity.compare("uk", english, StringResources.parse(ukrainian)))
    }

    @Test
    fun missingAndExtraKeysAreReported() {
        val tr = StringResources.parse(
            ukrainian.replace("<string name=\"hello\">Привіт</string>", "<string name=\"extra\">Зайве</string>"),
        )
        val problems = StringParity.compare("uk", english, tr)
        assertTrue(problems.toString(), problems.any { "missing key hello" in it })
        assertTrue(problems.toString(), problems.any { "extra key extra" in it })
    }

    @Test
    fun aTranslatedUntranslatableKeyIsReported() {
        val tr = StringResources.parse(ukrainian.replace("<string name=\"hello\"", "<string name=\"app_name\">X</string><string name=\"hello\""))
        assertTrue(StringParity.compare("uk", english, tr).any { "app_name is translatable=false" in it })
    }

    @Test
    fun placeholderMismatchIsReported() {
        val tr = StringResources.parse(ukrainian.replace("%2${'$'}d мс", "%2${'$'}s мс"))
        assertTrue(StringParity.compare("uk", english, tr).any { "opened has placeholders" in it })
        val lost = StringResources.parse(ukrainian.replace("відкрито %1${'$'}s", "відкрито"))
        assertTrue(StringParity.compare("uk", english, lost).any { "opened has placeholders" in it })
    }

    @Test
    fun pluralFormsAreChecked() {
        val twoForms = StringResources.parse(
            ukrainian.replace("<item quantity=\"few\">%1${'$'}d файли</item>", "").replace("<item quantity=\"many\">%1${'$'}d файлів</item>", ""),
        )
        assertTrue(StringParity.compare("uk", english, twoForms).any { "plural forms" in it })
        // "other" must keep the number, "one" may drop it.
        val noNumber = StringResources.parse(ukrainian.replace("%1${'$'}d файлу", "файлу"))
        assertTrue(StringParity.compare("uk", english, noNumber).any { "files[other]" in it })
    }

    @Test
    fun plainFormatsAreNumberedInOrderAndPercentIsLiteral() {
        assertEquals(listOf("1\$s", "2\$d"), StringParity.placeholders("%s and %d"))
        assertEquals(listOf("1\$d"), StringParity.placeholders("100%% of %1\$d"))
        assertEquals(listOf("1\$s", "2\$d"), StringParity.placeholders("%2\$d, %1\$s"))
        assertEquals(emptyList<String>(), StringParity.placeholders("50%% done"))
    }

    @Test
    fun wrongAlphabetIsReported() {
        val russifiedUkrainian = StringResources.parse(ukrainian.replace("Привіт", "Привет ы"))
        assertTrue(StringParity.compare("uk", english, russifiedUkrainian).any { "wrong alphabet" in it })
        val ukrainianizedRussian = StringResources.parse(ukrainian.replace("Привіт", "Привіт"))
        assertTrue(StringParity.compare("ru", english, ukrainianizedRussian).any { "wrong alphabet" in it })
    }

    @Test
    fun languageTagsMapToLanguages() {
        assertEquals(AppLanguage.Russian, AppLanguage.fromTag("ru"))
        assertEquals(AppLanguage.Ukrainian, AppLanguage.fromTag("uk-UA"))
        assertEquals(AppLanguage.Ukrainian, AppLanguage.fromTag("UK_ua"))
        assertEquals(AppLanguage.Russian, AppLanguage.fromTag("ru,en"))
        // Anything else (and "no locale") is English: there is no "system" choice.
        assertEquals(AppLanguage.English, AppLanguage.fromTag(""))
        assertEquals(AppLanguage.English, AppLanguage.fromTag(null))
        assertEquals(AppLanguage.English, AppLanguage.fromTag("de"))
    }
}
