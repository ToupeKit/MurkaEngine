package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.scene.Box
import com.kbs.murkaengine.editor.scene.Handle
import com.kbs.murkaengine.editor.scene.Handles
import com.kbs.murkaengine.editor.scene.HitTest
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.roundHalfAway
import com.kbs.murkaengine.editor.scene.ResizeMode
import com.kbs.murkaengine.editor.scene.Rot
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.scene.Snap
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/**
 * Picture pixels (rows from the top, y down, as decoded) ↔ file units ((0, 0) = the
 * picture's center, y up), docs/collision-editor.md §4.3 step 4. Implemented once here.
 */
object McolCoords {
    fun toFile(px: Double, py: Double, width: Double, height: Double) = Pt(px - width / 2, height / 2 - py)

    fun toPicture(p: Pt, width: Double, height: Double) = Pt(p.x + width / 2, height / 2 - p.y)
}

/** Snapping of points and sizes (§2.4): to the grid, or to 0.5 picture pixels without it. */
object McolSnap {
    /** The smallest size and radius the editor writes. */
    const val MIN_SIZE = 0.5

    fun value(v: Double, grid: Double?): Double =
        if (grid != null && grid > 0) roundHalfAway(v / grid) * grid else roundHalfAway(v * 2) / 2

    fun point(p: Pt, grid: Double?) = Pt(value(p.x, grid), value(p.y, grid))

    fun size(v: Double, grid: Double?) = max(MIN_SIZE, value(v, grid))
}

/** The selection: a shape and maybe one of its polygon points. */
data class CollisionSelection(val shape: Int, val point: Int? = null)

/** What a finger went down on (§5.3). [grab]: from the finger to the handle's real place. */
sealed interface McolTarget {
    data class Point(val shape: Int, val point: Int) : McolTarget
    /** The "+" ghost in the middle of edge [edge] (from point [edge] to the next). */
    data class Ghost(val shape: Int, val edge: Int) : McolTarget
    data class BoxHandle(val shape: Int, val handle: Handle, val grab: Pt) : McolTarget
    data class Rotate(val shape: Int) : McolTarget
    data class Radius(val shape: Int, val grab: Pt) : McolTarget
    data class Inside(val shape: Int) : McolTarget
    data object Empty : McolTarget
}

/** Geometry of single shapes (file units). */
object McolShapes {
    /** The box of a rectangle or capsule; a circle as its square (`circle` set). */
    fun box(s: McolShape): Box = when (s.kind) {
        ShapeKind.Circle -> Box(s.x, s.y, 2 * s.r, 2 * s.r, 0.0, circle = true)
        else -> Box(s.x, s.y, s.w, s.h, s.rotation)
    }

    /** A capsule as [n] outline points: two half circles at the ends of its longer side. */
    fun capsulePoints(s: McolShape, n: Int = 16): List<Pt> {
        val horizontal = s.w >= s.h
        val radius = min(s.w, s.h) / 2
        val half = (max(s.w, s.h) - min(s.w, s.h)) / 2
        val perSide = max(2, n / 2)
        val out = ArrayList<Pt>(perSide * 2)
        for (side in 0..1) {
            val sign = if (side == 0) 1.0 else -1.0
            for (k in 0 until perSide) {
                // From -90° to +90° around the end (the right end first), counter-clockwise.
                val a = -PI / 2 + PI * k / (perSide - 1) + side * PI
                val local = Pt(sign * half + radius * cos(a), radius * sin(a))
                val turned = if (horizontal) local else Pt(-local.y, local.x)
                out += Pt(s.x, s.y) + Rot.toWorld(turned, s.rotation)
            }
        }
        return out
    }

    /** The outline drawn and hit-tested for a shape (circles: empty, they are round). */
    fun outline(s: McolShape): List<Pt> = when (s.kind) {
        ShapeKind.Polygon -> s.points
        ShapeKind.Rect -> Handles.corners.map { Handles.position(box(s), it) }
        ShapeKind.Capsule -> capsulePoints(s)
        ShapeKind.Circle -> emptyList()
    }

