package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.objects
import com.kbs.murkaengine.editor.util.str
import com.kbs.murkaengine.editor.util.strings

/** The kinds of shown objects (docs/scene-editor.md §2.1). */
enum class ObjKind {
    Square, Circle, Text, Picture, Scroll, Joystick, Class;

    companion object {
        fun parse(s: String): ObjKind = entries.firstOrNull { it.name == s } ?: Square
    }
}

/** A color of the scene code: channels 0–255, alpha 0–100 (engine-api §4). */
data class SceneColor(val r: Double, val g: Double, val b: Double, val a: Double = 100.0) {
    val hex: String
        get() = "#%02x%02x%02x".format(channel(r), channel(g), channel(b))

    companion object {
        fun channel(v: Double): Int = v.coerceIn(0.0, 255.0).let { Math.round(it).toInt() }

        val White = SceneColor(255.0, 255.0, 255.0)

        /** `#rgb`, `#rrggbb` (with or without `#`); null when it is not a color. */
        fun parseHex(text: String): SceneColor? {
            val t = text.trim().removePrefix("#")
            val full = when (t.length) {
                3 -> t.map { "$it$it" }.joinToString("")
                6 -> t
                else -> return null
            }
            val v = full.toLongOrNull(16) ?: return null
            return SceneColor(((v shr 16) and 0xff).toDouble(), ((v shr 8) and 0xff).toDouble(), (v and 0xff).toDouble())
        }
    }
}

/** Why a value cannot be edited here: `code`, `group` (a later member of a group) or `name`. */
data class LockInfo(val line: Int, val reason: String)

/** One object the scene editor shows (scene document JSON, §5.4). */
data class SceneObject(
    val index: Int,
    val kind: ObjKind,
    val className: String?,
    val base: String,
    val name: String,
    /** The name is an identifier (it can have property lines). */
    val ident: Boolean,
    val line: Int,
    val firstLine: Int,
    val lastLine: Int,
    val box: Box,
    val fixed: Boolean,
    val fixedLocked: Boolean,
    /** How many shown objects have this name. */
    val group: Int,
    val groupFirst: Boolean,
    val props: Map<String, Any?>,
    val locked: Map<String, LockInfo>,
    val warnings: List<String>,
    /** The collision outline of a physics object (docs/collision-editor.md §6), or null. */
    val outline: CollisionOutline? = null,
    /** A scroll's members (object indexes, docs/m15.1.md §11). */
    val members: List<Int> = emptyList(),
    /** The scroll this object is a member of (drawn clipped inside it), or null. */
    val memberOf: Int? = null,
) {
    fun isLocked(key: String) = key in locked
    fun num(key: String): Double? = (props[key] as? Number)?.toDouble()
    fun text(key: String): String? = props[key] as? String
    fun bool(key: String): Boolean? = props[key] as? Boolean

    fun color(key: String = "color"): SceneColor? {
        @Suppress("UNCHECKED_CAST")
        val m = props[key] as? Map<String, Any?> ?: return null
        fun c(k: String) = (m[k] as? Number)?.toDouble() ?: 0.0
        return SceneColor(c("r"), c("g"), c("b"), (m["a"] as? Number)?.toDouble() ?: 100.0)
    }

    /**
     * The panel shows "transparent" instead of a hex for this color: a Scroll without a `color`
     * line has no background (murka-core `node.rs`: its default color has alpha 0), and any
     * color with alpha 0 is not drawn.
     */
    fun colorIsTransparent(key: String = "color"): Boolean {
        val c = color(key)
        return if (c == null) key == "color" && isScroll else c.a <= 0.0
    }

    /** A later member of a group: its line values are locked (§2.4). */
    val laterMember: Boolean get() = group > 1 && !groupFirst

    /** A `Scroll` (also a class object that extends it). */
    val isScroll: Boolean get() = kind == ObjKind.Scroll || base == "Scroll"

    /** A `Joystick` (also a class object that extends it). */
    val isJoystick: Boolean get() = kind == ObjKind.Joystick || base == "Joystick"

    /**
     * Why this object cannot be inside a scroll (docs/m15.1.md §6), or null when it can:
     * `scroll` (scrolls do not nest), `joystick` (it keeps its finger) or `body` (a physics
     * body would fight the scroll).
     */
    val memberProblem: String?
        get() = when {
            isScroll -> "scroll"
            isJoystick -> "joystick"
            text("type") in BODY_TYPES -> "body"
            else -> null
        }

    val canMove: Boolean get() = !isLocked("x") && !isLocked("y")

    /** The keys of the drawn size (resize handles). */
    val sizeKeys: List<String>
        get() = when (kind) {
            ObjKind.Circle -> listOf("radius")
            ObjKind.Text -> listOf("scale")
            ObjKind.Class -> if (base == "Text") listOf("scale") else listOf("width", "height")
            else -> listOf("width", "height")
        }

    val canResize: Boolean get() = sizeKeys.none { isLocked(it) }

    /** Scroll and joystick areas are always upright (the engine ignores their rotation). */
    val canRotate: Boolean get() = !isLocked("rotation") && !isScroll && !isJoystick

    /** A joystick's radius handle (docs/m15.1.md §11). */
    val canChangeRadius: Boolean get() = isJoystick && !isLocked("radius")

    /** For lists and labels: the class name of class objects, else the kind. */
    val kindLabel: String get() = className ?: kind.name

    companion object {
        val BODY_TYPES = setOf("dynamic", "static", "kinematic")
    }
}

