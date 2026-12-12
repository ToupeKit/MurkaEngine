package com.kbs.murkaengine.editor.workspace

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AutosaveTest {
    private val snap = AutosaveSnapshot(2_000, mapOf("main.murka" to "new", "a/b.murka" to "same"))

    @Test
    fun decisions() {
        assertEquals(AutosaveDecision.None, AutosavePolicy.decide(null, 0, emptyMap()))
        // Older than (or as old as) the last manual save: dropped without asking.
        assertEquals(AutosaveDecision.Discard, AutosavePolicy.decide(snap, 2_000, emptyMap()))
        // Newer, and a file differs: ask, listing only the changed files.
        assertEquals(
            AutosaveDecision.Ask(snap, listOf("main.murka")),
            AutosavePolicy.decide(snap, 1_000, mapOf("main.murka" to "old", "a/b.murka" to "same")),
        )
        // A deleted file counts as changed.
        assertEquals(
            AutosaveDecision.Ask(snap, listOf("a/b.murka", "main.murka")),
            AutosavePolicy.decide(snap, 0, mapOf("main.murka" to null)),
        )
        // A manual save cut off after writing the files but before recording itself: the
        // texts are equal, nothing to ask.
        assertEquals(
            AutosaveDecision.Discard,
            AutosavePolicy.decide(snap, 1_000, mapOf("main.murka" to "new", "a/b.murka" to "same")),
        )
    }

    @Test
    fun storeKeepsTheNewestCompleteSnapshot() {
        val dir = Files.createTempDirectory("murka-autosave").toFile()
        val store = AutosaveStore(File(dir, "p1"))
        assertNull(store.load())
        assertEquals(0L, store.lastManualSave())
        val t1 = store.write(mapOf("main.murka" to "one", "scripts/p.murka" to "кот"), time = 100)
        val t2 = store.write(mapOf("main.murka" to "two"), time = 100)
        assertTrue("times grow even with the same clock", t2 > t1)
        assertEquals(AutosaveSnapshot(t2, mapOf("main.murka" to "two")), store.load())
        assertEquals(1, File(dir, "p1").listFiles()!!.count { it.name.startsWith("gen-") })
        // A snapshot cut off while writing (a .tmp folder) is never loaded.
        File(dir, "p1/gen-999.tmp/files").mkdirs()
        File(dir, "p1/gen-999.tmp/files/main.murka").writeText("half")
        assertEquals("two", store.load()!!.files["main.murka"])
        // The next write removes the leftover.
        store.write(mapOf("main.murka" to "three"), time = 1_000)
        assertTrue(File(dir, "p1").listFiles()!!.none { it.name.endsWith(".tmp") })
        store.markManualSave(5_000)
        assertEquals(5_000L, store.lastManualSave())
        store.clear()
        assertNull(store.load())
        assertEquals(5_000L, store.lastManualSave())
        store.deleteAll()
        assertTrue(!File(dir, "p1").exists())
        dir.deleteRecursively()
    }
}
