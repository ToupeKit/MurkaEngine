package com.kbs.murkaengine.editor.settings

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import com.kbs.murkaengine.editor.export.AbiChoice
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

/** Seed colors of the app settings (docs/editor-ui.md); the scheme is generated from them. */
enum class SeedColor(val argb: Long?) {
    /** Material You: the system's wallpaper-based scheme (Android 12+). */
    Wallpaper(null),
    Purple(0xFF7E5BB5),
    Blue(0xFF3F6FB5),
    Green(0xFF4A7D4C),
    Red(0xFFB3423C),
    Orange(0xFFC4702A),
    Yellow(0xFFB8960F),
    Gray(0xFF70757C),
}

enum class ThemeMode { System, Light, Dark, Black }

/**
 * Launcher icons, each an `activity-alias` in the manifest (only one is enabled). The order is
 * the order of the choices in the app settings; [SaturnStars] is the main icon.
 */
enum class AppIcon(val aliasClass: String) {
    SaturnStars("com.kbs.murkaengine.editor.LauncherSaturnStars"),
    Saturn("com.kbs.murkaengine.editor.LauncherSaturn"),
    Kitten("com.kbs.murkaengine.editor.LauncherKitten"),
    Volumetric("com.kbs.murkaengine.editor.LauncherVolumetric"),
}

data class AppSettings(
    val seed: SeedColor = defaultSeed(),
    val theme: ThemeMode = ThemeMode.System,
    val icon: AppIcon = AppIcon.SaturnStars,
    /** Scene editor (docs/scene-editor.md §6.5): the grid is shown. */
    val sceneGrid: Boolean = true,
    /** Scene editor: moving, resizing and rotating snap. */
    val sceneSnap: Boolean = true,
    /** Scene editor: grid size in game pixels (one of [GRID_SIZES]). */
    val sceneGridSize: Int = 32,
    /** Code editor: indent the next line after `if`, `func`, ... (off: Enter starts at column 0). */
    val autoIndent: Boolean = false,
    /** The language of the editor and of the engine's messages (see [AppLocale]). */
    val language: AppLanguage = AppLanguage.Default,
) {
    /** The language code for the engine bridge (same as [AppLocale.code]). */
    val languageCode: String get() = language.code

    companion object {
        val wallpaperColorsAvailable: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

        val GRID_SIZES = listOf(8, 16, 32, 64, 128)

        fun defaultSeed(): SeedColor = if (wallpaperColorsAvailable) SeedColor.Wallpaper else SeedColor.Purple
    }
}

/**
 * The current app settings for every screen. Screens must read them from here, never from a
 * parameter: Navigation 3 keeps each back-stack entry's content lambda from the time the
 * entry was created, so a parameter captured there stays stale (the M13.1 bug where the
 * selected color and theme did not follow the stored setting).
 */
val LocalAppSettings = staticCompositionLocalOf { AppSettings() }

private val Context.settingsStore by preferencesDataStore(name = "settings")

/** App settings, persisted with DataStore; every change applies at once (the UI observes [settings]). */
class SettingsRepository(private val context: Context) {
    private val seedKey = stringPreferencesKey("seedColor")
    private val themeKey = stringPreferencesKey("theme")
    private val iconKey = stringPreferencesKey("appIcon")
    private val gridKey = booleanPreferencesKey("sceneGrid")
    private val snapKey = booleanPreferencesKey("sceneSnap")
    private val gridSizeKey = intPreferencesKey("sceneGridSize")
    private val autoIndentKey = booleanPreferencesKey("autoIndent")

