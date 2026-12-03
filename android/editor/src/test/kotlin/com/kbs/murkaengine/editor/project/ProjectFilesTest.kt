package com.kbs.murkaengine.editor.project

import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectFilesTest {
    @Test
    fun importNames() {
        assertEquals("cat.png", ProjectFiles.uniqueName("cat.png", setOf("dog.png")))
        assertEquals("cat_2.png", ProjectFiles.uniqueName("cat.png", setOf("cat.png")))
        assertEquals("cat_3.png", ProjectFiles.uniqueName("cat.png", setOf("cat.png", "cat_2.png")))
        // Case does not make a name free (SD cards, and less confusion in scripts).
        assertEquals("cat_2.png", ProjectFiles.uniqueName("cat.png", setOf("Cat.PNG")))
        assertEquals("Makefile_2", ProjectFiles.uniqueName("Makefile", setOf("makefile")))
        assertEquals(".env_2", ProjectFiles.uniqueName(".env", setOf(".env")))
        assertEquals("cat.png", ProjectFiles.cleanImportName("/storage/emulated/0/cat.png"))
        assertEquals("song.mp3", ProjectFiles.cleanImportName("..song.mp3"))
        assertEquals("file", ProjectFiles.cleanImportName(null))
        assertEquals("ab.txt", ProjectFiles.cleanImportName("a\u0001b.txt"))
    }

    @Test
    fun suggestedFolders() {
        assertEquals("pictures", ProjectFiles.suggestedFolder("cat.PNG", null))
        assertEquals("pictures", ProjectFiles.suggestedFolder("x", "image/webp"))
        assertEquals("sounds", ProjectFiles.suggestedFolder("jump.ogg", "application/ogg"))
        assertEquals("sounds", ProjectFiles.suggestedFolder("music.mp3", null))
        assertEquals("fonts", ProjectFiles.suggestedFolder("Pixel.ttf", "application/octet-stream"))
        assertEquals("fonts", ProjectFiles.suggestedFolder("a.otf", null))
        assertEquals("", ProjectFiles.suggestedFolder("level.json", "application/json"))
        assertTrue(ProjectFiles.isText("main.MURKA"))
        assertTrue(ProjectFiles.isText("project.mproj"))
        assertFalse(ProjectFiles.isText("cat.png"))
        assertEquals("enemy.mpl", ProjectFiles.withScriptExtension(" enemy ", ".mpl"))
        assertEquals("notes.txt", ProjectFiles.withScriptExtension("notes.txt", ".murka"))
    }

    @Test
    fun treeAndOperationsOnInternalStorage() = runBlocking {
        val root = Files.createTempDirectory("murka-files").toFile()
        val s = InternalProjectStorage(root)
        s.writeText("project.mproj", "mproj 1\n")
        s.writeText("main.murka", "print(1)\n")
        s.writeText("scripts/enemy.murka", "")
        s.writeText(".murka/state", "hidden")
        s.writeText("export/game.apk", "apk")
        val closed = ProjectFiles.tree(s, emptySet()).map { it.entry.path to it.depth }
        assertEquals(listOf("scripts" to 0, "main.murka" to 0, "project.mproj" to 0), closed)
        val open = ProjectFiles.tree(s, setOf("scripts")).map { it.entry.path to it.depth }
        assertEquals(listOf("scripts" to 0, "scripts/enemy.murka" to 1, "main.murka" to 0, "project.mproj" to 0), open)

        // Import never overwrites: a second copy gets a new name.
        assertEquals("pictures/cat.png", ProjectFiles.importFile(s, "pictures", "cat.png", byteArrayOf(1)))
        assertEquals("pictures/cat_2.png", ProjectFiles.importFile(s, "pictures", "cat.png", byteArrayOf(2)))
        assertEquals(listOf<Byte>(1), s.read("pictures/cat.png").toList())
        assertEquals("song.ogg", ProjectFiles.importFile(s, "", "song.ogg", byteArrayOf(3)))

        // Rename and delete with folders.
        assertEquals("pictures/hero.png", s.rename("pictures/cat.png", "hero.png"))
        s.delete("pictures")
        assertFalse(File(root, "pictures").exists())
        root.deleteRecursively()
        Unit
    }

    @Test
    fun runMirrorCopiesOnlyChanges() = runBlocking {
        val root = Files.createTempDirectory("murka-src").toFile()
        val target = Files.createTempDirectory("murka-mirror").toFile()
        val s = InternalProjectStorage(root)
        s.writeText("project.mproj", "mproj 1\n")
        s.writeText("scripts/a.murka", "a")
        s.writeText(".murka/x", "hidden")
        val mirror = RunMirror(File(target, "m"))
        assertEquals(RunMirror.Stats(copied = 2, deleted = 0, kept = 0), mirror.sync(s))
        assertEquals("a", File(target, "m/scripts/a.murka").readText())
        assertFalse(File(target, "m/.murka").exists())
        // Nothing changed: nothing copied.
        assertEquals(RunMirror.Stats(copied = 0, deleted = 0, kept = 2), mirror.sync(s))
        // A changed size, a deleted file and a new folder.
        s.writeText("scripts/a.murka", "aa")
        s.delete("project.mproj")
        s.writeText("sounds/s.wav", "w")
        val stats = mirror.sync(s)
        assertEquals(2, stats.copied)
        assertEquals(1, stats.deleted)
        assertFalse(File(target, "m/project.mproj").exists())
        assertEquals("aa", File(target, "m/scripts/a.murka").readText())
        // A full resync copies everything; put() updates one file.
        assertEquals(2, mirror.sync(s, full = true).copied)
        mirror.put("scripts/a.murka", "b".toByteArray(), 0)
        assertEquals("b", File(target, "m/scripts/a.murka").readText())
        root.deleteRecursively()
        target.deleteRecursively()
        Unit
    }
}
