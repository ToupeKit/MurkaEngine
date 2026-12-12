package com.kbs.murkaengine.editor.ui.settings

import android.os.Build
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Info
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.settings.AppIcon
import com.kbs.murkaengine.editor.settings.AppLanguage
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.settings.SeedColor
import com.kbs.murkaengine.editor.settings.ThemeMode
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.components.AppIconImage
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.FormColumn
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.SectionTitle
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.theme.isDark
import com.kbs.murkaengine.editor.ui.theme.seedColorScheme
import kotlinx.coroutines.launch

@Composable
private fun seedLabel(seed: SeedColor): String = stringResource(
    when (seed) {
        SeedColor.Wallpaper -> R.string.color_wallpaper
        SeedColor.Purple -> R.string.color_purple
        SeedColor.Blue -> R.string.color_blue
        SeedColor.Green -> R.string.color_green
        SeedColor.Red -> R.string.color_red
        SeedColor.Orange -> R.string.color_orange
        SeedColor.Yellow -> R.string.color_yellow
        SeedColor.Gray -> R.string.color_gray
    },
)

@Composable
private fun iconLabel(icon: AppIcon): String = stringResource(
    when (icon) {
        AppIcon.SaturnStars -> R.string.icon_saturn_stars
        AppIcon.Saturn -> R.string.icon_saturn
        AppIcon.Kitten -> R.string.icon_kitten
        AppIcon.Volumetric -> R.string.icon_volumetric
    },
)

