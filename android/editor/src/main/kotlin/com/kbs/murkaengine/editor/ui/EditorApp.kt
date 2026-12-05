package com.kbs.murkaengine.editor.ui

import androidx.compose.animation.ContentTransform
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.ui.about.AboutScreen
import com.kbs.murkaengine.editor.ui.ai.AiChatScreen
import com.kbs.murkaengine.editor.ui.home.HomeScreen
import com.kbs.murkaengine.editor.ui.projects.CreateProjectScreen
import com.kbs.murkaengine.editor.ui.projects.ProjectListScreen
import com.kbs.murkaengine.editor.ui.projects.ProjectSettingsScreen
import com.kbs.murkaengine.editor.ui.collision.CollisionEditorScreen
import com.kbs.murkaengine.editor.ui.scene.SceneEditorScreen
import com.kbs.murkaengine.editor.ui.settings.AppSettingsScreen
import com.kbs.murkaengine.editor.ui.workspace.WorkspaceScreen

/** Screens of the editor; the back stack is a list of these. */
sealed interface Route {
    data object Home : Route
    data object Projects : Route
    data object CreateProject : Route
    data class Workspace(val projectId: String) : Route
    data class ProjectSettings(val projectId: String) : Route
    data class SceneEditor(val projectId: String, val scene: String) : Route
    data class CollisionEditor(val projectId: String, val path: String) : Route
    data object AppSettings : Route
    data object About : Route
    data object AiChat : Route

    companion object {
        fun encode(r: Route): String = when (r) {
            Home -> "home"
            Projects -> "projects"
            CreateProject -> "create"
            is Workspace -> "workspace:${r.projectId}"
            is ProjectSettings -> "projectSettings:${r.projectId}"
            // Scene names have no ':' (letters, digits, _), project ids may.
            is SceneEditor -> "scene:${r.scene}:${r.projectId}"
            // Both parts may hold any character: the path goes first with its length.
            is CollisionEditor -> "collision:${r.path.length}:${r.path}${r.projectId}"
            AppSettings -> "settings"
            About -> "about"
            AiChat -> "ai"
        }

        fun decode(s: String): Route? = when {
            s == "home" -> Home
            s == "projects" -> Projects
            s == "create" -> CreateProject
            s.startsWith("workspace:") -> Workspace(s.substringAfter(':'))
            s.startsWith("projectSettings:") -> ProjectSettings(s.substringAfter(':'))
            s.startsWith("scene:") -> s.removePrefix("scene:").let { SceneEditor(it.substringAfter(':'), it.substringBefore(':')) }
            s.startsWith("collision:") -> decodeCollision(s.removePrefix("collision:"))
            s == "settings" -> AppSettings
            s == "about" -> About
            s == "ai" -> AiChat
            else -> null
        }

        private fun decodeCollision(s: String): Route? {
            val n = s.substringBefore(':').toIntOrNull() ?: return null
            val rest = s.substringAfter(':')
            if (n < 0 || n > rest.length) return null
            return CollisionEditor(rest.substring(n), rest.substring(0, n))
        }
    }
}

private val backStackSaver = Saver<SnapshotStateList<Route>, List<String>>(
    save = { stack -> stack.map(Route::encode) },
    restore = { saved -> mutableStateListOf<Route>().apply { addAll(saved.mapNotNull(Route::decode)) } },
)

/** Navigation actions passed to screens (screens never touch the back stack directly). */
class Navigator(private val stack: SnapshotStateList<Route>) {
    fun push(route: Route) {
        stack.add(route)
    }

    fun back() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    /** Goes back to the project's workspace (the code editor) from an editor opened over it. */
    fun backToWorkspace() {
        while (stack.size > 1 && stack.last() !is Route.Workspace) stack.removeAt(stack.lastIndex)
    }

    /**
     * Shows the project's workspace: goes back to it when it is under the current screen
     * (project settings opened from the code editor), else opens it.
     */
    fun openWorkspace(projectId: String) {
        val target = Route.Workspace(projectId)
        if (target in stack) {
            while (stack.last() != target) stack.removeAt(stack.lastIndex)
        } else {
            stack.add(target)
        }
    }

    /** Replaces the top screen (create project -> the new project). */
    fun replaceTop(route: Route) {
        stack[stack.lastIndex] = route
    }
}

@Composable
fun EditorApp(app: EditorApplication) {
    val stack = rememberSaveable(saver = backStackSaver) { mutableStateListOf<Route>(Route.Home) }
    if (stack.isEmpty()) stack.add(Route.Home)
    val nav = Navigator(stack)
    LaunchedEffect(Unit) { app.projects.refresh() }

    // Forward: the new screen slides in from the end; back (and predictive back): the reverse.
    val forward: ContentTransform =
        (slideInHorizontally(tween(350)) { it / 4 } + fadeIn(tween(350))) togetherWith
            (slideOutHorizontally(tween(350)) { -it / 8 } + fadeOut(tween(200)))
    val backward: ContentTransform =
        (slideInHorizontally(tween(350)) { -it / 8 } + fadeIn(tween(350))) togetherWith
            (slideOutHorizontally(tween(350)) { it / 4 } + fadeOut(tween(200)))

    NavDisplay(
        backStack = stack,
        onBack = { nav.back() },
        transitionSpec = { forward },
        popTransitionSpec = { backward },
        predictivePopTransitionSpec = { backward },
        entryProvider = { route ->
            NavEntry(route, contentKey = Route.encode(route)) {
                when (route) {
                    Route.Home -> HomeScreen(app, nav)
                    Route.Projects -> ProjectListScreen(app, nav)
                    Route.CreateProject -> CreateProjectScreen(app, nav)
                    is Route.Workspace -> WorkspaceScreen(app, nav, route.projectId)
                    is Route.ProjectSettings -> ProjectSettingsScreen(app, nav, route.projectId)
                    is Route.SceneEditor -> SceneEditorScreen(app, nav, route.projectId, route.scene)
                    is Route.CollisionEditor -> CollisionEditorScreen(app, nav, route.projectId, route.path)
                    Route.AppSettings -> AppSettingsScreen(app, nav)
                    Route.About -> AboutScreen(nav)
                    Route.AiChat -> AiChatScreen(nav)
                }
            }
        },
    )
}