/**
 * What a physics object's body is made of, in its own frame (game pixels, y up, centered on
 * the object, before its rotation): convex [pieces], [circles] (x, y, r) and [capsules]
 * (ax, ay, bx, by, r). [kind]: `file`, `outline`, `box` or `circle`.
 */
data class CollisionOutline(
    val kind: String,
    val pieces: List<List<Pt>>,
    val circles: List<DoubleArray>,
    val capsules: List<DoubleArray>,
) {
    companion object {
        private fun nums(v: Any?): DoubleArray? =
            (v as? List<*>)?.map { (it as? Number)?.toDouble() ?: return null }?.toDoubleArray()

        fun parse(v: Any?): CollisionOutline? {
            @Suppress("UNCHECKED_CAST")
            val m = v as? Map<String, Any?> ?: return null
            val pieces = (m["pieces"] as? List<*>).orEmpty().map { piece ->
                (piece as? List<*>).orEmpty().mapNotNull { p -> nums(p)?.takeIf { it.size == 2 }?.let { Pt(it[0], it[1]) } }
            }
            return CollisionOutline(
                kind = m["kind"] as? String ?: "",
                pieces = pieces.filter { it.size >= 3 },
                circles = (m["circles"] as? List<*>).orEmpty().mapNotNull { nums(it)?.takeIf { a -> a.size == 3 } },
                capsules = (m["capsules"] as? List<*>).orEmpty().mapNotNull { nums(it)?.takeIf { a -> a.size == 5 } },
            )
        }
    }
}

/** A drawn box: center, size in game pixels (y up), rotation in degrees clockwise. */
data class Box(val x: Double, val y: Double, val w: Double, val h: Double, val rotation: Double = 0.0, val circle: Boolean = false)

data class CameraInfo(val present: Boolean, val locked: Boolean, val x: Double, val y: Double, val zoom: Double, val line: Int?)

data class HiddenObject(val line: Int, val reason: String, val name: String?)

data class MscnObject(val name: String, val x: Double, val y: Double)

data class ClassInfo(val name: String, val base: String, val file: String, val initParams: List<String>)

data class SceneError(val file: String, val line: Int, val col: Int, val message: String, val hints: List<String>)

enum class SceneStatus { Ok, ParseError, NoScript, Unreadable, Failed }

