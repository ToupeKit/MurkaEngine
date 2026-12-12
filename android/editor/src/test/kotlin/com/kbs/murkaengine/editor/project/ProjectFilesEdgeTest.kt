package com.kbs.murkaengine.editor.project

import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Extra edge cases for [ProjectFiles] (M13.2 tester pass). */
class ProjectFilesEdgeTest {
    @Test
    fun keepBothNamingSequence() {
        val taken = mutableSetOf("cat.png")
        val names = (1..4).map { ProjectFiles.uniqueName("cat.png", taken).also { n -> taken += n } }
        assertEquals(listOf("cat_2.png", "cat_3.png", "cat_4.png", "cat_5.png"), names)
        // A gap is filled from the lowest free number.
        assertEquals("cat_2.png", ProjectFiles.uniqueName("cat.png", setOf("cat.png", "cat_3.png")))
        // Mixed case conflicts, also for the numbered candidates.
        assertEquals("Cat_3.png", ProjectFiles.uniqueName("Cat.png", setOf("CAT.PNG", "cat_2.PNG")))
        // Only the last dot splits the extension.
        assertEquals("a.tar_2.gz", ProjectFiles.uniqueName("a.tar.gz", setOf("a.tar.gz")))
        // Unicode names, case-insensitive for non-ASCII too.
        assertEquals("Кот_2.png", ProjectFiles.uniqueName("Кот.png", setOf("кот.png")))
    }

    @Test
    fun importNameCleaning() {
        assertEquals("a b.png", ProjectFiles.cleanImportName("C:\\Users\\x\\a b.png"))
        assertEquals("file", ProjectFiles.cleanImportName("   "))
        assertEquals("file", ProjectFiles.cleanImportName("..."))
        assertEquals("file", ProjectFiles.cleanImportName("dir/"))
        assertEquals("a.png", ProjectFiles.cleanImportName("a\u007f.png"))
        assertTrue(ProjectPaths.isValidName(ProjectFiles.cleanImportName("../../etc/passwd")))
    }

    /** BUG candidate: a long name is cut with take(120), which can drop the extension. */
    @Test
    fun longImportNameKeepsItsExtension() {
        val cleaned = ProjectFiles.cleanImportName("a".repeat(200) + ".png")
        assertTrue("extension lost: ...${cleaned.takeLast(8)}", cleaned.endsWith(".png"))
        assertTrue(cleaned.length <= 255)
    }

    /** BUG candidate: a surrogate pair (emoji) must not be cut in half by take(120). */
    @Test
    fun longImportNameDoesNotSplitSurrogates() {
        val cleaned = ProjectFiles.cleanImportName("a".repeat(119) + "\uD83D\uDC31.png")
        assertTrue(cleaned.none { it.isHighSurrogate() && cleaned.indexOf(it) == cleaned.lastIndex })
        assertTrue("lone surrogate in $cleaned", !cleaned.last().isHighSurrogate())
    }

    @Test
    fun newScriptGetsTheProjectExtension() {
        assertEquals("enemy.murka", ProjectFiles.withScriptExtension("enemy", ".murka"))
        assertEquals("enemy.mpl", ProjectFiles.withScriptExtension("enemy", ".mpl"))
        assertEquals("enemy.mpl", ProjectFiles.withScriptExtension("enemy.mpl", ".murka"))
        assertEquals("enemy.murka", ProjectFiles.withScriptExtension("\tenemy.murka  ", ".mpl"))
        assertEquals("scripts/enemy.mpl", ProjectFiles.withScriptExtension("scripts/enemy", ".mpl"))
        assertTrue(ProjectFiles.isScript("A.MPL"))
        assertTrue(ProjectFiles.isScript("a.Murka"))
    }

    /** BUG candidate: a trailing dot produces an extension-less file "enemy." that is no script. */
    @Test
    fun trailingDotStillGetsAnExtension() {
        val n = ProjectFiles.withScriptExtension("enemy.", ".murka")
        assertTrue("got '$n'", ProjectFiles.isScript(n))
        assertEquals("player.v2.murka", ProjectFiles.withScriptExtension("player.v2", ".murka"))
    }

    @Test
    fun conflictsAreCaseInsensitiveOnStorage() = runBlocking {
        val root = Files.createTempDirectory("murka-files-edge").toFile()
        val s = InternalProjectStorage(root)
        assertEquals("pictures/Cat.png", ProjectFiles.importFile(s, "pictures", "Cat.png", byteArrayOf(1)))
        assertEquals("pictures/cat_2.png", ProjectFiles.importFile(s, "pictures", "cat.png", byteArrayOf(2)))
        assertEquals("pictures/CAT_3.png", ProjectFiles.importFile(s, "pictures", "CAT.png", byteArrayOf(3)))
        assertEquals(listOf<Byte>(1), s.read("pictures/Cat.png").toList())
        // Import into a folder that does not exist yet creates it.
        assertEquals("sounds/x.wav", ProjectFiles.importFile(s, "sounds", "x.wav", byteArrayOf()))
        root.deleteRecursively()
        Unit
    }

    @Test
    fun hiddenAndExportAreNotShown() {
        assertTrue(!ProjectFiles.isVisible(FileEntry(".murka", ".murka", true, 0, 0)))
        assertTrue(!ProjectFiles.isVisible(FileEntry("export", "export", true, 0, 0)))
        // A file called export, or a nested export folder, is shown.
        assertTrue(ProjectFiles.isVisible(FileEntry("export", "export", false, 0, 0)))
        assertTrue(ProjectFiles.isVisible(FileEntry("export", "a/export", true, 0, 0)))
    }
}