    /** Even-odd point in polygon. */
    fun inPolygon(points: List<Pt>, p: Pt): Boolean {
        var inside = false
        var j = points.size - 1
        for (i in points.indices) {
            val a = points[i]
            val b = points[j]
            if ((a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x) inside = !inside
            j = i
        }
        return inside
    }

    fun contains(s: McolShape, p: Pt): Boolean = when (s.kind) {
        ShapeKind.Polygon -> s.points.size >= 3 && inPolygon(s.points, p)
        ShapeKind.Rect -> HitTest.contains(box(s), p)
        ShapeKind.Circle -> hypot(p.x - s.x, p.y - s.y) <= s.r
        ShapeKind.Capsule -> inPolygon(capsulePoints(s, 32), p)
    }

    /** min x, min y, max x, max y (file units). */
    fun bounds(s: McolShape): DoubleArray {
        if (s.kind == ShapeKind.Circle) return doubleArrayOf(s.x - s.r, s.y - s.r, s.x + s.r, s.y + s.r)
        val o = outline(s).ifEmpty { listOf(Pt(s.x, s.y)) }
        return doubleArrayOf(o.minOf { it.x }, o.minOf { it.y }, o.maxOf { it.x }, o.maxOf { it.y })
    }

    /** The middle of every edge of a polygon (edge k joins point k and point k + 1). */
    fun ghosts(s: McolShape): List<Pt> {
        if (s.kind != ShapeKind.Polygon || s.points.size < 2) return emptyList()
        return s.points.indices.map { k ->
            val a = s.points[k]
            val b = s.points[(k + 1) % s.points.size]
            Pt((a.x + b.x) / 2, (a.y + b.y) / 2)
        }
    }
}

/** Edits of the model; every function returns a new model (undo keeps the old one). */
object McolEdit {
    private fun McolModel.with(i: Int, s: McolShape) = copy(shapes = shapes.toMutableList().also { it[i] = s })

    fun setShape(m: McolModel, i: Int, s: McolShape): McolModel = if (i in m.shapes.indices) m.with(i, s) else m

    fun movePoint(m: McolModel, shape: Int, point: Int, p: Pt): McolModel {
        val s = m.shapes.getOrNull(shape) ?: return m
        if (point !in s.points.indices) return m
        return m.with(shape, s.copy(points = s.points.toMutableList().also { it[point] = p }))
    }

    /** Inserts [p] after point [edge] (the ghost of that edge); the new point's index. */
    fun insertPoint(m: McolModel, shape: Int, edge: Int, p: Pt): Pair<McolModel, Int> {
        val s = m.shapes.getOrNull(shape) ?: return m to -1
        val at = (edge + 1).coerceIn(0, s.points.size)
        return m.with(shape, s.copy(points = s.points.toMutableList().also { it.add(at, p) })) to at
    }

    /** Deletes a polygon point; null when the polygon would have fewer than 3 points. */
    fun deletePoint(m: McolModel, shape: Int, point: Int): McolModel? {
        val s = m.shapes.getOrNull(shape) ?: return null
        if (s.points.size <= 3 || point !in s.points.indices) return null
        return m.with(shape, s.copy(points = s.points.toMutableList().also { it.removeAt(point) }))
    }

    fun moveShape(m: McolModel, shape: Int, dx: Double, dy: Double): McolModel {
        val s = m.shapes.getOrNull(shape) ?: return m
        return m.with(shape, s.moved(dx, dy))
    }

    fun delete(m: McolModel, shape: Int): McolModel =
        if (shape in m.shapes.indices) m.copy(shapes = m.shapes.toMutableList().also { it.removeAt(shape) }) else m

    /** A copy of [shape] moved by [offset] and put on top; its index is the last one. */
    fun duplicate(m: McolModel, shape: Int, offset: Double): McolModel {
        val s = m.shapes.getOrNull(shape) ?: return m
        return m.copy(shapes = m.shapes + s.moved(offset, -offset))
    }

    fun toFront(m: McolModel, shape: Int): McolModel {
        val s = m.shapes.getOrNull(shape) ?: return m
        return m.copy(shapes = m.shapes.filterIndexed { i, _ -> i != shape } + s)
    }

