package com.kbs.murkaengine.editor.player

import com.kbs.murkaengine.player.core.PlayerActivity
import com.kbs.murkaengine.player.core.RunExtras
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Regression (pre-release audit): an exported game's PlayerActivity is its exported launcher,
 * so any app could start it with the editor-run extras and point the run log over the game's
 * own saves, move the saves, or switch on editor-run behavior. They are read only when the
 * activity is not exported (the editor's `:game` declaration).
 */
class RunExtrasTest {
    private val strings = mapOf(
        PlayerActivity.EXTRA_PROJECT_DIR to "/data/data/evil/project",
        PlayerActivity.EXTRA_SAVE_DIR to "/data/data/game/elsewhere",
        PlayerActivity.EXTRA_LOG_FILE to "/data/data/game/files/saves/save.data",
        PlayerActivity.EXTRA_ORIENTATION to "landscape",
        PlayerActivity.EXTRA_LANGUAGE to "ru",
    )
    private val flags = setOf(PlayerActivity.EXTRA_EDITOR_RUN, PlayerActivity.EXTRA_PHYSICS_DEBUG)

    @Test
    fun untrustedStarterExtrasAreIgnoredWithoutBeingRead() {
        var reads = 0
        val e = RunExtras.read(
            trusted = false,
            string = { reads++; strings[it] },
            flag = { reads++; it in flags },
        )
        // Not even read: a hostile Bundle cannot throw while it is unparcelled either.
        assertEquals(0, reads)
        assertFalse(e.editorRun)
        assertFalse(e.physicsDebug)
        assertNull(e.projectDir)
        assertNull(e.saveDir)
        assertNull(e.logFile)
        assertNull(e.orientation)
        assertNull(e.language)
    }

    @Test
    fun trustedEditorRunReadsEveryExtra() {
        val e = RunExtras.read(trusted = true, string = { strings[it] }, flag = { it in flags })
        assertTrue(e.editorRun)
        assertTrue(e.physicsDebug)
        assertEquals("/data/data/evil/project", e.projectDir)
        assertEquals("/data/data/game/elsewhere", e.saveDir)
        assertEquals("/data/data/game/files/saves/save.data", e.logFile)
        assertEquals("landscape", e.orientation)
        assertEquals("ru", e.language)
        // An empty language is "none".
        assertNull(RunExtras.read(true, { if (it == PlayerActivity.EXTRA_LANGUAGE) "" else null }, { false }).language)
    }
}
