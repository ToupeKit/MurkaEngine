package com.kbs.murkaengine.editor.scene

import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** A point: world (game pixels, y up) or screen (view pixels, y down) by context. */
data class Pt(val x: Double, val y: Double) {
    operator fun minus(o: Pt) = Pt(x - o.x, y - o.y)
    operator fun plus(o: Pt) = Pt(x + o.x, y + o.y)
}

/**
 * The editor view (docs/scene-editor.md §6.1): the world point at the view's center and the
 * screen pixels per game pixel. [s] = zoom × density, so zoom 100% is one game pixel per dp.
 */
data class SceneView(val cx: Double, val cy: Double, val s: Double) {
    fun toScreen(w: Double, h: Double, p: Pt) = Pt(w / 2 + (p.x - cx) * s, h / 2 - (p.y - cy) * s)

    fun toWorld(w: Double, h: Double, p: Pt) = Pt(cx + (p.x - w / 2) / s, cy - (p.y - h / 2) / s)

    /** Zoom (as shown: 1.0 = 100%) for the screen [density]. */
    fun zoom(density: Double) = s / density

    /** Moves the view by a finger movement of ([dx], [dy]) screen pixels. */
    fun panBy(dx: Double, dy: Double) = copy(cx = cx - dx / s, cy = cy + dy / s)

    /**
     * Zooms by [factor] keeping the world point under the screen point ([fx], [fy]) where it
     * is; the zoom stays within [min]…[max] (the scene editor's [ZOOM_MIN]…[ZOOM_MAX] by
     * default; the collision editor allows more).
     */
    fun zoomAround(
        w: Double,
        h: Double,
        fx: Double,
        fy: Double,
        factor: Double,
        density: Double,
        min: Double = ZOOM_MIN,
        max: Double = ZOOM_MAX,
    ): SceneView {
        val anchor = toWorld(w, h, Pt(fx, fy))
        val ns = (s * factor).coerceIn(min * density, max * density)
        return SceneView(anchor.x - (fx - w / 2) / ns, anchor.y + (fy - h / 2) / ns, ns)
    }

    companion object {
        const val ZOOM_MIN = 0.05
        const val ZOOM_MAX = 10.0

        /** The view that shows [box] (the camera frame) with [margin] screen pixels around it (and [top]/[bottom] kept free). */
        fun fit(
            w: Double,
            h: Double,
            box: Box,
            margin: Double,
            density: Double,
            zoomMin: Double = ZOOM_MIN,
            zoomMax: Double = ZOOM_MAX,
            top: Double = 0.0,
            bottom: Double = 0.0,
        ): SceneView {
            // The insets never take more than 30% of the height (a landscape canvas is short).
            val k = min(1.0, 0.3 * h / max(1.0, top + bottom))
            val top = top * k
            val bottom = bottom * k
            val aw = max(1.0, w - 2 * margin)
            val ah = max(1.0, h - top - bottom - 2 * margin)
            val s = min(aw / max(1.0, box.w), ah / max(1.0, box.h)).coerceIn(zoomMin * density, zoomMax * density)
            // [top]/[bottom]: screen pixels the floating toolbars and buttons take; the box is
            // centered in what is left, so its handles stay out from under them.
            return SceneView(box.x, box.y + (top - bottom) / 2 / s, s)
        }
    }
}

/** Grid snapping (§6.5). */
object Snap {
    /** The nearest multiple of [grid] (whole numbers without a grid). */
    fun value(v: Double, grid: Double?): Double = if (grid != null && grid > 0) roundHalfAway(v / grid) * grid else roundHalfAway(v)

    fun angle(deg: Double, snap: Boolean): Double = normalizeAngle(if (snap) roundHalfAway(deg / 15.0) * 15.0 else roundHalfAway(deg))

    /** Camera zoom: 0.25 steps with snapping, else 2 decimals; never below the smallest step. */
    fun zoom(z: Double, snap: Boolean): Double =
        if (snap) max(0.25, roundHalfAway(z * 4) / 4) else max(0.05, roundHalfAway(z * 100) / 100)

