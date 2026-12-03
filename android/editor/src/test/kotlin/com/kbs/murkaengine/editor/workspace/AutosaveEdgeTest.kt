package com.kbs.murkaengine.editor.workspace

import java.io.File
import java.io.IOException
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** Extra edge cases for the autosave policy and store (M13.2 tester pass). */
class AutosaveEdgeTest {
    private fun tmp() = Files.createTempDirectory("murka-autosave-edge").toFile()

    @Test
    fun emptySnapshotIsDiscarded() {
        assertEquals(
            AutosaveDecision.Discard,
            AutosavePolicy.decide(AutosaveSnapshot(10, emptyMap()), 0, emptyMap()),
        )
    }

    @Test
    fun newFileNotOnDiskCountsAsChanged() {
        val snap = AutosaveSnapshot(10, mapOf("new.murka" to ""))
        // An empty unsaved new file that does not exist on disk differs (null != "").
        assertEquals(AutosaveDecision.Ask(snap, listOf("new.murka")), AutosavePolicy.decide(snap, 0, emptyMap()))
        assertEquals(AutosaveDecision.Discard, AutosavePolicy.decide(snap, 0, mapOf("new.murka" to "")))
    }

    @Test
    fun changedFilesAreSorted() {
        val snap = AutosaveSnapshot(10, linkedMapOf("z.murka" to "1", "a.murka" to "2", "m/b.murka" to "3"))
        val d = AutosavePolicy.decide(snap, 0, emptyMap()) as AutosaveDecision.Ask
        assertEquals(listOf("a.murka", "m/b.murka", "z.murka"), d.changedFiles)
    }

    @Test
    fun equalTimeIsNotNewer() {
        val snap = AutosaveSnapshot(5, mapOf("a" to "x"))
        assertEquals(AutosaveDecision.Discard, AutosavePolicy.decide(snap, 5, emptyMap()))
        assertTrue(AutosavePolicy.decide(snap, 4, emptyMap()) is AutosaveDecision.Ask)
    }

    @Test
    fun unicodeAndSpecialTextRoundTrips() {
        val dir = tmp()
        val store = AutosaveStore(File(dir, "p"))
        val text = "кот 🐱\r\n\ttab\u0000nul\n\n"
        val files = mapOf("a b/ü.murka" to text, "empty.murka" to "")
        store.write(files, 1)
        assertEquals(files, store.load()!!.files)
        dir.deleteRecursively()
    }

    @Test
    fun pathsLeavingTheProjectAreRejected() {
        val dir = tmp()
        val store = AutosaveStore(File(dir, "p"))
        for (bad in listOf("../evil.murka", "/abs.murka", "a\\b.murka")) {
            try {
                store.write(mapOf(bad to "x"), 1)
                fail("accepted $bad")
            } catch (_: IOException) {
            }
        }
        assertTrue(!File(dir, "evil.murka").exists())
        // A failed write must not destroy the earlier complete snapshot.
        store.write(mapOf("ok.murka" to "1"), 10)
        try {
            store.write(mapOf("ok.murka" to "2", "../x" to "y"), 20)
            fail()
        } catch (_: IOException) {
        }
        assertEquals("1", store.load()!!.files["ok.murka"])
        dir.deleteRecursively()
    }

    @Test
    fun junkInTheFolderIsIgnored() {
        val dir = tmp()
        val root = File(dir, "p").apply { mkdirs() }
        File(root, "gen-abc").mkdirs()
        File(root, "gen-").mkdirs()
        File(root, "gen-7").writeText("a file, not a folder")
        File(root, "saved").writeText("not a number")
        val store = AutosaveStore(root)
        assertNull(store.load())
        assertEquals(0L, store.lastManualSave())
        dir.deleteRecursively()
    }

    @Test
    fun clockGoingBackKeepsTheNewestSnapshot() {
        val dir = tmp()
        val store = AutosaveStore(File(dir, "p"))
        store.write(mapOf("a" to "old"), 5_000)
        val t = store.write(mapOf("a" to "newer"), 1_000)
        assertTrue(t > 5_000)
        assertEquals("newer", store.load()!!.files["a"])
        dir.deleteRecursively()
    }
}
