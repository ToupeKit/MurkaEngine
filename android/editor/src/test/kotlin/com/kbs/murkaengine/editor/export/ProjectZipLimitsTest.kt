package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.project.InternalProjectStorage
import com.kbs.murkaengine.editor.project.readText
import com.kbs.murkaengine.editor.project.writeText
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Regressions of the pre-release audit around project zip import. */
class ProjectZipLimitsTest {
    private val temp: File = Files.createTempDirectory("murka-zip-limits").toFile()

    @After
    fun cleanUp() {
        temp.deleteRecursively()
    }

    /** The picked zip was copied into the cache without any limit (a huge file filled the phone). */
    @Test
    fun copyStopsAtTheRoomLeft() {
        val data = ByteArray(200_000) { it.toByte() }
        val out = ByteArrayOutputStream()
        assertEquals(200_000L, ProjectZip.copyLimited(ByteArrayInputStream(data), out, 200_000))
        assertEquals(200_000, out.size())
        val problem = assertThrows(ProjectZip.ImportProblem.NoRoom::class.java) {
            ProjectZip.copyLimited(ByteArrayInputStream(data), ByteArrayOutputStream(), 100_000)
        }
        assertTrue(problem.needed > 100_000)
        assertEquals(100_000L, problem.free)
        // No room at all (a negative room after the margin).
        assertThrows(ProjectZip.ImportProblem.NoRoom::class.java) {
            ProjectZip.copyLimited(ByteArrayInputStream(data), ByteArrayOutputStream(), -5)
        }
    }

    /** An import into a picked folder overwrote the user's own files of the same names. */
    @Test
    fun conflictsFindExistingFilesOnly() = runBlocking {
        val s = InternalProjectStorage(temp)
        s.writeText("notes.txt", "mine")
        s.writeText("pictures/cat.png", "my cat")
        val plan = ProjectZip.Plan(
            files = listOf(
                ProjectZip.PlannedFile("g/project.mproj", "project.mproj", 10),
                ProjectZip.PlannedFile("g/notes.txt", "notes.txt", 3),
                ProjectZip.PlannedFile("g/pictures/cat.png", "pictures/cat.png", 3),
                ProjectZip.PlannedFile("g/pictures/dog.png", "pictures/dog.png", 3),
            ),
            totalSize = 19,
            gameName = "g",
            skippedKeys = emptyList(),
        )
        val top = s.list("").map { it.name }.toSet()
        assertEquals(listOf("notes.txt", "pictures/cat.png"), ProjectZip.conflicts(plan, s, top))
        // An empty folder has no conflicts.
        val empty = InternalProjectStorage(File(temp, "empty").apply { mkdirs() })
        assertEquals(emptyList<String>(), ProjectZip.conflicts(plan, empty, emptySet()))
        // Nothing was touched.
        assertEquals("mine", s.readText("notes.txt"))
    }
}
