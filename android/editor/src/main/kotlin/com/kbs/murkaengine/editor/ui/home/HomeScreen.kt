package com.kbs.murkaengine.editor.ui.home

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.AppIconImage
import com.kbs.murkaengine.editor.ui.components.GroupColumn
import com.kbs.murkaengine.editor.ui.components.GroupItem
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.launch

const val TELEGRAM_URL = "https://t.me/KittenBoxStudio"
const val GITHUB_URL = "https://github.com/ToupeKit/MurkaEngine"

/** Opens a link in the browser (or the Telegram app); false when no app can open it. */
fun openLink(context: Context, url: String): Boolean = try {
    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: ActivityNotFoundException) {
    false
}

@Composable
fun HomeScreen(app: EditorApplication, nav: Navigator) {
    val projects by app.projects.projects.collectAsStateWithLifecycle()
    val settings = LocalAppSettings.current
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val noApp = stringResource(R.string.error_no_app_for_link)
    fun link(url: String) {
        if (!openLink(context, url)) scope.launch { snackbar.showSnackbar(noApp) }
    }
    // While the list loads, the button waits (no flicker between the two labels).
    val hasProjects = projects?.isNotEmpty()

    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        contentWindowInsets = WindowInsets.safeDrawing,
    ) { padding ->
        BoxWithConstraints(
            Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            val wide = maxWidth >= 600.dp && maxWidth > maxHeight
            val logo: @Composable () -> Unit = { Logo(settings, big = !wide || maxHeight >= 480.dp) }
            val actions: @Composable () -> Unit = {
                HomeActions(
                    hasProjects = hasProjects,
                    onMain = { nav.push(if (hasProjects == true) Route.Projects else Route.CreateProject) },
                    onSettings = { nav.push(Route.AppSettings) },
                    onTelegram = { link(TELEGRAM_URL) },
                    onGithub = { link(GITHUB_URL) },
                    onAbout = { nav.push(Route.About) },
                )
            }
            if (wide) {
                Row(
                    Modifier
                        .fillMaxSize()
                        .padding(horizontal = 24.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(32.dp),
                ) {
                    Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { logo() }
                    Column(
                        Modifier
                            .weight(1f)
                            .widthIn(max = 480.dp)
                            .verticalScroll(rememberScrollState())
                            .padding(vertical = 16.dp),
                    ) { actions() }
                }
            } else {
                Column(
                    Modifier
                        .fillMaxSize()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Spacer(Modifier.weight(1f))
                    logo()
                    Spacer(Modifier.height(40.dp))
                    Box(Modifier.widthIn(max = 480.dp)) { actions() }
                    Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Logo(settings: AppSettings, big: Boolean) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        AppIconImage(
            icon = settings.icon,
            size = if (big) 144.dp else 104.dp,
            shape = MaterialShapes.Cookie9Sided.toShape(),
        )
        Spacer(Modifier.height(16.dp))
        Text(
            stringResource(R.string.app_name),
            style = if (big) MaterialTheme.typography.displaySmall else MaterialTheme.typography.headlineLarge,
            modifier = Modifier.semantics { heading() },
        )
        Text(
            stringResource(R.string.home_tagline),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun HomeActions(
    hasProjects: Boolean?,
    onMain: () -> Unit,
    onSettings: () -> Unit,
    onTelegram: () -> Unit,
    onGithub: () -> Unit,
    onAbout: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
        Button(
            onClick = onMain,
            enabled = hasProjects != null,
            shapes = ButtonDefaults.shapes(),
            contentPadding = ButtonDefaults.contentPaddingFor(ButtonDefaults.MediumContainerHeight),
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = ButtonDefaults.MediumContainerHeight),
        ) {
            val projects = hasProjects == true
            Icon(
                if (projects) icon(R.drawable.ic_folder) else rememberVectorPainter(Icons.Filled.Add),
                contentDescription = null,
                modifier = Modifier.size(ButtonDefaults.iconSizeFor(ButtonDefaults.MediumContainerHeight)),
            )
            Spacer(Modifier.size(ButtonDefaults.iconSpacingFor(ButtonDefaults.MediumContainerHeight)))
            Text(
                stringResource(if (projects) R.string.home_projects else R.string.action_create_project),
                style = ButtonDefaults.textStyleFor(ButtonDefaults.MediumContainerHeight),
            )
        }
        val chevron: @Composable () -> Unit = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null) }
        val external: @Composable () -> Unit = { Icon(icon(R.drawable.ic_open_in_new), null, Modifier.size(20.dp)) }
        GroupColumn {
            GroupItem(0, 4, stringResource(R.string.settings_title), icon = rememberVectorPainter(Icons.Filled.Settings), trailing = chevron, onClick = onSettings)
            GroupItem(1, 4, stringResource(R.string.home_telegram), supporting = stringResource(R.string.home_telegram_hint), icon = rememberVectorPainter(Icons.AutoMirrored.Filled.Send), trailing = external, onClick = onTelegram)
            GroupItem(2, 4, stringResource(R.string.home_github), supporting = stringResource(R.string.home_github_hint), icon = icon(R.drawable.ic_code), trailing = external, onClick = onGithub)
            GroupItem(3, 4, stringResource(R.string.about_title), icon = rememberVectorPainter(Icons.Filled.Info), trailing = chevron, onClick = onAbout)
        }
    }
}