/** The scene document of one scene (docs/scene-editor.md §5.4). */
data class SceneDoc(
    val status: SceneStatus,
    val error: SceneError?,
    val scene: String,
    val script: String?,
    val designW: Int,
    val designH: Int,
    val camera: CameraInfo,
    val objects: List<SceneObject>,
    val hidden: List<HiddenObject>,
    val mscn: List<MscnObject>,
    val classes: List<ClassInfo>,
    val pictures: List<String>,
    /** The project's `.mcol` files (the Collision field, docs/collision-editor.md §6). */
    val collisions: List<String> = emptyList(),
    /** `display.orientation`: `portrait`, `landscape` or `auto`. */
    val orientation: String = "landscape",
) {
    /** An auto-orientation game: the editor offers a portrait/landscape frame (docs/m15.1.md §7). */
    val autoOrientation: Boolean get() = orientation == "auto"

    /** The frame is wider than tall. */
    val landscape: Boolean get() = designW > designH

    /**
     * This document with the design size turned for an auto-orientation game, as the game
     * turns it with the phone (the shorter side across in portrait). Other games never turn.
     */
    fun turned(landscape: Boolean): SceneDoc {
        if (!autoOrientation) return this
        val long = maxOf(designW, designH)
        val short = minOf(designW, designH)
        return if (landscape) copy(designW = long, designH = short) else copy(designW = short, designH = long)
    }

    /** Shown objects by index. */
    fun obj(index: Int): SceneObject? = objects.firstOrNull { it.index == index }

    /** The scroll [o] is a member of. */
    fun scrollOf(o: SceneObject): SceneObject? = o.memberOf?.let(::obj)

    /** The camera frame: the design size divided by the zoom, centered on the camera. */
    val frame: Box
        get() {
            val z = if (camera.zoom > 0) camera.zoom else 1.0
            return Box(camera.x, camera.y, designW / z, designH / z)
        }

    companion object {
        fun failed(message: String) = SceneDoc(
            SceneStatus.Failed, SceneError("", 0, 0, message, emptyList()), "", null, 1280, 720,
            CameraInfo(false, false, 0.0, 0.0, 1.0, null), emptyList(), emptyList(), emptyList(), emptyList(), emptyList(),
        )

        private fun d(m: Map<String, Any?>, k: String, def: Double = 0.0) = (m[k] as? Number)?.toDouble() ?: def
        private fun i(m: Map<String, Any?>, k: String) = (m[k] as? Number)?.toInt() ?: 0
        private fun b(m: Map<String, Any?>, k: String) = m[k] as? Boolean ?: false

        @Suppress("UNCHECKED_CAST")
        private fun obj(m: Map<String, Any?>, k: String): Map<String, Any?> = m[k] as? Map<String, Any?> ?: emptyMap()

        /** Reads the JSON of `previewLoad` (or a `{"ok":false}` error). */
        fun parse(json: String): SceneDoc {
            @Suppress("UNCHECKED_CAST")
            val m = try {
                MiniJson.parse(json) as? Map<String, Any?>
            } catch (e: MiniJson.ParseException) {
                null
            } ?: return failed(AppStrings.get(R.string.engine_answer_unreadable))
            if (m["ok"] == false) return failed(m.str("message"))
            val status = when (m.str("status")) {
                "ok" -> SceneStatus.Ok
                "parseError" -> SceneStatus.ParseError
                "noScript" -> SceneStatus.NoScript
                "unreadable" -> SceneStatus.Unreadable
                else -> SceneStatus.Failed
            }
            val error = obj(m, "error").takeIf { m["error"] is Map<*, *> }?.let {
                SceneError(it.str("file"), i(it, "line"), i(it, "col"), it.str("message"), it.strings("hints"))
            }
            val design = obj(m, "design")
            val cam = obj(m, "camera")
            val camera = CameraInfo(
                b(cam, "present"), b(cam, "locked"), d(cam, "x"), d(cam, "y"), d(cam, "zoom", 1.0),
                (cam["line"] as? Number)?.toInt(),
            )
            val objects = m.objects("objects").map { o ->
                val locked = obj(o, "locked").mapNotNull { (k, v) ->
                    @Suppress("UNCHECKED_CAST")
                    (v as? Map<String, Any?>)?.let { k to LockInfo(i(it, "line"), it.str("reason")) }
                }.toMap()
                SceneObject(
                    index = i(o, "i"),
                    kind = ObjKind.parse(o.str("kind")),
                    className = o["class"] as? String,
                    base = o.str("base"),
                    name = o.str("name"),
                    ident = o["ident"] as? Boolean ?: true,
                    line = i(o, "line"),
                    firstLine = i(o, "firstLine"),
                    lastLine = i(o, "lastLine"),
                    box = Box(d(o, "x"), d(o, "y"), d(o, "w"), d(o, "h"), d(o, "rotation"), b(o, "circle")),
                    fixed = b(o, "fixed"),
                    fixedLocked = b(o, "fixedLocked"),
                    group = i(o, "group").coerceAtLeast(1),
                    groupFirst = o["groupFirst"] as? Boolean ?: true,
                    props = obj(o, "props"),
                    locked = locked,
                    warnings = o.strings("warnings"),
                    outline = CollisionOutline.parse(o["collision"]),
                    members = (o["members"] as? List<*>).orEmpty().mapNotNull { (it as? Number)?.toInt() },
                    memberOf = (o["memberOf"] as? Number)?.toInt(),
                )
            }
            return SceneDoc(
                status = status,
                error = error,
                scene = m.str("scene"),
                script = m["script"] as? String,
                designW = i(design, "w").takeIf { it > 0 } ?: 1280,
                designH = i(design, "h").takeIf { it > 0 } ?: 720,
                camera = camera,
                objects = objects,
                hidden = m.objects("hidden").map { HiddenObject(i(it, "line"), it.str("reason"), it["name"] as? String) },
                mscn = m.objects("mscnObjects").map { MscnObject(it.str("name"), d(it, "x"), d(it, "y")) },
                classes = m.objects("classes").map { ClassInfo(it.str("name"), it.str("base"), it.str("file"), it.strings("initParams")) },
                pictures = m.strings("pictures"),
                collisions = m.strings("collisions"),
                orientation = design["orientation"] as? String ?: "landscape",
            )
        }
    }
}

