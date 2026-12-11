package com.kbs.murkaengine.editor.settings

import android.app.LocaleManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.LocaleList
import androidx.annotation.RequiresApi
import androidx.annotation.StringRes
import androidx.appcompat.app.AppCompatDelegate
import androidx.core.os.LocaleListCompat
import com.kbs.murkaengine.editor.R
import java.util.Locale

/**
 * The languages of the editor and of the engine's messages (docs/m15.1.md §10). There is no
 * "system" choice (answer 94b); the first start takes the phone's language if it is one of
 * these, else English (user 2026-12-10).
 * Keep [code] in step with `res/xml/locales_config.xml` and the values-XX folders.
 */
enum class AppLanguage(
    /** BCP 47 language code; also what the engine's `set_lang` takes. */
    val code: String,
    /** The language's name in itself (never translated, so a lost user can find their language). */
    @StringRes val nativeName: Int,
) {
    English("en", R.string.language_en),
    Russian("ru", R.string.language_ru),
    Ukrainian("uk", R.string.language_uk),
    ;

    companion object {
        val Default = English

        /** The language of a BCP 47 tag such as `ru` or `uk-UA`; [Default] when it is none of ours. */
        fun fromTag(tag: String?): AppLanguage {
            val lang = tag?.substringBefore(',')?.trim()?.substringBefore('-')?.substringBefore('_')?.lowercase()
            return entries.firstOrNull { it.code == lang } ?: Default
        }
    }
}

/**
 * Applies and reads the app's language.
 *
 * - Android 13+: the framework's `LocaleManager` is the store. It works from the Application
 *   and without an activity; `AppCompatDelegate.get/setApplicationLocales` would silently do
 *   nothing before an AppCompatActivity has its delegate, and it follows a change made in the
 *   system's per-app language screen.
 * - Android 8-12: a small SharedPreferences mirror is the store, so [code] is right in every
 *   place (the Application, the engine bridge), and AppCompat applies it to the activities.
 *   [init] hands the mirror to AppCompat at start.
 */
object AppLocale {
    private const val PREFS = "language"
    private const val KEY = "code"

    @Volatile
    private var appContext: Context? = null

    private val framework: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun localeManager(context: Context): LocaleManager = context.getSystemService(LocaleManager::class.java)

    /**
     * Call once from `Application.onCreate`. On the very first start (no language stored yet)
     * it stores the phone's language when it is one of ours, else English (user 2026-12-10,
     * replacing 94b's "always English"); later starts keep the stored choice. There is still
     * no "System" choice in the settings.
     */
    fun init(context: Context) {
        val app = context.applicationContext
        appContext = app
        if (framework) {
            val manager = localeManager(app)
            if (manager.applicationLocales.isEmpty) manager.applicationLocales = LocaleList.forLanguageTags(systemLanguage().code)
        } else {
            val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val stored = prefs.getString(KEY, null)
            val code = stored ?: systemLanguage().code.also { prefs.edit().putString(KEY, it).apply() }
            // AppCompat keeps requested locales in memory: tell it before any activity starts.
            AppCompatDelegate.setApplicationLocales(LocaleListCompat.forLanguageTags(AppLanguage.fromTag(code).code))
        }
    }

    /** The phone's first language when it is one of ours, else [AppLanguage.Default]. */
    private fun systemLanguage(): AppLanguage =
        AppLanguage.fromTag(android.content.res.Resources.getSystem().configuration.locales[0]?.toLanguageTag())

    /** The language in force ([AppLanguage.Default] before [init]). */
    fun current(): AppLanguage {
        val app = appContext ?: return AppLanguage.Default
        return if (framework) {
            AppLanguage.fromTag(localeManager(app).applicationLocales.toLanguageTags())
        } else {
            AppLanguage.fromTag(app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null))
        }
    }

    /**
     * The language code (`en`, `ru`, `uk`) for the engine bridge, which passes it to the
     * engine's message catalogue over JNI (docs/m15.1.md §10.2) at start and on every change.
     * Valid anywhere after [init], also outside an activity.
     */
    val code: String get() = current().code

    /**
     * Switches the language. The activities are recreated (a locale configuration change on
     * Android 13+, AppCompat before), so every screen is redrawn at once in the new language.
     */
    fun set(language: AppLanguage) {
        val app = appContext ?: return
        if (current() == language) return
        if (framework) {
            localeManager(app).applicationLocales = LocaleList.forLanguageTags(language.code)
        } else {
            app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(KEY, language.code).apply()
            AppCompatDelegate.setApplicationLocales(LocaleListCompat.forLanguageTags(language.code))
        }
    }

    /**
     * [base] with the chosen language, for code that has no activity (the Application context
     * keeps the system's language before Android 13).
     */
    fun localized(base: Context): Context {
        val config = Configuration(base.resources.configuration)
        config.setLocale(Locale.forLanguageTag(current().code))
        return base.createConfigurationContext(config)
    }
}
