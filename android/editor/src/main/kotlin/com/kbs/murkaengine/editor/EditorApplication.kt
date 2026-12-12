package com.kbs.murkaengine.editor

import android.app.Application
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.export.ExportRunner
import com.kbs.murkaengine.editor.project.ProjectRepository
import com.kbs.murkaengine.editor.settings.AppLocale
import com.kbs.murkaengine.editor.settings.SettingsRepository
import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** Process-wide objects of the editor (plain manual wiring, no DI framework). */
class EditorApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        // Before anything reads the language (the engine bridge, strings): stores English on
        // the very first start (answer 94b) and hands the stored choice to AppCompat.
        AppLocale.init(this)
        AppStrings.init(this)
        // The engine's errors and hints in the same language (also in the :game process,
        // where PlayerActivity sets it again from the run's extra).
        EngineBridge.setLanguage(AppLocale.code)
        // Only in the editor's own process (not ":game"): after an update that adds a launcher
        // icon, keep exactly the one the user chose (SettingsRepository.syncIcon).
        if (!isGameProcess()) appScope.launch(Dispatchers.IO) { settings.syncIcon() }
    }

    private fun isGameProcess(): Boolean =
        android.os.Build.VERSION.SDK_INT >= 28 && getProcessName().endsWith(":game")

    val projects: ProjectRepository by lazy { ProjectRepository(this) }
    val settings: SettingsRepository by lazy { SettingsRepository(this) }

    /** Game export and signing keys (docs/export.md §13.2); passwords live only in its memory. */
    val exports: ExportRunner by lazy { ExportRunner(this) }

    /** For writes that must finish even when the screen that started them is gone. */
    val appScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    /** Open projects (normally one): they outlive the workspace screen while it is covered. */
    private val sessions = HashMap<String, WorkspaceSession>()

    fun session(projectId: String): WorkspaceSession =
        sessions.getOrPut(projectId) { WorkspaceSession(this, projectId).also { it.start() } }

    /** The project's open session, if it has one (export saves its changed files first). */
    fun openSession(projectId: String): WorkspaceSession? = sessions[projectId]

    fun closeSession(projectId: String) {
        sessions.remove(projectId)?.close()
    }

    /** The app goes to the background: unsaved texts go into the autosave right away. */
    fun autosaveAll() {
        for (s in sessions.values.toList()) appScope.launch { s.autosaveNow() }
    }
}
