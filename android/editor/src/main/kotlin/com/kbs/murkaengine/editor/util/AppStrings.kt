package com.kbs.murkaengine.editor.util

import android.content.Context
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import com.kbs.murkaengine.editor.settings.AppLanguage
import com.kbs.murkaengine.editor.settings.AppLocale

/**
 * Strings for code that has no Compose scope or activity (parsers of the engine's answers,
 * view models), in the language chosen in App settings. The Application context itself keeps
 * the system's language before Android 13, hence [AppLocale.localized]. Screens use
 * `stringResource` instead.
 */
object AppStrings {
    @Volatile
    private var app: Context? = null

    fun init(context: Context) {
        app = context.applicationContext
    }

    // One configuration context per language: creating it on every call is wasteful.
    private var cached: Pair<AppLanguage, Context>? = null

    @Synchronized
    private fun localized(base: Context): Context {
        val language = AppLocale.current()
        cached?.takeIf { it.first == language }?.let { return it.second }
        return AppLocale.localized(base).also { cached = language to it }
    }

    /**
     * The string [id] in the app's language. Before [init] (plain JVM tests) there is no
     * resource table, so the numeric id is returned rather than failing.
     */
    fun get(@StringRes id: Int, vararg args: Any): String {
        val base = app ?: return "#$id"
        return localized(base).getString(id, *args)
    }

    fun plural(@PluralsRes id: Int, count: Int, vararg args: Any): String {
        val base = app ?: return "#$id"
        return localized(base).resources.getQuantityString(id, count, *args)
    }
}
