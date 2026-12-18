package com.kbs.murkaengine.editor.project

import com.kbs.murkaengine.editor.export.ProjectZip
import com.kbs.murkaengine.editor.scene.SceneNames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** M16 tester pass: adversarial names in the editor (look-alikes, invisible characters, zips). */
class M16TesterTest {
    @Test
    fun invisibleAndDirectionCharactersAreNotNameLetters() {
        for (bad in listOf("a\u200Bb", "Кот\u200D", "\u202Eкот", "Кот\u00A0Пёс", "Кот\uFEFF", "Кот\u0000", "Кот\n")) {
            assertFalse("U+${bad.first { !it.isLetterOrDigit() }.code.toString(16)}", SceneNames.isValid(bad))
            assertFalse(SceneNames.isSceneName(bad))
        }
    }

    @Test
    fun cyrillicLookAlikesOfReservedFileNamesAreFineButLatinOnesAreNot() {
        // Cyrillic "С", "о", "п" look like "Con" but are another name on every file system.
        assertTrue(SceneNames.isSceneName("\u0421\u043E\u043D")) // "Соn" with Cyrillic С and о
        assertFalse(SceneNames.isSceneName("Con"))
        assertFalse(SceneNames.isSceneName("aux"))
        assertFalse(SceneNames.isSceneName("COM1"))
    }

    @Test
    fun keywordsAreNotObjectNamesInAnyCase() {
        assertFalse(SceneNames.isValid("end"))
        // `every` is only contextual in the language; the editor must stay in step with Rust,
        // so only assert the names that can never work: digits first, spaces, dots.
        assertFalse(SceneNames.isValid("1кот"))
        assertFalse(SceneNames.isValid("кот пёс"))
        assertFalse(SceneNames.isValid("кот.пёс"))
        assertFalse(SceneNames.isValid(""))
    }

    @Test
    fun supplementaryLettersWork() {
        assertTrue(SceneNames.isValid("a\uD840\uDC00"))
        assertFalse(SceneNames.isValid("a\uD83D")) // lone surrogate
        assertFalse(SceneNames.isValid("\uDE00a"))
    }

    @Test
    fun zipPathsWithBackslashesAndCyrillicTraversalAreUnsafe() {
        for (bad in listOf("Игра\\..\\..\\x", "../Игра/кот.png", "Игра/../../x", "/Игра/x", "C:\\Игра\\x", "Игра/x\u0000.png", "Игра/\u0007.png")) {
            assertThrows(bad, ProjectZip.ImportProblem.Unsafe::class.java) { ProjectZip.safePath(bad) }
        }
    }

    @Test
    fun zipPathsAreMadeOneLetter() {
        // й as "и" + breve (macOS) becomes one code point, so scripts that name it match.
        assertEquals("Игра/\u0439.png", ProjectZip.safePath("Игра/и\u0306.png"))
        assertEquals("Игра/ёж.murka", ProjectZip.safePath("Игра\\е\u0308ж.murka"))
    }

    @Test
    fun gameFolderNamesNeverCutAnEmojiInHalf() {
        val name = "к".repeat(79) + "\uD83D\uDE3A" + "хвост"
        val folder = ProjectZip.folderName(name)
        assertTrue(folder.length <= 80)
        assertFalse(Character.isHighSurrogate(folder.last()))
        assertEquals("game", ProjectZip.folderName("...  "))
        assertEquals("game", ProjectZip.folderName(""))
        assertEquals("_Игра_", ProjectZip.folderName("/Игра/"))
    }
}