    /** Degrees in (-180, 180]. */
    fun normalizeAngle(deg: Double): Double {
        var a = deg % 360.0
        if (a <= -180.0) a += 360.0
        if (a > 180.0) a -= 360.0
        return if (a == -0.0) 0.0 else a
    }

    /** Text scale: 2 decimals at most, never 0. */
    fun scale(v: Double): Double = max(0.01, roundHalfAway(v * 100) / 100)
}

/** Rotations of boxes: clockwise degrees in a y-up world. */
object Rot {
    /** Local (box frame) → world offset. */
    fun toWorld(local: Pt, deg: Double): Pt {
        val r = Math.toRadians(-deg)
        return Pt(local.x * cos(r) - local.y * sin(r), local.x * sin(r) + local.y * cos(r))
    }

    /** World offset → local (box frame). */
    fun toLocal(offset: Pt, deg: Double): Pt {
        val r = Math.toRadians(deg)
        return Pt(offset.x * cos(r) - offset.y * sin(r), offset.x * sin(r) + offset.y * cos(r))
    }
}

/** Hit tests over the shown objects (§6.3). */
object HitTest {
    fun contains(box: Box, p: Pt, tolerance: Double = 0.0): Boolean {
        val d = p - Pt(box.x, box.y)
        if (box.circle) return hypot(d.x, d.y) <= box.w / 2 + tolerance
        val l = Rot.toLocal(d, box.rotation)
        return abs(l.x) <= box.w / 2 + tolerance && abs(l.y) <= box.h / 2 + tolerance
    }

    /**
     * Object indexes in draw order (§4.6): non-fixed by line, then fixed by line; last = on
     * top. Scroll members are drawn right after their scroll (they are its children).
     */
    fun drawOrder(objects: List<SceneObject>): List<Int> {
        val indexes = objects.map { it.index }.toSet()
        val top = objects.filter { it.memberOf == null || it.memberOf !in indexes }
        fun withMembers(o: SceneObject) = listOf(o.index) + objects.filter { it.memberOf == o.index }.map { it.index }
        return top.filter { !it.fixed }.flatMap(::withMembers) + top.filter { it.fixed }.flatMap(::withMembers)
    }

    /** Every object under [p], topmost first. A scroll member counts only inside its scroll's area. */
    fun hits(objects: List<SceneObject>, p: Pt, tolerance: Double): List<Int> {
        val byIndex = objects.associateBy { it.index }
        return drawOrder(objects).asReversed().filter { i ->
            val o = byIndex[i] ?: return@filter false
            val clip = o.memberOf?.let { byIndex[it] }?.box?.copy(rotation = 0.0, circle = false)
            contains(o.box, p, tolerance) && (clip == null || contains(clip, p))
        }
    }

    /**
     * The object a tap at [p] selects: the topmost, or — when [current] is under the finger
     * and [again] (a second tap at the same spot) — the one below it, cycling.
     */
    fun pick(objects: List<SceneObject>, p: Pt, tolerance: Double, current: Int?, again: Boolean): Int? {
        val list = hits(objects, p, tolerance)
        if (list.isEmpty()) return null
        if (!again || current == null) return list.first()
        val at = list.indexOf(current)
        return if (at < 0) list.first() else list[(at + 1) % list.size]
    }
}

/** How a handle changes a box (§6.4). */
enum class ResizeMode { Free, Aspect, TextScale, Radius, CameraZoom }

/** A resize handle: its place on the box in units of the half size (-1, 0 or 1 per axis). */
data class Handle(val sx: Int, val sy: Int)

object Handles {
    val corners = listOf(Handle(-1, -1), Handle(1, -1), Handle(1, 1), Handle(-1, 1))
    val edges = listOf(Handle(0, 1), Handle(1, 0), Handle(0, -1), Handle(-1, 0))

    fun forMode(mode: ResizeMode): List<Handle> = when (mode) {
        ResizeMode.Free -> corners + edges
        ResizeMode.Aspect -> corners + edges
        ResizeMode.TextScale, ResizeMode.CameraZoom -> corners
        ResizeMode.Radius -> listOf(Handle(1, 0))
    }

    /** The world position of [handle] on [box]. */
    fun position(box: Box, handle: Handle): Pt =
        Pt(box.x, box.y) + Rot.toWorld(Pt(handle.sx * box.w / 2, handle.sy * box.h / 2), box.rotation)

