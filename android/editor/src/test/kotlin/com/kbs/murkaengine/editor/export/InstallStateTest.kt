package com.kbs.murkaengine.editor.export

import android.content.Intent
import android.content.pm.PackageInstaller
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** The install state machine behind the result sheet's Install button (docs/export.md §13.4). */
class InstallStateTest {
    private val apk = "/cache/export/p1/Cat-1.0.0-debug.apk"

    /**
     * An Intent without running its constructor (the JVM tests' android.jar throws in every
     * method): the state machine only keeps the reference.
     */
    private fun confirmIntent(): Intent {
        val field = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe").apply { isAccessible = true }
        val unsafe = field.get(null)
        return unsafe.javaClass.getMethod("allocateInstance", Class::class.java).invoke(unsafe, Intent::class.java) as Intent
    }

    @Test
    fun tapShowsInstallingForThisApkAtOnce() {
        // The regression: before the tap the sheet's APK has no install; right after it the
        // same state value says Installing for that APK (the sheet reads one value, so it
        // always recomposes on a change).
        val idle = InstallState()
        assertEquals(InstallStatus.Idle, idle.statusOf(apk))
        val started = InstallState.started(apk)
        assertEquals(InstallStatus.Installing, started.statusOf(apk))
        // Another APK's sheet shows nothing.
        assertEquals(InstallStatus.Idle, started.statusOf("/cache/export/p2/Dog-1.0.0.apk"))
    }

    @Test
    fun confirmationThenSuccess() {
        val intent = confirmIntent()
        var s = InstallState.sessionCreated(InstallState.started(apk), apk, 42)
        assertEquals(42, s.session)
        s = InstallState.result(s, 42, PackageInstaller.STATUS_PENDING_USER_ACTION, "", intent)
        val needs = s.statusOf(apk)
        assertTrue(needs is InstallStatus.NeedsUser)
        assertSame(intent, (needs as InstallStatus.NeedsUser).intent)
        s = InstallState.userActionStarted(s)
        assertEquals(InstallStatus.Confirming, s.statusOf(apk))
        // Started twice (a recomposition): nothing changes.
        assertEquals(s, InstallState.userActionStarted(s))
        s = InstallState.result(s, 42, PackageInstaller.STATUS_SUCCESS, "", null)
        assertEquals(InstallStatus.Installed, s.statusOf(apk))
    }

    @Test
    fun confirmationWithoutItsIntentFails() {
        val s = InstallState.result(InstallState.started(apk), 0, PackageInstaller.STATUS_PENDING_USER_ACTION, "no intent", null)
        assertEquals(InstallStatus.Failed(InstallFailure.Other, "no intent"), s.statusOf(apk))
    }

    @Test
    fun confirmationThatCannotStartFails() {
        var s = InstallState.result(InstallState.started(apk), 0, PackageInstaller.STATUS_PENDING_USER_ACTION, "", confirmIntent())
        s = InstallState.userActionFailed(s, "no activity")
        assertEquals(InstallStatus.Failed(InstallFailure.Other, "no activity"), s.statusOf(apk))
        // Only a waiting confirmation can fail this way.
        val installed = InstallState(apk, 1, InstallStatus.Installed)
        assertEquals(installed, InstallState.userActionFailed(installed, "x"))
    }

    @Test
    fun cancelledAndFailedResults() {
        val started = InstallState.sessionCreated(InstallState.started(apk), apk, 7)
        assertEquals(
            InstallStatus.Failed(InstallFailure.Cancelled, ""),
            InstallState.result(started, 7, PackageInstaller.STATUS_FAILURE_ABORTED, "", null).statusOf(apk),
        )
        assertEquals(
            InstallStatus.Failed(InstallFailure.SignatureConflict, "INSTALL_FAILED_UPDATE_INCOMPATIBLE"),
            InstallState.result(started, 7, PackageInstaller.STATUS_FAILURE, "INSTALL_FAILED_UPDATE_INCOMPATIBLE", null).statusOf(apk),
        )
        assertEquals(
            InstallStatus.Failed(InstallFailure.Other, "boom"),
            InstallState.failed(started, apk, InstallFailure.Other, "boom").statusOf(apk),
        )
    }

    @Test
    fun staleResultsAreIgnored() {
        // A result of an older session (the user tapped Install again) does not change the new one.
        val second = InstallState.sessionCreated(InstallState.started(apk), apk, 9)
        assertEquals(second, InstallState.result(second, 8, PackageInstaller.STATUS_SUCCESS, "", null))
        // Nothing to report on after a reset (a new export).
        assertEquals(InstallState(), InstallState.result(InstallState(), 9, PackageInstaller.STATUS_SUCCESS, "", null))
        // A session or failure of another APK does not touch this one.
        assertEquals(second, InstallState.sessionCreated(second, "/other.apk", 10))
        assertEquals(second, InstallState.failed(second, "/other.apk", InstallFailure.Other, "x"))
    }
}
