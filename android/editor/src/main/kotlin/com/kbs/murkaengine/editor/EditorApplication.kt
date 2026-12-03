package com.kbs.murkaengine.editor

import android.app.Application
import com.kbs.murkaengine.editor.project.ProjectRepository
import com.kbs.murkaengine.editor.settings.SettingsRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** Process-wide objects of the editor (plain manual wiring, no DI framework). */
class EditorApplication : Application() {
    val projects: ProjectRepository by lazy { ProjectRepository(this) }
    val settings: SettingsRepository by lazy { SettingsRepository(this) }

    /** For writes that must finish even when the screen that started them is gone. */
    val appScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
}
