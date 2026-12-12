package com.kbs.murkaengine.editor.i18n

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

/**
 * The strings of one `strings.xml`, for the translation checks (docs/m15.1.md §10.2:
 * "a unit test comparing strings.xml names and format args across values, values-ru,
 * values-uk, with the same letter checks").
 */
class StringResources(
    /** name -> text, for `<string>`. */
    val strings: Map<String, String>,
    /** name -> (quantity -> text), for `<plurals>`. */
    val plurals: Map<String, Map<String, String>>,
    /** Names marked `translatable="false"` (strings and plurals). */
    val untranslatable: Set<String>,
) {
    /** Every key, strings and plurals alike (they share one namespace in Android's R). */
    val keys: Set<String> get() = strings.keys + plurals.keys

    /** The keys a translation has to provide. */
    val translatableKeys: Set<String> get() = keys - untranslatable

    /** All texts with a label for messages, for the letter checks. */
    fun allTexts(): List<Pair<String, String>> =
        strings.map { it.key to it.value } + plurals.flatMap { (k, items) -> items.map { "$k[${it.key}]" to it.value } }

    companion object {
        fun parse(file: File): StringResources = parse(file.readText(Charsets.UTF_8))

        fun parse(xml: String): StringResources {
            val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder()
                .parse(xml.byteInputStream(Charsets.UTF_8))
            val strings = LinkedHashMap<String, String>()
            val plurals = LinkedHashMap<String, Map<String, String>>()
            val untranslatable = LinkedHashSet<String>()
            val nodes = doc.documentElement.childNodes
            for (i in 0 until nodes.length) {
                val e = nodes.item(i) as? Element ?: continue
                val name = e.getAttribute("name")
                if (name.isEmpty()) continue
                if (e.getAttribute("translatable") == "false") untranslatable += name
                when (e.tagName) {
                    "string" -> strings[name] = e.textContent
                    "plurals" -> {
                        val items = LinkedHashMap<String, String>()
                        val kids = e.getElementsByTagName("item")
                        for (j in 0 until kids.length) {
                            val item = kids.item(j) as Element
                            items[item.getAttribute("quantity")] = item.textContent
                        }
                        plurals[name] = items
                    }
                }
            }
            return StringResources(strings, plurals, untranslatable)
        }
    }
}

/** Problems of a translation compared with the English source; empty when it is consistent. */
object StringParity {
    private val FORMAT = Regex("%(?:(\\d+)\\$)?[-#+ 0,(]*\\d*(?:\\.\\d+)?([a-zA-Z])")

    /** CLDR plural categories of integers: English; Russian and Ukrainian. */
    val QUANTITIES = mapOf(
        "en" to setOf("one", "other"),
        "ru" to setOf("one", "few", "many", "other"),
        "uk" to setOf("one", "few", "many", "other"),
    )

    /** Letters that betray a Russified Ukrainian text, and the other way round (§10.2). */
    private val NOT_UKRAINIAN = "ыэёъ"
    private val NOT_RUSSIAN = "іїєґІЇЄҐ"

    /**
     * The format placeholders of [text] as a sorted list such as `["1$d", "2$s"]`
     * (position + conversion). Unnumbered ones get their order number, `%%` is no placeholder.
     */
    fun placeholders(text: String): List<String> {
        var next = 1
        return FORMAT.findAll(text.replace("%%", "")).map { m ->
            val pos = m.groupValues[1].ifEmpty { (next++).toString() }
            pos + "$" + m.groupValues[2]
        }.toList().sorted()
    }

    /** All problems of [translation] (language [lang]) against [source] (English). */
    fun compare(lang: String, source: StringResources, translation: StringResources): List<String> {
        val problems = mutableListOf<String>()
        val expected = source.translatableKeys
        val actual = translation.keys

        (expected - actual).sorted().forEach { problems += "$lang: missing key $it" }
        (actual - expected).sorted().forEach {
            problems += if (it in source.untranslatable) "$lang: $it is translatable=false in English" else "$lang: extra key $it"
        }

        for (key in expected.intersect(actual).sorted()) {
            val srcPlural = source.plurals[key]
            val trPlural = translation.plurals[key]
            if ((srcPlural != null) != (trPlural != null)) {
                problems += "$lang: $key is ${if (srcPlural != null) "plurals" else "a string"} in English but not in $lang"
                continue
            }
            if (srcPlural != null && trPlural != null) {
                val want = QUANTITIES[lang]
                if (want != null && trPlural.keys != want) {
                    problems += "$lang: $key has plural forms ${trPlural.keys.sorted()}, needs ${want.sorted()}"
                }
                // Only the "other" form is guaranteed to carry the number: "one" may say "a day".
                val base = placeholders(srcPlural["other"] ?: "")
                for ((q, text) in trPlural) {
                    val got = placeholders(text)
                    val bad = if (q == "other") got != base else !base.containsAll(got)
                    if (bad) problems += "$lang: $key[$q] has placeholders $got, English has $base"
                }
            } else {
                val got = placeholders(translation.strings.getValue(key))
                val want = placeholders(source.strings.getValue(key))
                if (got != want) problems += "$lang: $key has placeholders $got, English has $want"
            }
        }

        val forbidden = when (lang) {
            "uk" -> NOT_UKRAINIAN
            "ru" -> NOT_RUSSIAN
            else -> ""
        }
        if (forbidden.isNotEmpty()) {
            for ((label, text) in translation.allTexts()) {
                val bad = text.filter { it in forbidden }.toSet()
                if (bad.isNotEmpty()) problems += "$lang: $label contains $bad (wrong alphabet for $lang)"
            }
        }
        return problems
    }
}
