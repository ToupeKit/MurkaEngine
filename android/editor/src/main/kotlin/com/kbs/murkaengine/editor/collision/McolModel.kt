package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.quote
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.roundHalfAway
import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.objects
import com.kbs.murkaengine.editor.util.str
import com.kbs.murkaengine.editor.util.strings
import kotlin.math.abs

/** The four shape forms of a `.mcol` file (docs/collision-editor.md §2.3). */
enum class ShapeKind(val word: String) {
    Polygon("polygon"), Rect("rect"), Circle("circle"), Capsule("capsule");

    companion object {
        fun parse(word: String): ShapeKind? = entries.firstOrNull { it.word == word }
    }
}

/**
 * One shape in file units (picture pixels, (0, 0) = the picture's center, y up). A polygon
 * uses [points]; rectangles and capsules [x], [y], [w], [h], [rotation]; circles [x], [y],
 * [r]. [extra]: unknown keys of the shape as `key: value` text, written back unchanged.
 */
data class McolShape(
    val kind: ShapeKind,
    val points: List<Pt> = emptyList(),
    val x: Double = 0.0,
    val y: Double = 0.0,
    val w: Double = 0.0,
    val h: Double = 0.0,
    val r: Double = 0.0,
    val rotation: Double = 0.0,
    val extra: String = "",
) {
    /** Rectangles and capsules have a box with handles. */
    val boxed: Boolean get() = kind == ShapeKind.Rect || kind == ShapeKind.Capsule

    /** The shape moved by ([dx], [dy]). */
    fun moved(dx: Double, dy: Double): McolShape = when (kind) {
        ShapeKind.Polygon -> copy(points = points.map { Pt(it.x + dx, it.y + dy) })
        else -> copy(x = x + dx, y = y + dy)
    }
}

/**
 * The collision editor's model of one `.mcol` file (§5.5): immutable, so undo keeps
 * snapshots. [extra] holds the unknown top-level keys as written by Rust (`note = 1\n`).
 */
data class McolModel(
    val picture: String?,
    val width: Double,
    val height: Double,
    val shapes: List<McolShape>,
    val extra: String = "",
) {
    /**
     * The model as `.mcol` text. Rust turns it into the canonical text (`collisionWrite`),
     * so only the values matter here, not the layout.
     */
    fun toText(): String = buildString {
        append("mcol 1\n")
        picture?.let { append("picture = res(").append(quote(it)).append(")\n") }
        append("size = [").append(McolNumbers.format(width)).append(", ").append(McolNumbers.format(height)).append("]\n")
        if (extra.isNotBlank()) {
            append(extra.trimEnd('\n')).append('\n')
        }
        append("shapes = [\n")
        for (s in shapes) {
            append("    {").append(s.kind.word).append(": ")
            when (s.kind) {
                ShapeKind.Polygon -> append(s.points.joinToString(", ", "[", "]") { "[${McolNumbers.format(it.x)}, ${McolNumbers.format(it.y)}]" })
                ShapeKind.Circle -> append("[${McolNumbers.format(s.x)}, ${McolNumbers.format(s.y)}, ${McolNumbers.format(s.r)}]")
                ShapeKind.Rect, ShapeKind.Capsule ->
                    append("[${McolNumbers.format(s.x)}, ${McolNumbers.format(s.y)}, ${McolNumbers.format(s.w)}, ${McolNumbers.format(s.h)}]")
            }
            if (s.boxed && s.rotation != 0.0) append(", rotation: ").append(McolNumbers.format(s.rotation))
            if (s.extra.isNotBlank()) append(", ").append(s.extra.trim())
            append("},\n")
        }
        append("]\n")
    }
}

/** Numbers as the file writes them: whole numbers bare, others with at most 2 decimals. */
object McolNumbers {
    fun format(v: Double): String {
        val r = if (v.isFinite()) roundHalfAway(v * 100) / 100 else 0.0
        if (r == roundHalfAway(r) && abs(r) < 1e15) return (if (r == 0.0) 0L else r.toLong()).toString()
        return "%.2f".format(java.util.Locale.ROOT, r).trimEnd('0').trimEnd('.')
    }
}

/** A convex piece of the split (`pieces` of §7.1), in file units. */
data class McolPiece(
    val shape: Int,
    val polygon: List<Pt>? = null,
    /** x, y, r */
    val circle: DoubleArray? = null,
    /** a, b and the radius. */
    val capsule: Triple<Pt, Pt, Double>? = null,
)

/** A problem of a shape (`problems` of §7.1); [shape] -1: the file. */
data class McolProblem(
    val shape: Int,
    val point: Int?,
    val at: Pt?,
    val error: Boolean,
    val message: String,
    val hints: List<String>,
)

/** The split and the problems of a model. */
data class McolAnalysis(
    val pieces: List<McolPiece>,
    val pieceCount: Int,
    val problems: List<McolProblem>,
    val warnings: List<String>,
) {
    val errors: Int get() = problems.count { it.error }

    companion object {
        val Empty = McolAnalysis(emptyList(), 0, emptyList(), emptyList())
    }
}

/** The answer of `collisionRead` (§7.1). */
sealed interface McolRead {
    data class Ok(
        val model: McolModel,
        val pictureFound: Boolean,
        /** The picture's pixel size from its header, when it was found and readable. */
        val pictureSize: Pair<Int, Int>?,
        /** The text is what the editor would write (no reformatting on the first save). */
        val canonical: Boolean,
        val analysis: McolAnalysis,
    ) : McolRead

