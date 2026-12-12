package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.project.InternalProjectStorage
import com.kbs.murkaengine.editor.project.readText
import com.kbs.murkaengine.editor.project.writeText
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectZipTest {
    private val temp: File = Files.createTempDirectory("murka-zip").toFile()

    @After
    fun cleanUp() {
        temp.deleteRecursively()
    }

    private fun zipOf(vararg files: Pair<String, String>): File {
        val f = File(temp, "test-${System.nanoTime()}.zip")
        ZipOutputStream(f.outputStream()).use { z ->
            for ((name, text) in files) {
                z.putNextEntry(ZipEntry(name))
                z.write(text.toByteArray())
                z.closeEntry()
            }
        }
        return f
    }

    private val manifest = "mproj 1\n\nname = \"Cat Game\"\n"

    @Test
    fun projectAtTheTop() {
        ZipFile(zipOf("project.mproj" to manifest, "main.murka" to "x = 1\n", "pictures/cat.png" to "png")).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals(setOf("project.mproj", "main.murka", "pictures/cat.png"), plan.files.map { it.path }.toSet())
            assertEquals("Cat Game", plan.gameName)
            assertEquals(manifest.length + 6L + 3L, plan.totalSize)
        }
    }

    @Test
    fun projectInItsOnlyFolderAndJunkIsIgnored() {
        val zip = zipOf(
            "Cat Game/project.mproj" to manifest,
            "Cat Game/main.murka" to "x = 1\n",
            "Cat Game/.murka/autosave/main.murka" to "old",
            "Cat Game/keys/release.jks" to "secret",
            "__MACOSX/Cat Game/._main.murka" to "junk",
            "Cat Game/.DS_Store" to "junk",
        )
        ZipFile(zip).use { z ->
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            assertEquals(setOf("project.mproj", "main.murka"), plan.files.map { it.path }.toSet())
            assertEquals(listOf("keys/release.jks"), plan.skippedKeys)
        }
    }

    @Test
    fun noProject() {
        ZipFile(zipOf("a/project.mproj" to manifest, "b/main.murka" to "")).use { z ->
            assertThrows(ProjectZip.ImportProblem.NoProject::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
        }
        ZipFile(zipOf("main.murka" to "")).use { z ->
            assertThrows(ProjectZip.ImportProblem.NoProject::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
        }
    }

    @Test
    fun zipSlipIsRefused() {
        for (bad in listOf("../evil.murka", "game/../../evil", "/etc/passwd", "C:/x", "a\\..\\..\\b", "a\u0001b")) {
            ZipFile(zipOf("project.mproj" to manifest, bad to "x")).use { z ->
                assertThrows(bad, ProjectZip.ImportProblem.Unsafe::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
            }
        }
        assertEquals("a/b", ProjectZip.safePath("a\\b"))
        assertEquals("a/b", ProjectZip.safePath("./a//b"))
    }

    @Test
    fun noRoom() {
        ZipFile(zipOf("project.mproj" to manifest)).use { z ->
            val e = assertThrows(ProjectZip.ImportProblem.NoRoom::class.java) { ProjectZip.plan(z, 1000) }
            assertEquals(manifest.length + ProjectZip.FREE_SPACE_MARGIN, e.needed)
            assertEquals(1000L, e.free)
        }
    }

    @Test
    fun tooManyFiles() {
        val f = File(temp, "many.zip")
        ZipOutputStream(f.outputStream()).use { z ->
            for (i in 0..ProjectZip.MAX_ENTRIES) {
                z.putNextEntry(ZipEntry("f$i"))
                z.closeEntry()
            }
        }
        ZipFile(f).use { z ->
            val e = assertThrows(ProjectZip.ImportProblem.TooManyFiles::class.java) { ProjectZip.plan(z, Long.MAX_VALUE) }
            assertEquals(ProjectZip.MAX_ENTRIES + 1, e.count)
        }
    }

    @Test
    fun moreDataThanDeclaredIsRefused() {
        val ok = ProjectZip.limited(ByteArrayInputStream(ByteArray(10)), 10, "a").readBytes()
        assertEquals(10, ok.size)
        assertThrows(ProjectZip.ImportProblem.Inflates::class.java) {
            ProjectZip.limited(ByteArrayInputStream(ByteArray(11)), 10, "a").readBytes()
        }
        assertThrows(ProjectZip.ImportProblem.Inflates::class.java) {
            val s = ProjectZip.limited(ByteArrayInputStream(ByteArray(2)), 1, "a")
            s.read()
            s.read()
        }
    }

    @Test
    fun exportAndImportRoundTrip() = runBlocking {
        val src = InternalProjectStorage(File(temp, "src").apply { mkdirs() })
        src.writeText("project.mproj", manifest)
        src.writeText("main.murka", "x = 1\n")
        src.writeText("scenes/level.mscn", "mscn 1\n")
        src.writeText(".murka/autosave/main.murka", "old")
        src.writeText("export/old.apk", "apk")
        src.writeText("release.p12", "secret")
        val out = ByteArrayOutputStream()
        val summary = ProjectZip.export(src, out, "Cat: Game")
        assertEquals(3, summary.files)
        assertEquals(listOf("release.p12"), summary.skippedKeys)
        val zipFile = File(temp, "round.zip").apply { writeBytes(out.toByteArray()) }
        ZipFile(zipFile).use { z ->
            val names = z.entries().asSequence().map { it.name }.toSet()
            assertEquals(setOf("Cat_ Game/project.mproj", "Cat_ Game/main.murka", "Cat_ Game/scenes/level.mscn"), names)
            val plan = ProjectZip.plan(z, Long.MAX_VALUE)
            val dst = InternalProjectStorage(File(temp, "dst").apply { mkdirs() })
            val progress = ArrayList<Int>()
            ProjectZip.extract(z, plan, dst) { progress += it }
            assertEquals(listOf(1, 2, 3), progress)
            assertEquals("x = 1\n", dst.readText("main.murka"))
            assertEquals("mscn 1\n", dst.readText("scenes/level.mscn"))
            assertEquals(manifest, dst.readText("project.mproj"))
            assertNull(dst.stat("release.p12"))
        }
    }

    @Test
    fun names() {
        assertEquals("Cat", ProjectZip.uniqueName("Cat", listOf("Dog")))
        assertEquals("Cat (2)", ProjectZip.uniqueName("Cat", listOf("cat")))
        assertEquals("Cat (3)", ProjectZip.uniqueName(" Cat ", listOf("Cat", "Cat (2)")))
        assertEquals("Game", ProjectZip.uniqueName("  ", emptyList()))
        assertEquals("game", ProjectZip.folderName(".."))
        assertEquals("a_b_c", ProjectZip.folderName("a/b\\c"))
        assertTrue(ProjectZip.isSigningKey("x/Release.JKS"))
        assertTrue(!ProjectZip.isSigningKey("cat.png"))
    }
}
