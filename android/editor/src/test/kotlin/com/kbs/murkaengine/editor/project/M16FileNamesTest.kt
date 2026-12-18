package com.kbs.murkaengine.editor.project

import com.kbs.murkaengine.editor.collision.CollisionFiles
import com.kbs.murkaengine.editor.export.ProjectZip
import com.kbs.murkaengine.editor.project.ProjectPaths.NameProblem
import com.kbs.murkaengine.editor.scene.SceneNames
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** M16 part 3S (docs/m16.md §3S): Cyrillic scene and file names in the editor. */
class M16FileNamesTest {
    private val temp: File = Files.createTempDirectory("murka-3s").toFile()

    @After
    fun cleanUp() {
        temp.deleteRecursively()
    }

    @Test
    fun sceneNamesTakeLettersOfAnyLanguage() {
        for (good in listOf("Уровень1", "Рівень_2", "Їжак", "Ґанок", "ёлка", "_сцена", "Level1", "Main", "end")) {
            assertTrue(good, SceneNames.isSceneName(good))
        }
        for (bad in listOf("", "Уровень 1", "Уровень-1", "1Уровень", "Кот😺", "и\u0306од", "Level.1", "Con", "nul", "COM1", "Lpt9", "a:b")) {
            assertFalse(bad, SceneNames.isSceneName(bad))
        }
        // A decomposed name typed or pasted into the dialog is made one-letter first.
        assertTrue(SceneNames.isSceneName(ProjectPaths.nfc("и\u0306од")))
        // Longer than a file name may be: 128 Cyrillic letters are 256 bytes, plus ".murka".
        assertFalse(SceneNames.isSceneName("я".repeat(128)))
        assertTrue(SceneNames.isSceneName("я".repeat(100)))
    }

    @Test
    fun nfcJoinsSeparateAccentMarks() {
        assertEquals("йод", ProjectPaths.nfc("и\u0306од"))
        assertEquals("ёжик", ProjectPaths.nfc("е\u0308жик"))
        assertEquals("їжак", ProjectPaths.nfc("і\u0308жак"))
        assertEquals("Йод/Ёлка.png", ProjectPaths.nfc("И\u0306од/Е\u0308лка.png"))
        assertEquals("кот.png", ProjectPaths.nfc("кот.png"))
    }

    @Test
    fun newNameProblems() {
        for (good in listOf("кот.png", "Їжак 2.ogg", "картинки", "a b", "console.txt", "com10.txt", "Уровень1.murka", "я".repeat(127))) {
            assertNull(good, ProjectPaths.newNameProblem(good))
        }
        for (c in listOf("/", "\\", ":", "*", "?", "\"", "<", ">", "|", "\u0001", "\u007f")) {
            assertEquals(c, NameProblem.BadChar(c), ProjectPaths.newNameProblem("кот${c}пёс"))
        }
        for (edge in listOf(" кот", "кот ", "кот.", ".кот", "...a")) {
            assertEquals(edge, NameProblem.Edge, ProjectPaths.newNameProblem(edge))
        }
        for (reserved in listOf("con", "CON.txt", "Nul.murka", "aux", "prn.png", "com1", "LPT9.mp3", "con .txt")) {
            assertEquals(reserved, NameProblem.Reserved, ProjectPaths.newNameProblem(reserved))
        }
        assertEquals(NameProblem.Empty, ProjectPaths.newNameProblem(""))
        assertEquals(NameProblem.Empty, ProjectPaths.newNameProblem(".."))
        // 255 bytes in UTF-8 at most: a Cyrillic letter takes two.
        assertEquals(NameProblem.TooLong, ProjectPaths.newNameProblem("я".repeat(128)))
        assertEquals(NameProblem.TooLong, ProjectPaths.newNameProblem("a".repeat(256)))
        // An accent with no one-letter form stays a separate mark after NFC.
        val tilde = ProjectPaths.nfc("и\u0303.png")
        assertEquals(NameProblem.AccentMark("U+0303"), ProjectPaths.newNameProblem(tilde))
        // Old files with such names are still listed and read.
        assertTrue(ProjectPaths.isValidName("a:b.png") && ProjectPaths.isValidName(" кот"))
    }

    @Test
    fun pickedFileNamesAreCleaned() {
        assertEquals("a_b_.png", ProjectFiles.cleanImportName("a:b?.png"))
        assertEquals("кот_пёс_.png", ProjectFiles.cleanImportName("кот*пёс|.png"))
        assertEquals("con_.png", ProjectFiles.cleanImportName("con.png"))
        assertEquals("NUL_", ProjectFiles.cleanImportName("NUL"))
        assertEquals("йод.png", ProjectFiles.cleanImportName("и\u0306од.png"))
        assertEquals("кот.png", ProjectFiles.cleanImportName("кот.png. "))
        assertEquals("картинка.png", ProjectFiles.cleanImportName("/storage/emulated/0/Pictures/картинка.png"))
        for (name in listOf("a:b?.png", "con.png", "и\u0306од.png", "кот.png. ", "\"<>|.png")) {
            assertNull(name, ProjectPaths.newNameProblem(ProjectFiles.cleanImportName(name)))
        }
    }