    data class ParseError(val line: Int, val col: Int, val message: String, val hints: List<String>) : McolRead
}

/** The answer of `collisionWrite`: the canonical text with its analysis, or why not. */
sealed interface McolWrite {
    data class Ok(val text: String, val analysis: McolAnalysis) : McolWrite
    data class Refused(val message: String, val hints: List<String>) : McolWrite
}

/** The answer of `collisionTrace`: the traced outlines (file units of the picture's size). */
data class McolTrace(
    val outlines: List<List<Pt>>,
    val points: Int,
    val pieceCount: Int,
    val width: Double,
    val height: Double,
)

/** Reads the JSON of the collision editor's native calls (§7.1). */
object McolJson {
    private fun d(v: Any?): Double = (v as? Number)?.toDouble() ?: 0.0

    private fun pt(v: Any?): Pt? = (v as? List<*>)?.takeIf { it.size == 2 }?.let { Pt(d(it[0]), d(it[1])) }

    private fun pts(v: Any?): List<Pt> = (v as? List<*>).orEmpty().mapNotNull(::pt)

    @Suppress("UNCHECKED_CAST")
    private fun map(json: String): Map<String, Any?>? = try {
        MiniJson.parse(json) as? Map<String, Any?>
    } catch (_: MiniJson.ParseException) {
        null
    }

    fun shape(m: Map<String, Any?>): McolShape? {
        val kind = ShapeKind.parse(m.str("kind")) ?: return null
        return McolShape(
            kind = kind,
            points = pts(m["points"]),
            x = d(m["x"]),
            y = d(m["y"]),
            w = d(m["w"]),
            h = d(m["h"]),
            r = d(m["r"]),
            rotation = d(m["rotation"]),
            extra = m.str("extra"),
        )
    }

    private fun analysis(m: Map<String, Any?>): McolAnalysis {
        val pieces = m.objects("pieces").map { p ->
            val circle = (p["circle"] as? List<*>)?.takeIf { it.size == 3 }?.map(::d)?.toDoubleArray()
            val capsule = (p["capsule"] as? List<*>)?.takeIf { it.size == 3 }?.let { c ->
                val a = pt(c[0])
                val b = pt(c[1])
                if (a != null && b != null) Triple(a, b, d(c[2])) else null
            }
            McolPiece((p["shape"] as? Number)?.toInt() ?: -1, p["polygon"]?.let(::pts), circle, capsule)
        }
        val problems = m.objects("problems").map { p ->
            McolProblem(
                shape = (p["shape"] as? Number)?.toInt() ?: -1,
                point = (p["point"] as? Number)?.toInt(),
                at = pt(p["at"]),
                error = p["error"] as? Boolean ?: true,
                message = p.str("message"),
                hints = p.strings("hints"),
            )
        }
        return McolAnalysis(pieces, (m["pieceCount"] as? Number)?.toInt() ?: pieces.size, problems, m.strings("warnings"))
    }

    /** `collisionRead`; a broken answer is a parse error at line 0 with the reason. */
    fun read(json: String): McolRead {
        val m = map(json) ?: return McolRead.ParseError(0, 0, AppStrings.get(R.string.engine_answer_unreadable), emptyList())
        if (m["ok"] == false) return McolRead.ParseError(0, 0, m.str("message"), m.strings("hints"))
        if (m.str("status") != "ok") {
            @Suppress("UNCHECKED_CAST")
            val e = m["error"] as? Map<String, Any?> ?: emptyMap()
            return McolRead.ParseError((e["line"] as? Number)?.toInt() ?: 0, (e["col"] as? Number)?.toInt() ?: 0, e.str("message"), e.strings("hints"))
        }
        val size = pt(m["size"]) ?: Pt(1.0, 1.0)
        val ps = (m["pictureSize"] as? List<*>)?.takeIf { it.size == 2 }?.let { (it[0] as? Number)?.toInt() to (it[1] as? Number)?.toInt() }
        val model = McolModel(
            picture = m["picture"] as? String,
            width = size.x,
            height = size.y,
            shapes = m.objects("shapes").mapNotNull(::shape),
            extra = m.str("extra"),
        )
        return McolRead.Ok(
            model = model,
            pictureFound = m["pictureFound"] as? Boolean ?: false,
            pictureSize = ps?.let { (w, h) -> if (w != null && h != null) w to h else null },
            canonical = m["canonical"] as? Boolean ?: true,
            analysis = analysis(m),
        )
    }

    /** `collisionWrite` / `collisionAnalyze`. */
    fun write(json: String): McolWrite {
        val m = map(json) ?: return McolWrite.Refused(AppStrings.get(R.string.engine_answer_unreadable), emptyList())
        if (m["ok"] != true) return McolWrite.Refused(m.str("message"), m.strings("hints"))
        return McolWrite.Ok(m.str("text"), analysis(m))
    }

    /** `collisionTrace`; null for an unreadable answer. */
    fun trace(json: String): McolTrace? {
        val m = map(json) ?: return null
        if (m["ok"] == false) return null
        val size = pt(m["size"]) ?: return null
        return McolTrace(
            outlines = (m["outlines"] as? List<*>).orEmpty().map(::pts).filter { it.size >= 3 },
            points = (m["points"] as? Number)?.toInt() ?: 0,
            pieceCount = (m["pieceCount"] as? Number)?.toInt() ?: 0,
            width = size.x,
            height = size.y,
        )
    }
}
