package com.kbs.murkaengine.editor.project

import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class InternalProjectStorageTest {
    @Test
    fun pathsStayInsideTheProject() {
        assertEquals("a/b.murka", ProjectPaths.normalize("./a//x/../b.murka"))
        assertEquals("", ProjectPaths.normalize(""))
        for (bad in listOf("/etc/passwd", "../x", "a/../../x", "a\\b", "a\u0000b")) {
            assertThrows(bad, IOException::class.java) { ProjectPaths.normalize(bad) }
        }
    }

    @Test
    fun filesAndFolders() = runBlocking {
        val root = Files.createTempDirectory("murka-storage").toFile()
        val s = InternalProjectStorage(root)
        s.writeText("scripts/player.murka", "class Player\nend\n")
        s.writeText("project.mproj", "mproj 1\n")
        s.createDirectory("sprites")
        assertEquals(listOf("scripts", "sprites", "project.mproj"), s.list().map { it.name })
        assertEquals("class Player\nend\n", s.readText("scripts/player.murka"))
        s.writeText("scripts/player.murka", "x")
        assertEquals("x", s.readText("scripts/player.murka"))
        assertEquals("scripts/hero.murka", s.rename("scripts/player.murka", "hero.murka"))
        assertNull(s.stat("scripts/player.murka"))
        assertEquals(1L, s.stat("scripts/hero.murka")?.size)
        s.delete("scripts")
        assertNull(s.stat("scripts"))
        assertThrows(IOException::class.java) { runBlocking { s.delete("") } }
        assertThrows(IOException::class.java) { runBlocking { s.rename("project.mproj", "a/b") } }
        root.deleteRecursively()
        Unit
    }
}
