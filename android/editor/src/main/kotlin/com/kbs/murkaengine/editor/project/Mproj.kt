package com.kbs.murkaengine.editor.project

/**
 * `project.mproj` (docs/mscn.md §8.1) as text that the editor edits in place: changing one
 * setting rewrites only that `key = value` entry, so unknown keys, comments and the order of
 * the file stay exactly as they were (the engine writes unknown keys back too).
 */
class MprojDocument private constructor(text: String) {
    class Entry(val key: String, val value: DataValue, val start: Int, val end: Int)

    var text: String = text
        private set

    var entries: List<Entry> = parseEntries(text)
        private set

    operator fun get(key: String): DataValue? = entries.firstOrNull { it.key == key }?.value

    fun string(key: String): String? = (get(key) as? DataValue.Str)?.value

    fun int(key: String): Long? = (get(key) as? DataValue.Int)?.value

    fun map(key: String): DataValue.MapValue? = get(key) as? DataValue.MapValue

    /** Replaces the entry of [key] (its first occurrence) or appends a new line. */
    operator fun set(key: String, value: DataValue) {
        require(isPlainName(key)) { "not a setting name: $key" }
        val line = assignment(key, value)
        val entry = entries.firstOrNull { it.key == key }
        text = if (entry != null) {
            text.substring(0, entry.start) + line + text.substring(entry.end)
        } else {
            val base = if (text.endsWith("\n")) text else "$text\n"
            "$base$line\n"
        }
        entries = parseEntries(text)
    }

    /** Removes the entry of [key] with its line break. */
    fun remove(key: String) {
        val entry = entries.firstOrNull { it.key == key } ?: return
        var end = entry.end
        while (end < text.length && (text[end] == ' ' || text[end] == '\t' || text[end] == '\r')) end++
        if (end < text.length && text[end] == '\n') end++
        var start = entry.start
        while (start > 0 && (text[start - 1] == ' ' || text[start - 1] == '\t')) start--
        text = text.substring(0, start) + text.substring(end)
        entries = parseEntries(text)
    }

    // ---- typed settings that the editor shows ------------------------------------------

    val name: String? get() = string("name")
    val packageName: String? get() = string("package")
    val version: String? get() = string("version")
    val versionCode: Long? get() = int("versionCode")
    val scriptExtension: String? get() = string("scriptExtension")

    val orientation: Orientation
        get() = when ((map("display")?.get("orientation") as? DataValue.Str)?.value) {
            "landscape" -> Orientation.Landscape
            "auto" -> Orientation.Auto
            else -> Orientation.Portrait // the engine's default
        }

    /** `game.fpsLimit`; 60 when missing (the engine's default), 0 = unlimited. */
    val fpsLimit: Int
        get() = ((map("game")?.get("fpsLimit") as? DataValue.Int)?.value ?: DEFAULT_FPS.toLong())
            .coerceIn(0, 1000).toInt()

    /** The project-relative path of the game icon, if one is set. */
    val icon: String? get() = (get("icon") as? DataValue.Res)?.path

    /** `rendering.clearColor` as `#rrggbb`; the engine's default when missing or not a hex string. */
    val clearColor: String
        get() {
            val v = (map("rendering")?.get("clearColor") as? DataValue.Str)?.value
            return if (v != null && HEX_COLOR.matches(v)) v.lowercase() else DEFAULT_CLEAR_COLOR
        }

    /** Writes `rendering.clearColor`, keeping the other `rendering` keys. */
    fun setClearColor(hex: String) {
        require(HEX_COLOR.matches(hex)) { "not a #rrggbb color: $hex" }
        val rendering = map("rendering") ?: DataValue.MapValue(emptyList())
        set("rendering", rendering.with("clearColor", DataValue.Str(hex.lowercase())))
    }

    /** Back to the default: removes the key (and an emptied `rendering` map), as if never set. */
    fun resetClearColor() {
        val rendering = map("rendering") ?: return
        val rest = rendering.entries.filter { it.first != "clearColor" }
        if (rest.isEmpty()) remove("rendering") else set("rendering", DataValue.MapValue(rest))
    }

    fun setFpsLimit(fps: Int) {
        val game = map("game") ?: DataValue.MapValue(emptyList())
        set("game", game.with("fpsLimit", DataValue.Int(fps.toLong())))
    }

    /**
     * Sets the orientation; a design size that does not match it (wider than tall for
     * portrait) is turned around, so the game keeps its size. Auto games store portrait
     * numbers (the engine turns the design size with the phone, docs/m15.1.md §7).
     */
    fun setOrientation(orientation: Orientation) {
        var display = map("display") ?: displayFor(orientation)
        val w = (display["width"] as? DataValue.Int)?.value
        val h = (display["height"] as? DataValue.Int)?.value
        if (w != null && h != null && (w > h) != (orientation == Orientation.Landscape) && w != h) {
            display = display.with("width", DataValue.Int(h)).with("height", DataValue.Int(w))
        }
        set("display", display.with("orientation", DataValue.Str(orientation.id)))
    }

