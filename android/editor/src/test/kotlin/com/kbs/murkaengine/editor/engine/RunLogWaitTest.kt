package com.kbs.murkaengine.editor.engine

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RunLogWaitTest {
    private val started = "start\n"
    private val ended = "start\nend\n"

    private fun settle(read: () -> String?, alive: () -> Boolean, timeout: Long = 5000): Pair<String?, Long> {
        var slept = 0L
        val r = runBlocking { readRunLogSettled(read, alive, 100, timeout, { slept += it }) }
        return r to slept
    }

    @Test
    fun finishedLogReturnsAtOnce() {
        val (r, slept) = settle({ ended }, { true })
        assertEquals(ended, r)
        assertEquals(0L, slept)
    }

    @Test
    fun missingLogIsNull() {
        assertEquals(null, settle({ null }, { true }).first)
    }

    @Test
    fun slowShutdownWritesEndLater() {
        var reads = 0
        val (r, slept) = settle({ if (++reads < 4) started else ended }, { true })
        assertEquals(ended, r)
        assertEquals(300L, slept)
    }

    @Test
    fun deadProcessWithoutEndIsFinal() {
        val (r, slept) = settle({ started }, { false })
        assertEquals(started, r)
        assertEquals(0L, slept)
    }

    @Test
    fun deadProcessThatWroteEndJustBefore() {
        var reads = 0
        val (r, _) = settle({ if (++reads < 2) started else ended }, { false })
        assertEquals(ended, r)
    }

    @Test
    fun aliveForeverStopsAtTimeout() {
        val (r, slept) = settle({ started }, { true }, timeout = 1000)
        assertEquals(started, r)
        assertTrue(slept == 1000L)
    }
}