/** App settings (docs/editor-ui.md): every change is saved and applied at once. */
@Composable
fun AppSettingsScreen(app: EditorApplication, nav: Navigator) {
    // From the composition local, not a parameter: see LocalAppSettings.
    val settings = LocalAppSettings.current
    val scope = rememberCoroutineScope()
    var pendingIcon by rememberSaveable { mutableStateOf<AppIcon?>(null) }

    ScreenScaffold(title = stringResource(R.string.settings_title), onBack = nav::back) { padding ->
        FormColumn(padding) {
            SectionTitle(stringResource(R.string.settings_language))
            // Each language in its own name (not translated); no "System" choice (answer 94b).
            // AppCompat recreates the activity, so the whole app switches at once.
            ChoiceGroup(
                choices = AppLanguage.entries.map { Choice(it, stringResource(it.nativeName)) },
                selected = settings.language,
                onSelect = { language -> app.settings.setLanguage(language) },
            )

            SectionTitle(stringResource(R.string.settings_color))
            ColorPicker(settings) { seed -> scope.launch { app.settings.setSeed(seed) } }

            SectionTitle(stringResource(R.string.settings_theme))
            ChoiceGroup(
                choices = listOf(
                    Choice(ThemeMode.System, stringResource(R.string.theme_system)),
                    Choice(ThemeMode.Light, stringResource(R.string.theme_light)),
                    Choice(ThemeMode.Dark, stringResource(R.string.theme_dark)),
                    Choice(ThemeMode.Black, stringResource(R.string.theme_black)),
                ),
                selected = settings.theme,
                onSelect = { mode -> scope.launch { app.settings.setTheme(mode) } },
            )

            SectionTitle(stringResource(R.string.settings_app_icon))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AppIcon.entries.forEach { icon ->
                    IconOption(
                        icon = icon,
                        label = iconLabel(icon),
                        selected = settings.icon == icon,
                        onClick = { if (settings.icon != icon) pendingIcon = icon },
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            SectionTitle(stringResource(R.string.settings_code_editor))
            Row(
                Modifier
                    .fillMaxWidth()
                    .selectable(
                        selected = settings.autoIndent,
                        role = Role.Switch,
                        onClick = { scope.launch { app.settings.setAutoIndent(!settings.autoIndent) } },
                    )
                    .padding(horizontal = 4.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.settings_auto_indent), style = MaterialTheme.typography.bodyLarge)
                    Text(
                        stringResource(R.string.settings_auto_indent_hint),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(checked = settings.autoIndent, onCheckedChange = null)
            }

            Row(
                Modifier.padding(top = 16.dp, start = 4.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Icon(Icons.Filled.Info, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    stringResource(R.string.settings_apply_note),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }

    pendingIcon?.let { icon ->
        AlertDialog(
            onDismissRequest = { pendingIcon = null },
            icon = { AppIconImage(icon, 48.dp, CircleShape) },
            title = { Text(stringResource(R.string.icon_dialog_title, iconLabel(icon))) },
            text = { Text(stringResource(R.string.icon_dialog_text)) },
            confirmButton = {
                TextButton(onClick = {
                    pendingIcon = null
                    scope.launch { app.settings.setIcon(icon) }
                }) { Text(stringResource(R.string.icon_dialog_confirm)) }
            },
            dismissButton = { TextButton(onClick = { pendingIcon = null }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }
}

/**
 * The seed colors as swatches: each shows the calm colors its scheme really uses (not the
 * raw seed), so the preview matches the result.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColorPicker(settings: AppSettings, onSelect: (SeedColor) -> Unit) {
    val dark = settings.isDark()
    val context = LocalContext.current
    val seeds = SeedColor.entries.filter { it != SeedColor.Wallpaper || AppSettings.wallpaperColorsAvailable }
    FlowRow(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        seeds.forEach { seed ->
            val scheme = remember(seed, dark) {
                if (seed == SeedColor.Wallpaper && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
                } else {
                    seedColorScheme((seed.argb ?: 0xFF7E5BB5).toInt(), dark, neutral = seed == SeedColor.Gray)
                }
            }
            Swatch(
                label = seedLabel(seed),
                primary = scheme.primary,
                secondary = scheme.secondaryContainer,
                tertiary = scheme.tertiaryContainer,
                selected = settings.seed == seed,
                wallpaper = seed == SeedColor.Wallpaper,
                onClick = { onSelect(seed) },
            )
        }
    }
    if (!AppSettings.wallpaperColorsAvailable) {
        Text(
            stringResource(R.string.color_wallpaper_unavailable),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun Swatch(
    label: String,
    primary: Color,
    secondary: Color,
    tertiary: Color,
    selected: Boolean,
    wallpaper: Boolean,
    onClick: () -> Unit,
) {
    Column(
        Modifier
            .width(88.dp)
            .clip(MaterialTheme.shapes.large)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
            .padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier
                .size(56.dp)
                .clip(CircleShape)
                .then(
                    if (selected) Modifier.border(BorderStroke(3.dp, MaterialTheme.colorScheme.onSurface), CircleShape) else Modifier,
                ),
        ) {
            // Three tones of the scheme: primary on top, the two containers below.
            Column(Modifier.size(56.dp)) {
                Box(Modifier.fillMaxWidth().weight(1f).background(primary))
                Row(Modifier.fillMaxWidth().weight(1f)) {
                    Box(Modifier.weight(1f).size(28.dp).background(secondary))
                    Box(Modifier.weight(1f).size(28.dp).background(tertiary))
                }
            }
            if (selected || wallpaper) {
                Box(
                    Modifier
                        .align(Alignment.Center)
                        .size(28.dp)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.surface),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        if (selected) rememberVectorPainter(Icons.Filled.Check) else icon(R.drawable.ic_image),
                        null,
                        Modifier.size(18.dp),
                        tint = MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
        }
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 6.dp, start = 2.dp, end = 2.dp),
        )
    }
}

@Composable
private fun IconOption(icon: AppIcon, label: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        modifier = modifier.selectable(selected = selected, role = Role.RadioButton, onClick = onClick),
        shape = MaterialTheme.shapes.large,
        color = if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer,
        border = if (selected) BorderStroke(2.dp, MaterialTheme.colorScheme.secondary) else null,
    ) {
        Column(Modifier.padding(horizontal = 4.dp, vertical = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            // Four icons in a row: 56 dp fits a 360 dp wide phone.
            AppIconImage(icon, 56.dp, CircleShape)
            // Two lines for every label ("Saturn with stars"), so the four cards are equally tall.
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                textAlign = TextAlign.Center,
                minLines = 2,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}
