package com.kbs.murkaengine.editor.ui.format

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import com.kbs.murkaengine.editor.R
import java.text.DateFormat
import java.util.Date
import java.util.Locale

/**
 * "Just now", "5 min ago", ... in the app's UI language, not the system's: the system
 * formatter (`DateUtils`) would mix a Ukrainian "5 хвилин тому" into the English UI.
 * The counts are plurals; Android picks their forms by the app's language (per-app locales).
 */
sealed interface RelativeTime {
    data object JustNow : RelativeTime
    data class Minutes(val n: Long) : RelativeTime
    data class Hours(val n: Long) : RelativeTime
    data object Yesterday : RelativeTime
    data class Days(val n: Long) : RelativeTime
    /** A week or more ago (or in the future, after a clock change): shown as a date. */
    data class OnDate(val millis: Long) : RelativeTime

    companion object {
        private const val MINUTE = 60_000L
        private const val HOUR = 60 * MINUTE
        private const val DAY = 24 * HOUR

        fun of(then: Long, now: Long): RelativeTime {
            val ago = now - then
            return when {
                ago < -MINUTE -> OnDate(then)
                ago < MINUTE -> JustNow
                ago < HOUR -> Minutes(ago / MINUTE)
                ago < DAY -> Hours(ago / HOUR)
                ago < 2 * DAY -> Yesterday
                ago < 7 * DAY -> Days(ago / DAY)
                else -> OnDate(then)
            }
        }
    }
}

/** The locale of the UI strings (the app's language, not the system's), for dates. */
@Composable
fun uiLocale(): Locale = LocalConfiguration.current.locales[0]

@Composable
fun relativeTimeText(then: Long, now: Long = System.currentTimeMillis()): String =
    when (val t = RelativeTime.of(then, now)) {
        RelativeTime.JustNow -> stringResource(R.string.time_just_now)
        is RelativeTime.Minutes -> pluralStringResource(R.plurals.time_minutes_ago, t.n.toInt(), t.n)
        is RelativeTime.Hours -> pluralStringResource(R.plurals.time_hours_ago, t.n.toInt(), t.n)
        RelativeTime.Yesterday -> stringResource(R.string.time_yesterday)
        is RelativeTime.Days -> pluralStringResource(R.plurals.time_days_ago, t.n.toInt(), t.n)
        is RelativeTime.OnDate -> DateFormat.getDateInstance(DateFormat.MEDIUM, uiLocale()).format(Date(t.millis))
    }