    /** The rotation handle: [above] game pixels over the top edge, in the box's frame. */
    fun rotationHandle(box: Box, above: Double): Pt =
        Pt(box.x, box.y) + Rot.toWorld(Pt(0.0, box.h / 2 + above), box.rotation)

    /**
     * The box after dragging [handle] of [start] to the world point [p]. Free: the opposite
     * corner (or edge) stays; Aspect: corners keep the ratio; TextScale and CameraZoom:
     * corners keep the ratio around the center (text boxes grow from their center like the
     * engine draws them; the camera's center is its position); Radius: the center stays.
     * [grid] snaps the moved edge of unrotated boxes; sizes are at least [minSize].
     * [centered]: the center stays (an object whose position is set in code).
     */
    fun resize(
        start: Box,
        handle: Handle,
        p: Pt,
        mode: ResizeMode,
        grid: Double?,
        minSize: Double = 1.0,
        centered: Boolean = false,
    ): Box {
        val c = Pt(start.x, start.y)
        val q = Rot.toLocal(p - c, start.rotation)
        val hw = start.w / 2
        val hh = start.h / 2
        val upright = abs(Snap.normalizeAngle(start.rotation)) < 1e-9
        if (centered && (mode == ResizeMode.Free || mode == ResizeMode.Aspect)) {
            if (mode == ResizeMode.Aspect && handle.sx != 0 && handle.sy != 0) {
                return resize(start, handle, p, ResizeMode.TextScale, null, minSize)
            }
            val nw = if (handle.sx != 0) max(minSize, 2 * abs(q.x)) else start.w
            val nh = if (handle.sy != 0) max(minSize, 2 * abs(q.y)) else start.h
            return start.copy(w = nw, h = nh)
        }
        when (mode) {
            ResizeMode.Radius -> {
                var r = max(minSize, q.x)
                if (grid != null) r = max(minSize, Snap.value(r, grid))
                return start.copy(w = 2 * r, h = 2 * r)
            }
            ResizeMode.TextScale, ResizeMode.CameraZoom -> {
                val k = max(abs(q.x) / max(hw, 1e-9), abs(q.y) / max(hh, 1e-9))
                val kk = max(k, minSize / max(1e-9, min(start.w, start.h)))
                return start.copy(w = start.w * kk, h = start.h * kk)
            }
            ResizeMode.Aspect -> if (handle.sx != 0 && handle.sy != 0) {
                // Project the pointer onto the diagonal from the fixed corner.
                val a = Pt(-handle.sx * hw, -handle.sy * hh)
                val d = Pt(handle.sx * start.w, handle.sy * start.h)
                val v = q - a
                var k = (v.x * d.x + v.y * d.y) / max(1e-9, d.x * d.x + d.y * d.y)
                k = max(k, minSize / max(1e-9, min(start.w, start.h)))
                var nw = start.w * k
                if (grid != null && upright) {
                    // Snap the moved vertical edge; the height follows the ratio.
                    val edge = Snap.value(c.x + a.x + handle.sx * nw, grid)
                    nw = max(minSize, abs(edge - (c.x + a.x)))
                }
                k = nw / start.w
                val center = a + Pt(d.x * k / 2, d.y * k / 2)
                val wc = c + Rot.toWorld(center, start.rotation)
                return start.copy(x = wc.x, y = wc.y, w = start.w * k, h = start.h * k)
            }
            ResizeMode.Free -> Unit
        }
        // Free (and Aspect edges): each moved axis follows the pointer, the opposite side stays.
        var cx = 0.0
        var cy = 0.0
        var nw = start.w
        var nh = start.h
        if (handle.sx != 0) {
            val fixed = -handle.sx * hw
            var moved = q.x
            if (grid != null && upright) moved = Snap.value(c.x + moved, grid) - c.x
            var size = (moved - fixed) * handle.sx
            size = max(minSize, size)
            nw = size
            cx = fixed + handle.sx * size / 2
        }
        if (handle.sy != 0) {
            val fixed = -handle.sy * hh
            var moved = q.y
            if (grid != null && upright) moved = Snap.value(c.y + moved, grid) - c.y
            var size = (moved - fixed) * handle.sy
            size = max(minSize, size)
            nh = size
            cy = fixed + handle.sy * size / 2
        }
        val wc = c + Rot.toWorld(Pt(cx, cy), start.rotation)
        return start.copy(x = wc.x, y = wc.y, w = nw, h = nh)
    }

