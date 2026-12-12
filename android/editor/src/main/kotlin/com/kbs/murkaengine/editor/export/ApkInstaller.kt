package com.kbs.murkaengine.editor.export

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.IntentCompat
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext

/** Why an install failed, turned into a plain message by the UI. */
enum class InstallFailure {
    /** Installed with another key (or the user must uninstall first). */
    SignatureConflict,

    /** A newer version (higher versionCode) is installed. */
    Downgrade,

    /** The phone cannot run it (an ABI it lacks). */
    Incompatible,
    Storage,

    /** The user said no, or closed the confirmation. */
    Cancelled,
    Blocked,
    Invalid,
    Other,
}

sealed interface InstallStatus {
    data object Idle : InstallStatus
    data object Installing : InstallStatus

    /** The system asks the user to confirm: the visible screen starts [intent]. */
    data class NeedsUser(val intent: Intent) : InstallStatus

    /**
     * The confirmation screen was started; its answer comes through the receiver. Install
     * stays enabled: some Android versions send nothing when the confirmation is closed.
     */
    data object Confirming : InstallStatus
    data object Installed : InstallStatus
    data class Failed(val failure: InstallFailure, val systemMessage: String) : InstallStatus
}

/**
 * The install of one APK: its path, its PackageInstaller session (0 before one is made) and
 * its [status]. One value, so a screen that reads it always sees the APK and the status
 * together (they were once two fields, and a result sheet that read the status only when the
 * path matched never noticed the change: docs/export.md §13.4).
 */
data class InstallState(
    val apk: String? = null,
    val session: Int = 0,
    val status: InstallStatus = InstallStatus.Idle,
) {
    /** What the result sheet of [path] shows (another APK's install shows nothing). */
    fun statusOf(path: String): InstallStatus = if (apk == path) status else InstallStatus.Idle

    /** The transitions (pure, JVM-tested). */
    companion object {
        /** The Install button was tapped for [apk]. */
        fun started(apk: String) = InstallState(apk = apk, status = InstallStatus.Installing)

        /** The session [id] was made for the install that [state] is about. */
        fun sessionCreated(state: InstallState, apk: String, id: Int): InstallState =
            if (state.apk == apk) state.copy(session = id) else state

        /** The session could not be made, written or committed. */
        fun failed(state: InstallState, apk: String, failure: InstallFailure, message: String): InstallState =
            if (state.apk == apk) state.copy(status = InstallStatus.Failed(failure, message)) else state

        /**
         * The status [code] of session [id] arrived ([confirm]: the confirmation activity of
         * `STATUS_PENDING_USER_ACTION`). A result of an older session is ignored.
         */
        fun result(state: InstallState, id: Int, code: Int, message: String, confirm: Intent?): InstallState {
            if (state.apk == null || (id != 0 && state.session != 0 && id != state.session)) return state
            val status = when (code) {
                PackageInstaller.STATUS_PENDING_USER_ACTION ->
                    if (confirm != null) InstallStatus.NeedsUser(confirm) else InstallStatus.Failed(InstallFailure.Other, message)
                PackageInstaller.STATUS_SUCCESS -> InstallStatus.Installed
                else -> InstallStatus.Failed(ApkInstaller.failureOf(code, message), message)
            }
            return state.copy(status = status)
        }

        /** The visible screen started the confirmation of [state]'s [InstallStatus.NeedsUser]. */
        fun userActionStarted(state: InstallState): InstallState =
            if (state.status is InstallStatus.NeedsUser) state.copy(status = InstallStatus.Confirming) else state

        /** The confirmation screen could not be started. */
        fun userActionFailed(state: InstallState, message: String): InstallState =
            if (state.status is InstallStatus.NeedsUser || state.status is InstallStatus.Confirming) {
                state.copy(status = InstallStatus.Failed(InstallFailure.Other, message))
            } else {
                state
            }
    }
}