    val settings: Flow<AppSettings> = context.settingsStore.data.map { p ->
        val seed = SeedColor.entries.firstOrNull { it.name == p[seedKey] }
            ?.takeIf { it != SeedColor.Wallpaper || AppSettings.wallpaperColorsAvailable }
            ?: AppSettings.defaultSeed()
        AppSettings(
            seed = seed,
            theme = ThemeMode.entries.firstOrNull { it.name == p[themeKey] } ?: ThemeMode.System,
            icon = AppIcon.entries.firstOrNull { it.name == p[iconKey] } ?: AppIcon.SaturnStars,
            sceneGrid = p[gridKey] ?: true,
            sceneSnap = p[snapKey] ?: true,
            sceneGridSize = p[gridSizeKey]?.takeIf { it in AppSettings.GRID_SIZES } ?: 32,
            autoIndent = p[autoIndentKey] ?: false,
            // Not stored here: AppCompat keeps the application locales itself.
            language = AppLocale.current(),
        )
    }

    // ---- export (docs/export.md §11.2, §13.3) --------------------------------------------------

    private val exportAbiKey = stringPreferencesKey("exportAbi")

    private fun exportKeyKey(projectId: String) = stringPreferencesKey("exportKey:$projectId")

    /** The ABI choice of the last export (for every project); null before the first one. */
    val exportAbi: Flow<AbiChoice?> = context.settingsStore.data.map { AbiChoice.fromName(it[exportAbiKey]) }

    suspend fun setExportAbi(choice: AbiChoice) {
        context.settingsStore.edit { it[exportAbiKey] = choice.name }
    }

    /**
     * The key a project is signed with (a KeyRegistry id), or null for the default key. Kept
     * in the editor, not in the project: the project must not depend on one phone.
     */
    fun exportKey(projectId: String): Flow<String?> = context.settingsStore.data.map { it[exportKeyKey(projectId)] }

    suspend fun setExportKey(projectId: String, keyId: String?) {
        context.settingsStore.edit {
            if (keyId == null) it.remove(exportKeyKey(projectId)) else it[exportKeyKey(projectId)] = keyId
        }
    }

    suspend fun setSeed(seed: SeedColor) {
        context.settingsStore.edit { it[seedKey] = seed.name }
    }

    suspend fun setSceneGrid(show: Boolean) {
        context.settingsStore.edit { it[gridKey] = show }
    }

    suspend fun setSceneSnap(snap: Boolean) {
        context.settingsStore.edit { it[snapKey] = snap }
    }

    suspend fun setSceneGridSize(size: Int) {
        context.settingsStore.edit { it[gridSizeKey] = size }
    }

    suspend fun setAutoIndent(on: Boolean) {
        context.settingsStore.edit { it[autoIndentKey] = on }
    }

    /** Switches the language; AppCompat recreates the activities, so call it on the main thread. */
    fun setLanguage(language: AppLanguage) = AppLocale.set(language)

    suspend fun setTheme(theme: ThemeMode) {
        context.settingsStore.edit { it[themeKey] = theme.name }
    }

    /**
     * Switches the launcher icon: the new alias is enabled before the old ones are disabled,
     * so the app always has a launcher entry. The launcher may refresh and drop home-screen
     * shortcuts (the UI warns first).
     */
    suspend fun setIcon(icon: AppIcon) {
        applyIcon(icon)
        context.settingsStore.edit { it[iconKey] = icon.name }
    }

    /**
     * At start: makes the launcher aliases match the stored choice. Needed after an update that
     * adds an icon: a new alias is enabled by its manifest default, next to the one the user
     * chose earlier, and the launcher would show two entries. Changes nothing when they match.
     */
    suspend fun syncIcon() {
        val stored = context.settingsStore.data.first()[iconKey] ?: return
        val icon = AppIcon.entries.firstOrNull { it.name == stored } ?: return
        applyIcon(icon)
    }

    /** The chosen alias is enabled before the others are disabled; unchanged ones are left alone. */
    private fun applyIcon(icon: AppIcon) {
        val pm = context.packageManager
        fun set(alias: AppIcon, enabled: Boolean) {
            val component = ComponentName(context.packageName, alias.aliasClass)
            val state = if (enabled) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED
            if (pm.getComponentEnabledSetting(component) == state) return
            pm.setComponentEnabledSetting(component, state, PackageManager.DONT_KILL_APP)
        }
        set(icon, true)
        AppIcon.entries.filter { it != icon }.forEach { set(it, false) }
    }
}
