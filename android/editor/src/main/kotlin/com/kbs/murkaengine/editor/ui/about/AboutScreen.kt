package com.kbs.murkaengine.editor.ui.about

import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.settings.AppIcon
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.components.AppIconImage
import com.kbs.murkaengine.editor.ui.components.FormColumn
import com.kbs.murkaengine.editor.ui.components.GroupColumn
import com.kbs.murkaengine.editor.ui.components.GroupItem
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.SectionTitle
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.home.GITHUB_URL
import com.kbs.murkaengine.editor.ui.home.TELEGRAM_URL
import com.kbs.murkaengine.editor.ui.home.openLink
import kotlinx.coroutines.launch

/** A third-party component: name, license (SPDX-like text) and what it is used for. */
private data class Component(val name: String, val license: String, val purposeRes: Int, val url: String)

/**
 * The third-party list (docs/ARCHITECTURE.md §17 and android/editor/build.gradle.kts).
 * Names and license identifiers are not translated.
 */
private val editorComponents = listOf(
    Component("Jetpack Compose, Material 3", "Apache-2.0", R.string.about_use_ui, "https://developer.android.com/jetpack/androidx"),
    Component("AndroidX Activity, Lifecycle, Navigation 3, DataStore", "Apache-2.0", R.string.about_use_android, "https://developer.android.com/jetpack/androidx"),
    Component("Kotlin standard library, kotlinx.coroutines", "Apache-2.0", R.string.about_use_kotlin, "https://kotlinlang.org"),
    Component("MaterialKolor material-color-utilities", "MIT, Apache-2.0", R.string.about_use_colors, "https://github.com/jordond/materialkolor"),
    Component("Poko", "Apache-2.0", R.string.about_use_kotlin, "https://github.com/drewhamilton/Poko"),
    Component("Material icons", "Apache-2.0", R.string.about_use_icons, "https://fonts.google.com/icons"),
    Component("Sora Editor", "LGPL-2.1-or-later", R.string.about_use_code_editor, "https://github.com/Rosemoe/sora-editor"),
)

private val engineComponents = listOf(
    Component("Box2D", "MIT", R.string.about_use_physics, "https://box2d.org"),
    Component("Noto Sans", "SIL OFL 1.1", R.string.about_use_font, "https://notofonts.github.io"),
    Component("Symphonia", "MPL-2.0", R.string.about_use_audio, "https://github.com/pdeljanov/Symphonia"),
    Component("fontdue", "MIT, Apache-2.0, Zlib", R.string.about_use_text, "https://github.com/mooman219/fontdue"),
    Component("ttf-parser", "MIT, Apache-2.0", R.string.about_use_text, "https://github.com/harfbuzz/ttf-parser"),
    Component("glow", "MIT, Apache-2.0, Zlib", R.string.about_use_graphics, "https://github.com/grovesNL/glow"),
    Component("glam", "MIT, Apache-2.0", R.string.about_use_math, "https://github.com/bitshifter/glam-rs"),
    Component("png", "MIT, Apache-2.0", R.string.about_use_images, "https://github.com/image-rs/image-png"),
    Component("zune-jpeg, zune-core", "MIT, Apache-2.0, Zlib", R.string.about_use_images, "https://github.com/etemesi254/zune-image"),
    Component("rtrb", "MIT, Apache-2.0", R.string.about_use_audio, "https://github.com/mgeier/rtrb"),
    Component("indexmap", "Apache-2.0, MIT", R.string.about_use_language, "https://github.com/indexmap-rs/indexmap"),
    Component("jni-sys, libc, log", "MIT, Apache-2.0", R.string.about_use_android, "https://crates.io"),
)

private const val GPL_URL = "https://www.gnu.org/licenses/gpl-3.0.html"

@Composable
fun AboutScreen(nav: Navigator) {
    val context = LocalContext.current
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val noApp = stringResource(R.string.error_no_app_for_link)
    fun link(url: String) {
        if (!openLink(context, url)) scope.launch { snackbar.showSnackbar(noApp) }
    }
    val version = remember {
        runCatching {
            val pm = context.packageManager
            val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getPackageInfo(context.packageName, PackageManager.PackageInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.getPackageInfo(context.packageName, 0)
            }
            info.versionName
        }.getOrNull() ?: "?"
    }

    ScreenScaffold(title = stringResource(R.string.about_title), onBack = nav::back, snackbarHostState = snackbar) { padding ->
        FormColumn(padding) {
            Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                AppIconImage(AppIcon.Saturn, 88.dp, CircleShape)
                Spacer(Modifier.height(12.dp))
                Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineMedium)
                Text(
                    stringResource(R.string.about_version, version),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            SectionTitle(stringResource(R.string.about_license))
            Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainer) {
                Column(Modifier.padding(16.dp)) {
                    Text(stringResource(R.string.about_license_text), style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                    Text(stringResource(R.string.about_game_exception), style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                    Text(
                        stringResource(R.string.about_fork_terms),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            GroupColumn {
                GroupItem(0, 3, stringResource(R.string.about_gpl), supporting = GPL_URL, icon = icon(R.drawable.ic_license), onClick = { link(GPL_URL) })
                GroupItem(1, 3, stringResource(R.string.home_github), supporting = GITHUB_URL, icon = icon(R.drawable.ic_code), onClick = { link(GITHUB_URL) })
                GroupItem(2, 3, stringResource(R.string.home_telegram), supporting = TELEGRAM_URL, icon = rememberVectorPainter(Icons.AutoMirrored.Filled.Send), onClick = { link(TELEGRAM_URL) })
            }

            SectionTitle(stringResource(R.string.about_third_party_editor))
            ComponentList(editorComponents, ::link)
            SectionTitle(stringResource(R.string.about_third_party_engine))
            ComponentList(engineComponents, ::link)
        }
    }
}

@Composable
private fun ComponentList(items: List<Component>, open: (String) -> Unit) {
    GroupColumn {
        items.forEachIndexed { i, c ->
            GroupItem(
                index = i,
                count = items.size,
                title = c.name,
                supporting = stringResource(R.string.about_component, c.license, stringResource(c.purposeRes)),
                onClick = { open(c.url) },
                trailing = { Icon(icon(R.drawable.ic_open_in_new), null) },
            )
        }
    }
}