    /** The rotation (degrees clockwise) that points the box's top at [p]. */
    fun rotation(center: Pt, p: Pt): Double {
        val d = p - center
        return Math.toDegrees(atan2(d.x, d.y))
    }
}

/** A joystick's radius handle (docs/m15.1.md §11): a dot on the base's right edge. */
object JoystickRadius {
    /** Game pixels on the canvas per pixel of the code's radius (the object's scale, a fixed joystick's camera zoom). */
    fun factor(o: SceneObject): Double {
        val w = o.num("width") ?: return 1.0
        return if (w > 0 && o.box.w > 0) o.box.w / w else 1.0
    }

    /** The radius as drawn on the canvas (game pixels). */
    fun drawn(o: SceneObject): Double = (o.num("radius") ?: 0.0) * factor(o)

    /** Where the handle sits: the base's right edge at rest (the area's center). */
    fun handle(o: SceneObject, box: Box = o.box): Pt = Pt(box.x + drawn(o), box.y)

    /**
     * The code's radius for the handle dragged to [p] (whole pixels, at least 1); with a
     * [grid] the drawn radius snaps to it.
     */
    fun radiusAt(o: SceneObject, p: Pt, grid: Double?, box: Box = o.box): Double {
        var r = hypot(p.x - box.x, p.y - box.y)
        if (grid != null && grid > 0) r = Snap.value(r, grid)
        return max(1.0, roundHalfAway(r / factor(o)))
    }
}

/**
 * The editor overlay of a selected scroll (docs/m15.1.md §11): the box around all its
 * members as they are placed in the code (the content the scroll can show), or null
 * without members.
 */
fun contentBounds(doc: SceneDoc, scroll: SceneObject): Box? {
    val members = scroll.members.mapNotNull(doc::obj)
    if (members.isEmpty()) return null
    var l = Double.POSITIVE_INFINITY
    var b = Double.POSITIVE_INFINITY
    var r = Double.NEGATIVE_INFINITY
    var t = Double.NEGATIVE_INFINITY
    for (m in members) {
        val corners = if (m.box.circle) {
            listOf(Pt(m.box.x - m.box.w / 2, m.box.y - m.box.w / 2), Pt(m.box.x + m.box.w / 2, m.box.y + m.box.w / 2))
        } else {
            Handles.corners.map { Handles.position(m.box, it) }
        }
        for (c in corners) {
            l = min(l, c.x)
            b = min(b, c.y)
            r = max(r, c.x)
            t = max(t, c.y)
        }
    }
    return Box((l + r) / 2, (b + t) / 2, r - l, t - b)
}

/** Grid lines to draw (§6.5): every k-th line so that lines are at least [minGap] pixels apart. */
object GridLines {
    /** The grid step in game pixels actually drawn at scale [s]. */
    fun step(grid: Double, s: Double, minGap: Double): Double {
        var k = 1
        while (grid * k * s < minGap && k < 1 shl 20) k *= 2
        return grid * k
    }

    /** World coordinates of the lines between [from] and [to] (inclusive) at [step]. */
    fun lines(from: Double, to: Double, step: Double, max: Int = 2000): List<Double> {
        if (step <= 0) return emptyList()
        val first = floor(from / step) * step
        val out = ArrayList<Double>()
        var v = first
        while (v <= to && out.size < max) {
            out += v
            v += step
        }
        return out
    }

    /** Every 4th grid line (and the axes) is stronger. */
    fun strong(v: Double, grid: Double): Boolean {
        val n = roundHalfAway(v / grid)
        return abs(n % 4) < 1e-9
    }
}

/** Rounds half away from zero like Rust's `f64::round` (kotlin.math.round is half-even). */
fun roundHalfAway(v: Double): Double {
    val a = abs(v)
    val f = floor(a)
    val r = if (a - f >= 0.5) f + 1 else f
    return if (v < 0) -r else r
}
