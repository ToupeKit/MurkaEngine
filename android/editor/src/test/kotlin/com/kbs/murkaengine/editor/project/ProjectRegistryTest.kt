package com.kbs.murkaengine.editor.project

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectRegistryTest {
    private fun tempDir(): File = Files.createTempDirectory("murka-registry").toFile().apply { deleteOnExit() }

    private val internal = RegistryEntry("id-1", "Котик \"и\" рыбки", ProjectLocation.Internal, 100, 200)
    private val folder = RegistryEntry(
        "id-2", "Folder game",
        ProjectLocation.Folder("content://com.android.externalstorage.documents/tree/primary%3AGames", "primary:Games/Folder game"),
        300, 0,
    )

    @Test
    fun survivesARestart() {
        val dir = tempDir()
        val file = File(dir, "projects.mreg")
        ProjectRegistry(file).apply {
            load()
            add(internal)
            add(folder)
            update("id-2") { it.copy(lastOpened = 999) }
        }
        val reloaded = ProjectRegistry(file).load()
        assertEquals(listOf(internal, folder.copy(lastOpened = 999)), reloaded)
        ProjectRegistry(file).apply {
            load()
            remove("id-1")
        }
        assertEquals(listOf(folder.copy(lastOpened = 999)), ProjectRegistry(file).load())
        dir.deleteRecursively()
    }

    @Test
    fun encodedListIsReadable() {
        val text = ProjectRegistry.encode(listOf(internal))
        assertTrue(text.startsWith("mreg 1\n\nprojects = ["))
        assertTrue(text.contains("{id: \"id-1\", name: \"Котик \\\"и\\\" рыбки\", storage: \"internal\""))
        assertEquals(listOf(internal), ProjectRegistry.decode(text))
    }

    @Test
    fun aBrokenFileIsKeptAsideAndTheListStartsEmpty() {
        val dir = tempDir()
        val file = File(dir, "projects.mreg")
        file.writeText("this is not a registry")
        assertEquals(emptyList<RegistryEntry>(), ProjectRegistry(file).load())
        assertTrue(File(dir, "projects.mreg.broken").isFile)
        dir.deleteRecursively()
    }

    @Test
    fun unknownEntriesAndKeysAreSkipped() {
        val text = "mreg 1\nprojects = [{id: \"a\", storage: \"cloud\"}, {name: \"no id\"}, " +
            "{id: \"b\", name: \"B\", storage: \"internal\", extra: 1}]\nlater = 5\n"
        assertEquals(listOf(RegistryEntry("b", "B", ProjectLocation.Internal, 0, 0)), ProjectRegistry.decode(text))
    }
}
