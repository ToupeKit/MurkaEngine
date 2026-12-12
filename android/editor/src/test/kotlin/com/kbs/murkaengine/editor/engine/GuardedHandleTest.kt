package com.kbs.murkaengine.editor.engine

import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Regression (pre-release audit): the export's progress poll and Cancel (main thread) could
 * call exportProgress/exportCancel with a handle the export had just freed (IO thread), a
 * use-after-free in libmurka.so.
 */
class GuardedHandleTest {
    @Test
    fun useAfterCloseDoesNothingAndFreeRunsOnce() {
        val freed = AtomicInteger()
        val h = GuardedHandle(42L) { assertEquals(42L, it); freed.incrementAndGet() }
        assertEquals(42L, h.use { it })
        assertFalse(h.isClosed)
        h.close()
        h.close()
        assertEquals(1, freed.get())
        assertTrue(h.isClosed)
        assertNull(h.use { error("a freed handle reached native code") })
    }

    @Test
    fun closeWaitsForARunningUseAndNoUseSeesAFreedHandle() {
        val freed = AtomicBoolean(false)
        val h = GuardedHandle(7L) { freed.set(true) }
        val bad = AtomicInteger()
        val start = CountDownLatch(1)
        val pollers = (1..4).map {
            thread {
                start.await()
                repeat(20_000) { h.use { if (freed.get()) bad.incrementAndGet() } }
            }
        }
        start.countDown()
        Thread.sleep(5)
        h.close()
        pollers.forEach { it.join() }
        assertTrue(freed.get())
        assertEquals(0, bad.get())
    }
}