/** A place in the project (rename lists, `sceneUses`). */
data class Place(val file: String, val line: Int, val text: String, val why: String?)

/** The answer of `sceneEdit`. */
sealed interface EditAnswer {
    data class Texts(val files: Map<String, String>, val focus: Int?, val note: String?) : EditAnswer
    data class RenameCheck(val changed: List<Place>, val unchanged: List<Place>) : EditAnswer
    data class Refused(val message: String, val hints: List<String>, val line: Int?) : EditAnswer

    companion object {
        private fun places(m: Map<String, Any?>, k: String) =
            m.objects(k).map { Place(it.str("file"), (it["line"] as? Number)?.toInt() ?: 0, it.str("text"), it["why"] as? String) }

        fun parse(json: String): EditAnswer {
            @Suppress("UNCHECKED_CAST")
            val m = try {
                MiniJson.parse(json) as? Map<String, Any?>
            } catch (e: MiniJson.ParseException) {
                null
            } ?: return Refused(AppStrings.get(R.string.engine_answer_unreadable), emptyList(), null)
            if (m["ok"] != true) {
                return Refused(m.str("message"), m.strings("hints"), (m["line"] as? Number)?.toInt())
            }
            if ("changed" in m) return RenameCheck(places(m, "changed"), places(m, "unchanged"))
            @Suppress("UNCHECKED_CAST")
            val files = (m["files"] as? Map<String, Any?>)?.mapNotNull { (k, v) -> (v as? String)?.let { k to it } }?.toMap().orEmpty()
            return Texts(files, (m["focus"] as? Number)?.toInt(), m["note"] as? String)
        }

        /** The answer of `sceneUses`: the places, or null for an error. */
        fun parseUses(json: String): List<Place>? {
            @Suppress("UNCHECKED_CAST")
            val m = try {
                MiniJson.parse(json) as? Map<String, Any?>
            } catch (e: MiniJson.ParseException) {
                null
            } ?: return null
            if (m["ok"] != true) return null
            return places(m, "uses")
        }
    }
}