    fun toBack(m: McolModel, shape: Int): McolModel {
        val s = m.shapes.getOrNull(shape) ?: return m
        return m.copy(shapes = listOf(s) + m.shapes.filterIndexed { i, _ -> i != shape })
    }

    /** A rectangle or capsule as a polygon (capsules get 16 points), §5.2. */
    fun toPolygon(m: McolModel, shape: Int): McolModel {
        val s = m.shapes.getOrNull(shape)?.takeIf { it.boxed } ?: return m
        val points = McolShapes.outline(s).map { Pt(McolSnap.value(it.x, 0.01), McolSnap.value(it.y, 0.01)) }
        return m.with(shape, McolShape(ShapeKind.Polygon, points = points, extra = s.extra))
    }

    /**
     * A new rectangle, circle or capsule at [center] with a quarter of the picture's size
     * (snapped, §5.3). Polygons are drawn instead ([PolygonDraft]).
     */
    fun newShape(kind: ShapeKind, center: Pt, width: Double, height: Double, grid: Double?): McolShape {
        val w = McolSnap.size(width / 4, grid)
        val h = McolSnap.size(height / 4, grid)
        val c = McolSnap.point(center, grid)
        return when (kind) {
            ShapeKind.Circle -> McolShape(kind, x = c.x, y = c.y, r = McolSnap.size(min(w, h) / 2, grid))
            ShapeKind.Capsule -> McolShape(kind, x = c.x, y = c.y, w = max(w, h * 2), h = h)
            else -> McolShape(kind, x = c.x, y = c.y, w = w, h = h)
        }
    }

    /** Every coordinate and size multiplied for a picture that changed size ("Scale shapes"). */
    fun scaleTo(m: McolModel, width: Double, height: Double): McolModel {
        val kx = if (m.width > 0) width / m.width else 1.0
        val ky = if (m.height > 0) height / m.height else 1.0
        fun v(x: Double) = roundHalfAway(x * 100) / 100
        val shapes = m.shapes.map { s ->
            when (s.kind) {
                ShapeKind.Polygon -> s.copy(points = s.points.map { Pt(v(it.x * kx), v(it.y * ky)) })
                ShapeKind.Circle -> s.copy(x = v(s.x * kx), y = v(s.y * ky), r = v(max(McolSnap.MIN_SIZE, s.r * min(kx, ky))))
                else -> s.copy(x = v(s.x * kx), y = v(s.y * ky), w = v(max(McolSnap.MIN_SIZE, s.w * kx)), h = v(max(McolSnap.MIN_SIZE, s.h * ky)))
            }
        }
        return m.copy(width = width, height = height, shapes = shapes)
    }

    /**
     * The traced outlines (made for a picture of [traceW] × [traceH]) as polygons of [m]'s
     * size; [replace] drops the old shapes ("Replace all shapes") instead of adding.
     */
    fun applyTrace(m: McolModel, outlines: List<List<Pt>>, traceW: Double, traceH: Double, replace: Boolean): McolModel {
        val kx = if (traceW > 0) m.width / traceW else 1.0
        val ky = if (traceH > 0) m.height / traceH else 1.0
        val polygons = outlines.map { o ->
            McolShape(ShapeKind.Polygon, points = o.map { Pt(roundHalfAway(it.x * kx * 100) / 100, roundHalfAway(it.y * ky * 100) / 100) })
        }
        return m.copy(shapes = (if (replace) emptyList() else m.shapes) + polygons)
    }

    /** A box shape after its box handle [handle] is dragged to [p] (file units). */
    fun resizeBox(s: McolShape, handle: Handle, p: Pt, grid: Double?): McolShape {
        if (!p.x.isFinite() || !p.y.isFinite()) return s
        val b = Handles.resize(McolShapes.box(s), handle, p, ResizeMode.Free, grid ?: 0.5, minSize = McolSnap.MIN_SIZE)
        // Rotated boxes are not snapped to the grid; their numbers still go to 0.5 steps.
        return s.copy(
            x = McolSnap.value(b.x, null),
            y = McolSnap.value(b.y, null),
            w = McolSnap.size(b.w, null),
            h = McolSnap.size(b.h, null),
        )
    }