    companion object {
        const val FILE_NAME = "project.mproj"
        const val DEFAULT_FPS = 60

        /** Engine default of `rendering.clearColor` (docs/mscn.md §8.1). */
        const val DEFAULT_CLEAR_COLOR = "#1d1d26"
        private val HEX_COLOR = Regex("#[0-9a-fA-F]{6}")

        fun parse(text: String): MprojDocument = MprojDocument(text)

        private fun parseEntries(text: String): List<Entry> {
            val tokens = tokenize(text)
            val r = ValueReader(tokens)
            fun skipNewlines() {
                while (r.peek.kind == Tok.NEWLINE) r.next()
            }
            skipNewlines()
            val header = r.next()
            if (header.kind != Tok.NAME || header.text != "mproj") {
                r.fail("a project file starts with 'mproj 1'", header)
            }
            val version = r.next()
            if (version.kind != Tok.INT || version.intValue != 1L) {
                r.fail("unsupported project file version (this editor reads 'mproj 1')", version)
            }
            val out = ArrayList<Entry>()
            while (true) {
                skipNewlines()
                val key = r.next()
                if (key.kind == Tok.EOF) break
                if (key.kind != Tok.NAME) r.fail("expected a setting name", key)
                r.expectPunct("=")
                val value = r.value()
                val end = tokens[r.pos - 1].end
                if (r.peek.kind != Tok.NEWLINE && r.peek.kind != Tok.EOF) {
                    r.fail("expected the end of the line after '${key.text} = ...'")
                }
                out.add(Entry(key.text, value, key.start, end))
            }
            return out
        }

        /** `display` defaults of a new project (docs/mscn.md §8.1, decision D16). */
        fun displayFor(orientation: Orientation): DataValue.MapValue {
            val (w, h) = if (orientation == Orientation.Landscape) 1280L to 720L else 720L to 1280L
            return DataValue.MapValue(
                listOf(
                    "width" to DataValue.Int(w),
                    "height" to DataValue.Int(h),
                    "stretch" to DataValue.Str("expand"),
                    "orientation" to DataValue.Str(orientation.id),
                ),
            )
        }

        /** The manifest that the new-project dialog writes (same layout as the examples). */
        fun newProject(settings: NewProjectSettings): String = buildString {
            val ext = settings.extension.suffix
            append("mproj 1\n\n")
            append(assignment("name", DataValue.Str(settings.name))).append('\n')
            append(assignment("package", DataValue.Str(settings.packageName))).append('\n')
            append(assignment("version", DataValue.Str("1.0.0"))).append('\n')
            append(assignment("versionCode", DataValue.Int(1))).append('\n')
            append(assignment("engineVersion", DataValue.Str(ENGINE_VERSION))).append('\n')
            append(assignment("mainScene", DataValue.Str("Main"))).append('\n')
            val scenes = DataValue.MapValue(
                listOf("Main" to DataValue.MapValue(listOf("script" to DataValue.Res("main$ext")))),
            )
            append(assignment("scenes", scenes)).append('\n')
            append(assignment("scriptExtension", DataValue.Str(ext))).append('\n')
            append(assignment("display", displayFor(settings.orientation))).append('\n')
            val game = DataValue.MapValue(listOf("fpsLimit" to DataValue.Int(settings.fpsLimit.toLong())))
            append(assignment("game", game)).append('\n')
        }

        /** Engine version written into new manifests (`engineVersion`). */
        const val ENGINE_VERSION = "0.1.0"

        /** The first script of a new project: shows a text so the first run shows something. */
        fun starterScript(): String =
            """
            |# The main scene. Code at the top level runs once when the scene starts;
            |# a `func update(dt)` here would run every frame.
            |
            |create.Text("Title", 0, 0, 1.5, "#ffffff", "Hello, MurkaEngine!")
            |
            """.trimMargin()
    }
}

/** `display.orientation`; [Auto] games turn with the phone (docs/m15.1.md §7). */
enum class Orientation(val id: String) { Landscape("landscape"), Portrait("portrait"), Auto("auto") }

enum class ScriptExtension(val suffix: String) { Murka(".murka"), Mpl(".mpl") }

data class NewProjectSettings(
    val name: String,
    val packageName: String,
    val orientation: Orientation,
    val fpsLimit: Int,
    val extension: ScriptExtension,
)