    @Test
    fun collisionFileNames() {
        assertEquals("collisions/чашка.mcol", CollisionFiles.pathForName("чашка"))
        assertEquals("collisions/йод.mcol", CollisionFiles.pathForName("и\u0306од"))
        assertNull(CollisionFiles.pathForName("a:b"))
        assertNull(CollisionFiles.pathForName("con"))
    }

    /** The local header's general purpose flags of every entry (offset 6), by entry name. */
    private fun localFlags(zip: ByteArray): Map<String, Int> {
        val out = HashMap<String, Int>()
        var at = 0
        fun u16(i: Int) = (zip[i].toInt() and 0xff) or ((zip[i + 1].toInt() and 0xff) shl 8)
        fun u32(i: Int) = u16(i).toLong() or (u16(i + 2).toLong() shl 16)
        while (at + 30 <= zip.size && u32(at) == 0x04034b50L) {
            val flags = u16(at + 6)
            val nameLen = u16(at + 26)
            val extraLen = u16(at + 28)
            val name = String(zip, at + 30, nameLen, Charsets.UTF_8)
            out[name] = flags
            // Java writes sizes in a data descriptor (bit 3): find the next header instead.
            var next = at + 30 + nameLen + extraLen
            while (next + 4 <= zip.size && u32(next) != 0x04034b50L && u32(next) != 0x02014b50L) next++
            at = next
        }
        return out
    }

    @Test
    fun projectZipKeepsCyrillicNamesWithTheUtf8Flag() = runBlocking {
        val src = InternalProjectStorage(File(temp, "src").apply { mkdirs() })
        val files = mapOf(
            "project.mproj" to "mproj 1\n\nname = \"Кириллица\"\nmainScene = \"Уровень1\"\n" +
                "scenes = {\"Уровень1\": {script: res(\"уровень1.murka\")}}\n",
            "уровень1.murka" to "import \"помощник\"\n",
            "помощник.murka" to "var а = 1\n",
            "картинки/миска.png" to "png",
            "сцени/рівень2.mscn" to "mscn 1\n",
        )
        for ((path, text) in files) src.writeText(path, text)
        val out = ByteArrayOutputStream()
        val summary = ProjectZip.export(src, out, "Кириллица")
        assertEquals(files.size, summary.files)
        val bytes = out.toByteArray()
        val flags = localFlags(bytes)
        for (path in files.keys) {
            val name = "Кириллица/$path"
            val f = flags[name] ?: error("$name is not in ${flags.keys}")
            assertTrue("$name has bit 11", f and 0x800 != 0)
        }

        val zipFile = File(temp, "p.zip").apply { writeBytes(bytes) }
        ZipFile(zipFile).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals("Кириллица", plan.gameName)
            assertEquals(files.keys, plan.files.map { it.path }.toSet())
            val dst = InternalProjectStorage(File(temp, "dst").apply { mkdirs() })
            ProjectZip.extract(z, plan, dst)
            for ((path, text) in files) assertEquals(path, text, dst.readText(path))
        }
    }

    private fun zipOf(vararg names: String): File {
        val f = File(temp, "nfd-${System.nanoTime()}.zip")
        ZipOutputStream(f.outputStream()).use { z ->
            for (name in names) {
                z.putNextEntry(ZipEntry(name))
                z.write(if (name.endsWith(".mproj")) "mproj 1\n\nname = \"Ёжик\"\n".toByteArray() else byteArrayOf(1))
                z.closeEntry()
            }
        }
        return f
    }

    @Test
    fun decomposedZipNamesAreImportedAsOneLetterNames() = runBlocking {
        // A zip made on macOS: `й` and `ё` as a letter plus a separate mark.
        val zipFile = zipOf("Е\u0308жик/project.mproj", "Е\u0308жик/и\u0306од.png", "Е\u0308жик/е\u0308лки/шишка.png")
        ZipFile(zipFile).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals(setOf("project.mproj", "йод.png", "ёлки/шишка.png"), plan.files.map { it.path }.toSet())
            val dst = InternalProjectStorage(File(temp, "nfd").apply { mkdirs() })
            ProjectZip.extract(z, plan, dst)
            assertTrue(File(temp, "nfd/йод.png").isFile && File(temp, "nfd/ёлки/шишка.png").isFile)
        }
        // Both spellings of one name are one file: the last entry wins (like `./a.txt`).
        ZipFile(zipOf("project.mproj", "йод.png", "и\u0306од.png")).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals(listOf("project.mproj", "йод.png"), plan.files.map { it.path })
            assertEquals("и\u0306од.png", plan.files[1].entryName)
        }
        assertEquals("Ёжик", ProjectZip.folderName("Е\u0308жик"))
    }
}