    fun rotateBox(s: McolShape, p: Pt, snap: Boolean): McolShape =
        s.copy(rotation = Snap.angle(Handles.rotation(Pt(s.x, s.y), p), snap))

    fun radius(s: McolShape, p: Pt, grid: Double?): McolShape =
        s.copy(r = McolSnap.size(hypot(p.x - s.x, p.y - s.y), grid))
}

/**
 * Drawing a polygon (§5.3, the only mode): taps add snapped points; tapping the first point
 * (with 3 or more) closes it.
 */
data class PolygonDraft(val points: List<Pt> = emptyList()) {
    val canFinish: Boolean get() = points.size >= 3

    /**
     * A tap at [p] (snapped). [onFirst]: the tap hit the first point. Returns the new draft
     * and whether the polygon is closed now.
     */
    fun tap(p: Pt, onFirst: Boolean): Pair<PolygonDraft, Boolean> {
        if (onFirst && canFinish) return this to true
        if (points.lastOrNull() == p || (onFirst && points.isNotEmpty())) return this to false
        return copy(points = points + p) to false
    }

    fun undo(): PolygonDraft = copy(points = points.dropLast(1))

    fun shape(): McolShape = McolShape(ShapeKind.Polygon, points = points)
}

/** Hit tests on screen (§5.3): points, handles and ghosts of the selection, other points, interiors. */
object McolHit {
    /** Touch radius: a 48 dp target. */
    const val TOUCH_DP = 24.0
    /** A touch farther than this from a handle dot, inside the shape, moves the shape. */
    const val ON_DOT_DP = 16.0
    const val ROTATE_DP = 32.0
    const val HANDLE_OUT_DP = 14.0
    const val SMALL_BOX_DP = 72.0
    const val EDGE_MIN_DP = 112.0
    /** Ghosts only on edges at least this long on screen. */
    const val GHOST_EDGE_DP = 40.0

    /** A handle as drawn: its handle, place on screen and real place on the box (file units). */
    data class Placed(val handle: Handle, val screen: Pt, val world: Pt)

    /** The box handles of a rectangle or capsule as drawn (like the scene editor, §15.15). */
    fun boxHandles(box: Box, view: SceneView, w: Double, h: Double, density: Double): List<Placed> {
        val sw = box.w * view.s
        val sh = box.h * view.s
        val small = min(sw, sh) < SMALL_BOX_DP * density
        val center = view.toScreen(w, h, Pt(box.x, box.y))
        return (Handles.corners + Handles.edges).filter { hd ->
            when {
                hd.sx != 0 && hd.sy != 0 -> true
                hd.sx == 0 -> sw >= EDGE_MIN_DP * density
                else -> sh >= EDGE_MIN_DP * density
            }
        }.map { hd ->
            val world = Handles.position(box, hd)
            var at = view.toScreen(w, h, world)
            if (small) {
                val d = at - center
                val len = hypot(d.x, d.y)
                if (len > 1e-6) at = Pt(at.x + d.x / len * HANDLE_OUT_DP * density, at.y + d.y / len * HANDLE_OUT_DP * density)
            }
            Placed(hd, at, world)
        }
    }

    /** The rotation handle of a box (file units). */
    fun rotateHandle(box: Box, view: SceneView, density: Double): Pt {
        val dp = if (min(box.w, box.h) * view.s < SMALL_BOX_DP * density) ROTATE_DP + HANDLE_OUT_DP else ROTATE_DP
        return Handles.rotationHandle(box, dp * density / view.s)
    }

    /** The radius handle of a circle (file units): on its right. */
    fun radiusHandle(s: McolShape): Pt = Pt(s.x + s.r, s.y)

