package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.inline
import kotlin.math.round

/**
 * The scene editor's edit operations (docs/scene-editor.md §4.4), written in the data syntax
 * that `murka-core` reads. [inline] quotes keys that are not plain names (MurkaPL keywords
 * such as `class`), and escapes texts, so a name or a text can never break the operation.
 */
object SceneOps {
    fun num(v: Double): DataValue = if (v == round(v) && kotlin.math.abs(v) < 1e15) DataValue.Int(v.toLong()) else DataValue.Float(v)

    fun str(s: String): DataValue = DataValue.Str(s)

    fun color(c: SceneColor, withAlpha: Boolean = false): DataValue = DataValue.ListValue(
        listOfNotNull(
            DataValue.Int(SceneColor.channel(c.r).toLong()),
            DataValue.Int(SceneColor.channel(c.g).toLong()),
            DataValue.Int(SceneColor.channel(c.b).toLong()),
            if (withAlpha) num(c.a.coerceIn(0.0, 100.0)) else null,
        ),
    )

    private fun map(vararg entries: Pair<String, DataValue>) = DataValue.MapValue(entries.toList())

    private fun props(p: List<Pair<String, DataValue>>) = DataValue.MapValue(p)

    fun set(index: Int, name: String, values: List<Pair<String, DataValue>>): String =
        inline(map("op" to str("set"), "index" to DataValue.Int(index.toLong()), "name" to str(name), "props" to props(values)))

    /**
     * The values "+ Add" sends for a new object of [kind] at ([x], [y]): a joystick is
     * `fixed` (answer 98a, docs/m15.1.md §15: it stays on the screen when the camera moves;
     * the panel's switch turns it off). Sizes come from Rust's defaults.
     */
    fun addValues(kind: ObjKind, x: Double, y: Double, picture: String? = null): List<Pair<String, DataValue>> {
        val props = mutableListOf("x" to num(x), "y" to num(y))
        if (picture != null) props += "picture" to DataValue.Str(picture)
        if (kind == ObjKind.Joystick) props += "fixed" to DataValue.Bool(true)
        return props
    }

    /** A scroll's member names (`objects`): nil when empty, so the line goes away. */
    fun names(list: List<String>): DataValue = if (list.isEmpty()) DataValue.Nil else DataValue.ListValue(list.map(::str))

    fun add(kind: ObjKind, className: String?, name: String?, values: List<Pair<String, DataValue>>): String {
        val e = mutableListOf("op" to str("add"), "kind" to str(kind.name))
        if (className != null) e += "class" to str(className)
        if (name != null) e += "name" to str(name)
        e += "props" to props(values)
        return inline(DataValue.MapValue(e))
    }

    fun paste(o: CopiedObject, x: Double, y: Double): String {
        val obj = mutableListOf("kind" to str(o.kind.name))
        if (o.className != null) obj += "class" to str(o.className)
        obj += "name" to str(o.name)
        obj += "props" to props(o.props)
        if (o.locked.isNotEmpty()) obj += "locked" to DataValue.ListValue(o.locked.map(::str))
        return inline(map("op" to str("paste"), "object" to DataValue.MapValue(obj), "x" to num(x), "y" to num(y)))
    }

    fun delete(index: Int, name: String): String =
        inline(map("op" to str("delete"), "index" to DataValue.Int(index.toLong()), "name" to str(name)))

    fun order(index: Int, name: String, to: Int): String =
        inline(map("op" to str("order"), "index" to DataValue.Int(index.toLong()), "name" to str(name), "to" to DataValue.Int(to.toLong())))

    fun rename(index: Int, name: String, newName: String, group: Boolean, check: Boolean): String = inline(
        map(
            "op" to str("rename"), "index" to DataValue.Int(index.toLong()), "name" to str(name),
            "newName" to str(newName), "scope" to str(if (group) "group" else "object"), "check" to DataValue.Bool(check),
        ),
    )

    fun camera(values: List<Pair<String, DataValue>>): String = inline(map("op" to str("camera"), "props" to props(values)))

    fun cameraDelete(): String = inline(map("op" to str("cameraDelete")))
}

/** An object on the scene editor's clipboard (§4.4 `paste`): its literal values only. */
data class CopiedObject(
    val kind: ObjKind,
    val className: String?,
    val name: String,
    val props: List<Pair<String, DataValue>>,
    val locked: List<String>,
) {
    companion object {
        /** Keys a paste may carry (positions come from the paste place). */
        private val KEYS = listOf(
            "width", "height", "radius", "scale", "text", "color", "picture",
            "rotation", "alpha", "visible", "flipX", "type", "fixed", "collision", "sensor",
            // Scroll and Joystick (docs/m15.1.md §11).
            "objects", "direction", "deadzone", "momentum", "knob.color", "knob.picture", "knob.size",
        )

        fun of(o: SceneObject): CopiedObject {
            val values = ArrayList<Pair<String, DataValue>>()
            val locked = ArrayList<String>()
            for (k in KEYS) {
                if (o.isLocked(k)) {
                    // Values of other group members are the first member's: not copied.
                    if (o.locked[k]?.reason == "code") locked += k
                    continue
                }
                if (!o.props.containsKey(k)) continue
                val v: DataValue? = when (k) {
                    "color", "knob.color" -> o.color(k)?.let { SceneOps.color(it, withAlpha = it.a != 100.0) }
                    "objects" -> (o.props[k] as? List<*>)?.filterIsInstance<String>()?.let(SceneOps::names)
                    "knob.picture" -> (o.props[k] as? String)?.let(DataValue::Str)
                    "type" -> (o.props[k] as? String)?.let(DataValue::Str) ?: DataValue.Nil
                    "picture" -> (o.props[k] as? String)?.let(DataValue::Str)
                    // `body.shape = "collision"` without a file is not a choice of the panel.
                    "collision" -> (o.props[k] as? String)?.takeIf { it != "collision" }?.let(DataValue::Str)
                    else -> when (val p = o.props[k]) {
                        is Number -> SceneOps.num(p.toDouble())
                        is String -> DataValue.Str(p)
                        is Boolean -> DataValue.Bool(p)
                        else -> null
                    }
                }
                if (v != null) values += k to v
            }
            return CopiedObject(o.kind, o.className, o.name, values, locked)
        }
    }
}