/**
 * Installs exported games with a [PackageInstaller] session (docs/export.md §13.4), Google's
 * recommended way (`ACTION_INSTALL_PACKAGE` is deprecated):
 *
 * 1. `createSession(MODE_FULL_INSTALL)`, `openWrite("base.apk", 0, size)`, copy, `fsync`, close;
 * 2. `commit` with the IntentSender of a **mutable** PendingIntent to the explicit
 *    [InstallResultReceiver] (target SDK 35+: an immutable one throws; explicit, because a
 *    mutable implicit PendingIntent is refused since Android 14);
 * 3. the receiver gets `EXTRA_STATUS`: `STATUS_PENDING_USER_ACTION` carries the confirmation
 *    activity in `Intent.EXTRA_INTENT`, which the visible activity starts (an activity start
 *    from a receiver would be a background activity launch); the final status follows.
 *
 * Needs `REQUEST_INSTALL_PACKAGES` and the user's "Install unknown apps" permission for the
 * editor ([canInstall], [permissionIntent]).
 */
object ApkInstaller {
    private val _state = MutableStateFlow(InstallState())

    /** The current install; screens read [InstallState.statusOf] for their APK. */
    val state: StateFlow<InstallState> = _state.asStateFlow()

    fun canInstall(context: Context): Boolean = context.packageManager.canRequestPackageInstalls()

    /** The system screen where the user allows MurkaEngine to install apps. */
    fun permissionIntent(context: Context): Intent =
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))

    fun reset() {
        _state.value = InstallState()
    }

    /** The confirmation activity was started; the result arrives in the receiver. */
    fun userActionStarted() {
        _state.update(InstallState::userActionStarted)
    }

    /** The confirmation activity could not be started. */
    fun userActionFailed(message: String) {
        _state.update { InstallState.userActionFailed(it, message) }
    }

    suspend fun install(context: Context, apk: File, packageName: String) {
        val path = apk.path
        _state.value = InstallState.started(path)
        try {
            withContext(Dispatchers.IO) {
                val installer = context.packageManager.packageInstaller
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                    setAppPackageName(packageName)
                    setSize(apk.length())
                    setInstallReason(PackageManager.INSTALL_REASON_USER)
                }
                val id = installer.createSession(params)
                _state.update { InstallState.sessionCreated(it, path, id) }
                try {
                    installer.openSession(id).use { session ->
                        session.openWrite("base.apk", 0, apk.length()).use { out ->
                            apk.inputStream().use { it.copyTo(out, 1 shl 16) }
                            session.fsync(out)
                        }
                        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                        val receiver = Intent(context, InstallResultReceiver::class.java).setPackage(context.packageName)
                        val pending = PendingIntent.getBroadcast(context, id, receiver, flags)
                        session.commit(pending.intentSender)
                    }
                } catch (e: Exception) {
                    runCatching { installer.abandonSession(id) }
                    throw e
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            val message = e.message ?: e.javaClass.simpleName
            _state.update { InstallState.failed(it, path, failureOf(PackageInstaller.STATUS_FAILURE, message), message) }
        }
    }

    /** From [InstallResultReceiver]. */
    internal fun onResult(intent: Intent) {
        val id = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, 0)
        val code = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty()
        val confirm = if (code == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
        } else {
            null
        }
        _state.update { InstallState.result(it, id, code, message, confirm) }
    }

    /**
     * The plain reason of a failed install. The system's message names the exact cause
     * (`INSTALL_FAILED_UPDATE_INCOMPATIBLE` = another key, `INSTALL_FAILED_VERSION_DOWNGRADE`),
     * so it is looked at before the status code.
     */
    fun failureOf(status: Int, systemMessage: String): InstallFailure = when {
        "VERSION_DOWNGRADE" in systemMessage -> InstallFailure.Downgrade
        "UPDATE_INCOMPATIBLE" in systemMessage || "INCONSISTENT_CERTIFICATES" in systemMessage -> InstallFailure.SignatureConflict
        "NO_MATCHING_ABIS" in systemMessage -> InstallFailure.Incompatible
        status == PackageInstaller.STATUS_FAILURE_CONFLICT -> InstallFailure.SignatureConflict
        status == PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> InstallFailure.Incompatible
        status == PackageInstaller.STATUS_FAILURE_STORAGE -> InstallFailure.Storage
        status == PackageInstaller.STATUS_FAILURE_ABORTED -> InstallFailure.Cancelled
        status == PackageInstaller.STATUS_FAILURE_BLOCKED -> InstallFailure.Blocked
        status == PackageInstaller.STATUS_FAILURE_INVALID -> InstallFailure.Invalid
        else -> InstallFailure.Other
    }
}

/** Receives the install session's status (declared in the manifest, not exported). */
class InstallResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        ApkInstaller.onResult(intent)
    }
}