    /** The ghosts of a polygon that are drawn: on edges long enough on screen. */
    fun ghosts(s: McolShape, view: SceneView, density: Double): List<Pair<Int, Pt>> {
        if (s.kind != ShapeKind.Polygon) return emptyList()
        val n = s.points.size
        return McolShapes.ghosts(s).mapIndexedNotNull { k, g ->
            val a = s.points[k]
            val b = s.points[(k + 1) % n]
            if (hypot(a.x - b.x, a.y - b.y) * view.s >= GHOST_EDGE_DP * density) k to g else null
        }
    }

    /** Shapes whose inside contains [p] (file units), topmost (last) first. */
    fun inside(m: McolModel, p: Pt): List<Int> = m.shapes.indices.reversed().filter { McolShapes.contains(m.shapes[it], p) }

    /** The shape a tap selects: the topmost, or the next one below [current] on a second tap. */
    fun pick(m: McolModel, p: Pt, current: Int?, again: Boolean): Int? {
        val list = inside(m, p)
        if (list.isEmpty()) return null
        if (!again || current == null) return list.first()
        val at = list.indexOf(current)
        return if (at < 0) list.first() else list[(at + 1) % list.size]
    }

    /**
     * What a touch at the screen point [at] grabs on a [w] × [h] canvas. Priority (§5.3):
     * points of the selected shape and its handles and ghosts (nearest wins), then points of
     * other shapes, then insides (the selected shape first, then topmost).
     */
    fun target(m: McolModel, sel: CollisionSelection?, view: SceneView, w: Double, h: Double, at: Pt, density: Double): McolTarget {
        val touch = TOUCH_DP * density
        val world = view.toWorld(w, h, at)
        fun dist(p: Pt) = hypot(p.x - at.x, p.y - at.y)
        fun screen(p: Pt) = view.toScreen(w, h, p)
        val selected = sel?.shape?.let { m.shapes.getOrNull(it) }
        var best: McolTarget? = null
        var bestD = touch
        var bestIsPoint = false
        if (selected != null) {
            val i = sel.shape
            selected.points.forEachIndexed { k, p ->
                val d = dist(screen(p))
                if (d <= bestD) {
                    best = McolTarget.Point(i, k)
                    bestD = d
                    bestIsPoint = true
                }
            }
            for ((k, g) in ghosts(selected, view, density)) {
                val d = dist(screen(g))
                if (d < bestD) {
                    best = McolTarget.Ghost(i, k)
                    bestD = d
                    bestIsPoint = false
                }
            }
            when {
                selected.boxed -> {
                    val box = McolShapes.box(selected)
                    for (ph in boxHandles(box, view, w, h, density)) {
                        val d = dist(ph.screen)
                        if (d < bestD) {
                            best = McolTarget.BoxHandle(i, ph.handle, ph.world - world)
                            bestD = d
                            bestIsPoint = false
                        }
                    }
                    val r = rotateHandle(box, view, density)
                    val d = dist(screen(r))
                    if (d < bestD) {
                        best = McolTarget.Rotate(i)
                        bestD = d
                        bestIsPoint = false
                    }
                }
                selected.kind == ShapeKind.Circle -> {
                    val r = radiusHandle(selected)
                    val d = dist(screen(r))
                    if (d < bestD) {
                        best = McolTarget.Radius(i, r - world)
                        bestD = d
                        bestIsPoint = false
                    }
                }
                else -> Unit
            }
            val b = best
            // Inside the shape, away from a handle's dot, the touch moves the shape (the large
            // targets of a small shape's handles reach over it).
            if (b != null && (bestIsPoint || !(bestD > ON_DOT_DP * density && McolShapes.contains(selected, world)))) return b
        }
        var other: McolTarget? = null
        var otherD = touch
        m.shapes.forEachIndexed { i, s ->
            if (i == sel?.shape) return@forEachIndexed
            s.points.forEachIndexed { k, p ->
                val d = dist(screen(p))
                if (d <= otherD) {
                    other = McolTarget.Point(i, k)
                    otherD = d
                }
            }
        }
        other?.let { return it }
        if (selected != null && McolShapes.contains(selected, world)) return McolTarget.Inside(sel.shape)
        return inside(m, world).firstOrNull()?.let { McolTarget.Inside(it) } ?: McolTarget.Empty
    }
}
