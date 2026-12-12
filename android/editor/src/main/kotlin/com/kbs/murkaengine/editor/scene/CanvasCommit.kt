package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import kotlin.math.max

/**
 * Turns a finished drag on the canvas (boxes in the world, as drawn) into the values the
 * code holds (docs/scene-editor.md §6.3–§6.4): `fixed` objects are written relative to the
 * start camera, sizes relative to the values in the code (so `scale` and the camera zoom
 * stay out of the numbers), whole pixels and degrees, Text `scale` with 2 decimals.
 */
object CanvasCommit {
    private fun zoomOf(cam: CameraInfo) = if (cam.zoom > 0) cam.zoom else 1.0

    /** A world position as the object's code x/y. */
    fun codePosition(o: SceneObject, world: Pt, cam: CameraInfo): Pt =
        if (o.fixed) Pt((world.x - cam.x) * zoomOf(cam), (world.y - cam.y) * zoomOf(cam)) else world

    private fun changed(o: SceneObject, key: String, v: Double) = o.num(key)?.let { it != v } ?: true

    fun move(o: SceneObject, end: Box, cam: CameraInfo): List<Pair<String, DataValue>> {
        val p = codePosition(o, Pt(end.x, end.y), cam)
        val out = ArrayList<Pair<String, DataValue>>()
        val x = roundHalfAway(p.x)
        val y = roundHalfAway(p.y)
        if (changed(o, "x", x)) out += "x" to SceneOps.num(x)
        if (changed(o, "y", y)) out += "y" to SceneOps.num(y)
        return out
    }

    fun rotate(o: SceneObject, end: Box): List<Pair<String, DataValue>> {
        val r = Snap.normalizeAngle(roundHalfAway(end.rotation))
        return if ((o.num("rotation") ?: 0.0) == r) emptyList() else listOf("rotation" to SceneOps.num(r))
    }

    fun resize(o: SceneObject, start: Box, end: Box, cam: CameraInfo): List<Pair<String, DataValue>> {
        val out = ArrayList<Pair<String, DataValue>>()
        val fix = if (o.fixed) zoomOf(cam) else 1.0
        val rw = if (start.w > 0) end.w / start.w else 1.0
        val rh = if (start.h > 0) end.h / start.h else 1.0
        when {
            o.kind == ObjKind.Circle -> {
                val base = o.num("radius") ?: (start.w / 2 * fix)
                val r = max(1.0, roundHalfAway(base * rw))
                if (changed(o, "radius", r)) out += "radius" to SceneOps.num(r)
            }
            o.kind == ObjKind.Text || (o.kind == ObjKind.Class && o.base == "Text") -> {
                val base = o.num("scale") ?: 1.0
                val s = Snap.scale(base * rh)
                if (changed(o, "scale", s)) out += "scale" to SceneOps.num(s)
            }
            else -> {
                val bw = o.num("width") ?: (start.w * fix)
                val bh = o.num("height") ?: (start.h * fix)
                val w = max(1.0, roundHalfAway(bw * rw))
                val h = max(1.0, roundHalfAway(bh * rh))
                if (changed(o, "width", w) || changed(o, "height", h)) {
                    // A size is written as a pair (Picture/class lines need both).
                    out += "width" to SceneOps.num(w)
                    out += "height" to SceneOps.num(h)
                }
            }
        }
        if (o.canMove && (end.x != start.x || end.y != start.y)) out += move(o, end, cam)
        return out
    }

    /** A joystick's radius after dragging its handle ([radius] in code pixels). */
    fun radius(o: SceneObject, radius: Double?): List<Pair<String, DataValue>> {
        val r = radius?.let { max(1.0, roundHalfAway(it)) } ?: return emptyList()
        return if (changed(o, "radius", r)) listOf("radius" to SceneOps.num(r)) else emptyList()
    }

    /** The camera's lines after moving its frame. */
    fun cameraMove(cam: CameraInfo, end: Box): List<Pair<String, DataValue>> {
        val out = ArrayList<Pair<String, DataValue>>()
        val x = roundHalfAway(end.x)
        val y = roundHalfAway(end.y)
        if (x != cam.x) out += "x" to SceneOps.num(x)
        if (y != cam.y) out += "y" to SceneOps.num(y)
        return out
    }

    /** The camera zoom for a frame resized from [start] to [end] (a bigger frame = a smaller zoom). */
    fun cameraZoom(cam: CameraInfo, start: Box, end: Box, snap: Boolean): Double {
        val k = if (end.w > 0) start.w / end.w else 1.0
        return Snap.zoom(zoomOf(cam) * k, snap)
    }
}
