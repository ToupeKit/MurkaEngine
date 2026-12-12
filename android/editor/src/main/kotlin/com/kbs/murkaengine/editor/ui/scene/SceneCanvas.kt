package com.kbs.murkaengine.editor.ui.scene

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.scene.Box
import com.kbs.murkaengine.editor.scene.CollisionOutline
import com.kbs.murkaengine.editor.scene.Rot
import com.kbs.murkaengine.editor.scene.GridLines
import com.kbs.murkaengine.editor.scene.Handle
import com.kbs.murkaengine.editor.scene.Handles
import com.kbs.murkaengine.editor.scene.HitTest
import com.kbs.murkaengine.editor.scene.JoystickRadius
import com.kbs.murkaengine.editor.scene.ObjKind
import com.kbs.murkaengine.editor.scene.contentBounds
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.ResizeMode
import com.kbs.murkaengine.editor.scene.SceneDoc
import com.kbs.murkaengine.editor.scene.SceneObject
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.scene.Selection
import com.kbs.murkaengine.editor.scene.Snap
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/** What a drag changes. */
enum class DragKind { Move, Resize, Rotate, Radius }

/**
 * A live change on the canvas: the object (or the camera frame, [index] null) at [box].
 * [radius]: a joystick's new radius in code pixels (a [DragKind.Radius] drag; the preview is
 * not overridden, the overlay draws the circle).
 */
data class LiveEdit(val index: Int?, val kind: DragKind, val start: Box, val box: Box, val radius: Double? = null)

/** Canvas settings from the app settings and the top bar. */
data class CanvasOptions(val showGrid: Boolean, val snap: Boolean, val grid: Int)

/** What the canvas asks the screen to do. */
interface CanvasActions {
    fun view(v: SceneView)
    fun select(s: Selection?)
    fun live(e: LiveEdit?)
    fun commit(e: LiveEdit)
    fun locked(o: SceneObject, key: String)
}

/** The resize mode of an object's handles (§6.4). */
fun resizeMode(o: SceneObject): ResizeMode = when {
    o.kind == ObjKind.Circle -> ResizeMode.Radius
    o.kind == ObjKind.Text || (o.kind == ObjKind.Class && o.base == "Text") -> ResizeMode.TextScale
    o.kind == ObjKind.Picture -> ResizeMode.Aspect
    else -> ResizeMode.Free
}

/**
 * What the finger went down on. [grab]: from the touch point to the handle's real place on
 * the box (world), so a handle drawn beside a small box, or grabbed off-center, does not
 * jump to the finger.
 */
private sealed interface Target {
    data class ObjHandle(val o: SceneObject, val handle: Handle, val grab: Pt) : Target
    data class ObjRotate(val o: SceneObject) : Target
    data class ObjRadius(val o: SceneObject, val grab: Pt) : Target
    data class Obj(val o: SceneObject) : Target
    data class CamHandle(val handle: Handle, val grab: Pt) : Target
    data object Cam : Target
    data object Empty : Target
}

/** The drawn dot of a handle (diameter); the touch target is larger. */
private const val HANDLE_DOT_DP = 12f

/** Touch radius of handles: a 48dp target. */
private const val HANDLE_TOUCH_DP = 24f
private const val ROTATE_DP = 32f

/** On a small box (on screen) the handles sit this far outside its corners. */
private const val HANDLE_OUT_DP = 14f
private const val SMALL_BOX_DP = 72f

/** Edge handles only on sides at least this long on screen (else corners are enough). */
private const val EDGE_MIN_DP = 112f

/** The smallest spacing of drawn grid lines; denser grids skip lines (snapping keeps the set size). */
const val GRID_MIN_GAP_DP = 14.0

/** The grid step drawn at [view] for the set [grid] size. */
fun drawnGridStep(grid: Int, view: SceneView, density: Double): Double = GridLines.step(grid.toDouble(), view.s, GRID_MIN_GAP_DP * density)

/** A handle as drawn: its place on screen, and its real place on the box (world). */
private data class PlacedHandle(val handle: Handle, val screen: Offset, val world: Pt)

/**
 * The handles of [box] as they are drawn and touched (§6.4, issue D): edge handles only on
 * long enough sides; on a small box every handle moves outward from the center so the box
 * stays visible and the handles do not cover each other.
 */
private fun placedHandles(handles: List<Handle>, box: Box, view: SceneView, w: Double, h: Double, density: Double): List<PlacedHandle> {
    val sw = box.w * view.s
    val sh = box.h * view.s
    val small = min(sw, sh) < SMALL_BOX_DP * density
    val edgeMin = EDGE_MIN_DP * density
    val corners = handles.count { it.sx != 0 && it.sy != 0 }
    val center = view.toScreen(w, h, Pt(box.x, box.y))
    return handles.filter { hd ->
        when {
            // A lone edge handle (radius) always stays.
            corners == 0 || (hd.sx != 0 && hd.sy != 0) -> true
            hd.sx == 0 -> sw >= edgeMin
            else -> sh >= edgeMin
        }
    }.map { hd ->
        val world = Handles.position(box, hd)
        val at = view.toScreen(w, h, world)
        var x = at.x
        var y = at.y
        if (small) {
            val dx = at.x - center.x
            val dy = at.y - center.y
            val len = hypot(dx, dy)
            val out = HANDLE_OUT_DP * density
            if (len > 1e-6) {
                x += dx / len * out
                y += dy / len * out
            }
        }
        PlacedHandle(hd, Offset(x.toFloat(), y.toFloat()), world)
    }
}

/** The rotation handle's distance above the box top, in screen dp (farther on small boxes). */
private fun rotateDp(box: Box, view: SceneView, density: Double): Double =
    (if (min(box.w, box.h) * view.s < SMALL_BOX_DP * density) ROTATE_DP + HANDLE_OUT_DP else ROTATE_DP).toDouble()

/**
 * The Compose layer over the GL preview (docs/scene-editor.md §6): grid, frame, selection and
 * handles, and every gesture (tap to select and cycle, drag to move/resize/rotate or pan,
 * pinch to zoom). Live drags go to [CanvasActions.live] each frame and are written once, on
 * finger up ([CanvasActions.commit]).
 */
@Composable
fun SceneCanvas(
    doc: SceneDoc,
    view: SceneView,
    selection: Selection?,
    live: LiveEdit?,
    options: CanvasOptions,
    actions: CanvasActions,
    modifier: Modifier = Modifier,
) {
    val density = LocalDensity.current.density.toDouble()
    val colors = MaterialTheme.colorScheme
    val measurer = rememberTextMeasurer()
    val frameLabel = stringResource(R.string.scene_frame_label)
    val labelStyle = MaterialTheme.typography.labelSmall
    val latestDoc by rememberUpdatedState(doc)
    val latestView by rememberUpdatedState(view)
    val latestSelection by rememberUpdatedState(selection)
    val latestOptions by rememberUpdatedState(options)
    val latestActions by rememberUpdatedState(actions)
    // The last tap, for "a second tap at the same spot selects the object below".
    val lastTap = remember { floatArrayOf(Float.NaN, Float.NaN) }

    Canvas(
        modifier
            .fillMaxSize()
            .pointerInput(Unit) {
                val slop = viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val d = latestDoc
                    val v0 = latestView
                    val opts = latestOptions
                    val act = latestActions
                    val w = size.width.toDouble()
                    val h = size.height.toDouble()
                    val start = down.position
                    val startWorld = v0.toWorld(w, h, Pt(start.x.toDouble(), start.y.toDouble()))
                    val target = findTarget(d, v0, latestSelection, w, h, start, density)
                    val grid = if (opts.snap) opts.grid.toDouble() else null
                    var dragging = false
                    var pinching = false
                    var cancelled = false
                    var liveEdit: LiveEdit? = null
                    var view = v0
                    var lastCentroid = Offset.Zero
                    var lastSpan = 0f
                    while (true) {
                        val event = awaitPointerEvent()
                        val pressed = event.changes.filter { it.pressed }
                        if (pressed.isEmpty()) {
                            if (!pinching && !cancelled) {
                                if (dragging) {
                                    liveEdit?.let(act::commit) ?: act.live(null)
                                } else {
                                    tap(d, v0, latestSelection, w, h, start, density, lastTap, slop, act)
                                }
                            }
                            break
                        }
                        if (pressed.size >= 2) {
                            val c = centroid(pressed)
                            val span = span(pressed, c)
                            if (!pinching) {
                                pinching = true
                                // A pinch cancels a one-finger drag; its override is dropped.
                                if (liveEdit != null) act.live(null)
                                liveEdit = null
                            } else if (lastSpan > 0f && span > 0f) {
                                view = view.zoomAround(w, h, c.x.toDouble(), c.y.toDouble(), (span / lastSpan).toDouble(), density)
                                    .panBy((c.x - lastCentroid.x).toDouble(), (c.y - lastCentroid.y).toDouble())
                                act.view(view)
                            }
                            lastCentroid = c
                            lastSpan = span
                            pressed.forEach(PointerInputChange::consume)
                            continue
                        }
                        if (pinching) continue // one finger left after a pinch: wait for all up
                        val ch = pressed[0]
                        val pos = ch.position
                        if (!dragging && (pos - start).getDistance() > slop) {
                            dragging = true
                            when (target) {
                                is Target.Obj -> {
                                    act.select(Selection.Object(target.o.index))
                                    if (!target.o.canMove) {
                                        act.locked(target.o, if (target.o.isLocked("x")) "x" else "y")
                                        cancelled = true
                                    }
                                }
                                else -> Unit
                            }
                        }
                        if (!dragging || cancelled) continue
                        ch.consume()
                        val p = view.toWorld(w, h, Pt(pos.x.toDouble(), pos.y.toDouble()))
                        val dx = p.x - startWorld.x
                        val dy = p.y - startWorld.y
                        liveEdit = when (target) {
                            Target.Empty -> {
                                view = v0.panBy((pos.x - start.x).toDouble(), (pos.y - start.y).toDouble())
                                act.view(view)
                                null
                            }
                            is Target.Obj -> {
                                val b = target.o.box
                                LiveEdit(target.o.index, DragKind.Move, b, b.copy(x = Snap.value(b.x + dx, grid), y = Snap.value(b.y + dy, grid)))
                            }
                            is Target.ObjHandle -> {
                                val o = target.o
                                LiveEdit(o.index, DragKind.Resize, o.box, Handles.resize(o.box, target.handle, p + target.grab, resizeMode(o), grid, centered = !o.canMove))
                            }
                            is Target.ObjRotate -> {
                                val b = target.o.box
                                LiveEdit(target.o.index, DragKind.Rotate, b, b.copy(rotation = Snap.angle(Handles.rotation(Pt(b.x, b.y), p), opts.snap)))
                            }
                            is Target.ObjRadius -> {
                                val o = target.o
                                LiveEdit(o.index, DragKind.Radius, o.box, o.box, JoystickRadius.radiusAt(o, p + target.grab, grid))
                            }
                            Target.Cam -> {
                                val f = d.frame
                                LiveEdit(null, DragKind.Move, f, f.copy(x = Snap.value(f.x + dx, grid), y = Snap.value(f.y + dy, grid)))
                            }
                            is Target.CamHandle -> {
                                val f = d.frame
                                LiveEdit(null, DragKind.Resize, f, Handles.resize(f, target.handle, p + target.grab, ResizeMode.CameraZoom, null))
                            }
                        }
                        liveEdit?.let(act::live)
                    }
                }
            },
    ) {
        val w = size.width.toDouble()
        val h = size.height.toDouble()
        fun sp(p: Pt): Offset = view.toScreen(w, h, p).let { Offset(it.x.toFloat(), it.y.toFloat()) }
        val dp = density.toFloat()

        // The frame: what the player sees at the start; outside it is dimmed slightly.
        val frame = if (live != null && live.index == null) live.box else doc.frame
        val tl = sp(Pt(frame.x - frame.w / 2, frame.y + frame.h / 2))
        val br = sp(Pt(frame.x + frame.w / 2, frame.y - frame.h / 2))
        val dim = colors.scrim.copy(alpha = 0.22f)
        drawRect(dim, Offset.Zero, Size(size.width, max(0f, tl.y)))
        drawRect(dim, Offset(0f, br.y), Size(size.width, max(0f, size.height - br.y)))
        drawRect(dim, Offset(0f, tl.y), Size(max(0f, tl.x), br.y - tl.y))
        drawRect(dim, Offset(br.x, tl.y), Size(max(0f, size.width - br.x), br.y - tl.y))

        // The grid is drawn by GL under the scene (ScenePreviewView.grid), so objects cover it.

        val dash = PathEffect.dashPathEffect(floatArrayOf(8 * dp, 6 * dp))
        val cameraSelected = selection == Selection.Camera
        drawRect(
            if (cameraSelected) colors.primary else colors.onSurfaceVariant,
            tl,
            Size(br.x - tl.x, br.y - tl.y),
            style = Stroke(width = (if (cameraSelected) 2f else 1.5f) * dp, pathEffect = dash),
        )
        // The label sits inside the frame's top-left corner, clear of the corner handle.
        val label = measurer.measure(frameLabel, labelStyle.copy(color = colors.onSurfaceVariant))
        val inset = Offset(14 * dp, 10 * dp)
        if (br.x - tl.x > label.size.width + 2 * inset.x && br.y - tl.y > label.size.height + 2 * inset.y) {
            drawText(label, topLeft = tl + inset)
        }
        if (cameraSelected && doc.camera.present && !doc.camera.locked) {
            for (ph in placedHandles(Handles.corners, frame, view, w, h, density)) drawHandle(ph.screen, dp, colors.primary, colors.surface)
        }

        // The selected object: its rotated box, handles and name.
        val sel = (selection as? Selection.Object)?.let { s -> doc.objects.firstOrNull { it.index == s.index } }
        if (sel != null) {
            val box = if (live != null && live.index == sel.index) live.box else sel.box
            sel.outline?.let { drawOutline(it, box, ::sp, view.s, dp, colors.tertiary) }
            // A scroll: where its content reaches (the members as placed in the code).
            if (sel.isScroll && (live == null || live.index != sel.index)) {
                contentBounds(doc, sel)?.let { c ->
                    val ctl = sp(Pt(c.x - c.w / 2, c.y + c.h / 2))
                    val cbr = sp(Pt(c.x + c.w / 2, c.y - c.h / 2))
                    drawRect(colors.tertiary, ctl, Size(cbr.x - ctl.x, cbr.y - ctl.y), style = Stroke(width = 1.5f * dp, pathEffect = PathEffect.dashPathEffect(floatArrayOf(5 * dp, 4 * dp))))
                }
            }
            drawSelection(sel, box, view, w, h, ::sp, dp, colors.primary, colors.surface, measurer, labelStyle, colors.onPrimaryContainer, colors.primaryContainer, density)
            if (sel.isJoystick) {
                // The base circle and its radius handle (the area's center at rest).
                val radius = (live?.takeIf { it.index == sel.index && it.kind == DragKind.Radius }?.radius
                    ?: sel.num("radius") ?: 0.0) * JoystickRadius.factor(sel)
                val c = sp(Pt(box.x, box.y))
                drawCircle(colors.primary, radius = (radius * view.s).toFloat(), center = c, style = Stroke(width = 1.5f * dp, pathEffect = dash))
                if (sel.canChangeRadius) drawHandle(sp(Pt(box.x + radius, box.y)), dp, colors.tertiary, colors.surface)
            }
        }
    }
}

private fun centroid(list: List<PointerInputChange>): Offset {
    var x = 0f
    var y = 0f
    for (c in list) {
        x += c.position.x
        y += c.position.y
    }
    return Offset(x / list.size, y / list.size)
}

private fun span(list: List<PointerInputChange>, c: Offset): Float = list.map { (it.position - c).getDistance() }.average().toFloat()

/** Whether the screen point [p] lies inside [box] as drawn. */
private fun insideOnScreen(box: Box, view: SceneView, w: Double, h: Double, p: Pt): Boolean =
    HitTest.contains(box, view.toWorld(w, h, p))

/** What the finger went down on: a handle of the selection, an object, the camera, or nothing. */
private fun findTarget(doc: SceneDoc, view: SceneView, selection: Selection?, w: Double, h: Double, at: Offset, density: Double): Target {
    val p = Pt(at.x.toDouble(), at.y.toDouble())
    val world = view.toWorld(w, h, p)
    val touch = HANDLE_TOUCH_DP * density
    // A touch inside the box, not right on a dot, moves the object (handles of small boxes
    // have large targets that reach over it).
    val onDot = (HANDLE_DOT_DP / 2 + 10) * density
    fun dist(o: Offset) = hypot(o.x - p.x, o.y - p.y)
    val sel = (selection as? Selection.Object)?.let { s -> doc.objects.firstOrNull { it.index == s.index } }
    if (sel != null) {
        val box = sel.box
        var best: Target? = null
        var bestD = touch
        if (sel.canRotate) {
            val r = view.toScreen(w, h, Handles.rotationHandle(box, rotateDp(box, view, density) * density / view.s))
            val d = dist(Offset(r.x.toFloat(), r.y.toFloat()))
            if (d <= bestD) {
                best = Target.ObjRotate(sel)
                bestD = d
            }
        }
        if (sel.canResize) {
            for (ph in placedHandles(Handles.forMode(resizeMode(sel)), box, view, w, h, density)) {
                val d = dist(ph.screen)
                if (d <= bestD) {
                    best = Target.ObjHandle(sel, ph.handle, ph.world - world)
                    bestD = d
                }
            }
        }
        if (sel.canChangeRadius) {
            val at = JoystickRadius.handle(sel, box)
            val r = view.toScreen(w, h, at)
            val d = dist(Offset(r.x.toFloat(), r.y.toFloat()))
            // Strictly nearer: on a tie a resize handle at the same spot wins.
            if (d < bestD) {
                best = Target.ObjRadius(sel, at - world)
                bestD = d
            }
        }
        if (best != null && !(bestD > onDot && insideOnScreen(box, view, w, h, p))) return best
    }
    if (selection == Selection.Camera && doc.camera.present && !doc.camera.locked) {
        val hit = placedHandles(Handles.corners, doc.frame, view, w, h, density)
            .map { it to dist(it.screen) }
            .filter { it.second <= touch }
            .minByOrNull { it.second }
        if (hit != null) return Target.CamHandle(hit.first.handle, hit.first.world - world)
    }
    val tolerance = 6 * density / view.s
    val hit = HitTest.hits(doc.objects, world, tolerance)
    // A drag starting on the selected object moves it even when another one lies above.
    if (sel != null && sel.index in hit) return Target.Obj(sel)
    hit.firstOrNull()?.let { i -> return Target.Obj(doc.objects.first { it.index == i }) }
    if (selection == Selection.Camera && doc.camera.present && !doc.camera.locked && HitTest.contains(doc.frame, world)) return Target.Cam
    return Target.Empty
}

private fun tap(
    doc: SceneDoc,
    view: SceneView,
    selection: Selection?,
    w: Double,
    h: Double,
    at: Offset,
    density: Double,
    lastTap: FloatArray,
    slop: Float,
    act: CanvasActions,
) {
    val p = view.toWorld(w, h, Pt(at.x.toDouble(), at.y.toDouble()))
    val again = !lastTap[0].isNaN() && hypot(at.x - lastTap[0], at.y - lastTap[1]) <= slop
    lastTap[0] = at.x
    lastTap[1] = at.y
    val current = (selection as? Selection.Object)?.index
    val picked = HitTest.pick(doc.objects, p, 6 * density / view.s, current, again)
    if (picked != null) {
        act.select(Selection.Object(picked))
        return
    }
    // The camera frame is selected by a tap near its outline (only when the scene has one).
    if (doc.camera.present) {
        val f = doc.frame
        val local = Pt(abs(p.x - f.x), abs(p.y - f.y))
        val tol = 16 * density / view.s
        val nearX = abs(local.x - f.w / 2) <= tol && local.y <= f.h / 2 + tol
        val nearY = abs(local.y - f.h / 2) <= tol && local.x <= f.w / 2 + tol
        if (nearX || nearY) {
            act.select(Selection.Camera)
            return
        }
    }
    act.select(null)
}

/**
 * The collision outline of the selected physics object (docs/collision-editor.md §6): a thin
 * dashed line around every piece, in the object's frame placed at [box] (position, rotation).
 */
private fun DrawScope.drawOutline(o: CollisionOutline, box: Box, sp: (Pt) -> Offset, scale: Double, dp: Float, color: Color) {
    val center = Pt(box.x, box.y)
    fun at(x: Double, y: Double) = sp(center + Rot.toWorld(Pt(x, y), box.rotation))
    val stroke = Stroke(width = 1.5f * dp, pathEffect = PathEffect.dashPathEffect(floatArrayOf(5 * dp, 4 * dp)))
    val c = color.copy(alpha = 0.9f)
    for (piece in o.pieces) {
        val path = Path()
        piece.forEachIndexed { i, p ->
            val q = at(p.x, p.y)
            if (i == 0) path.moveTo(q.x, q.y) else path.lineTo(q.x, q.y)
        }
        path.close()
        drawPath(path, c, style = stroke)
    }
    for (circle in o.circles) {
        drawCircle(c, radius = (circle[2] * scale).toFloat(), center = at(circle[0], circle[1]), style = stroke)
    }
    for (cap in o.capsules) {
        // A capsule: its two end circles and the two side lines.
        val a = Pt(cap[0], cap[1])
        val b = Pt(cap[2], cap[3])
        val r = cap[4]
        val d = b - a
        val len = hypot(d.x, d.y)
        drawCircle(c, radius = (r * scale).toFloat(), center = at(a.x, a.y), style = stroke)
        drawCircle(c, radius = (r * scale).toFloat(), center = at(b.x, b.y), style = stroke)
        if (len > 1e-9) {
            val n = Pt(-d.y / len * r, d.x / len * r)
            drawLine(c, at(a.x + n.x, a.y + n.y), at(b.x + n.x, b.y + n.y), strokeWidth = 1.5f * dp)
            drawLine(c, at(a.x - n.x, a.y - n.y), at(b.x - n.x, b.y - n.y), strokeWidth = 1.5f * dp)
        }
    }
}

private fun DrawScope.drawHandle(at: Offset, dp: Float, fill: Color, ring: Color) {
    drawCircle(ring, radius = HANDLE_DOT_DP / 2 * dp + 1.5f * dp, center = at)
    drawCircle(fill, radius = HANDLE_DOT_DP / 2 * dp, center = at)
}

private fun DrawScope.drawSelection(
    o: SceneObject,
    box: Box,
    view: SceneView,
    w: Double,
    h: Double,
    sp: (Pt) -> Offset,
    dp: Float,
    primary: Color,
    surface: Color,
    measurer: androidx.compose.ui.text.TextMeasurer,
    labelStyle: TextStyle,
    labelColor: Color,
    labelBg: Color,
    density: Double,
) {
    val scale = view.s
    val outline = Path()
    if (box.circle) {
        val c = sp(Pt(box.x, box.y))
        drawCircle(surface, radius = (box.w / 2 * scale).toFloat(), center = c, style = Stroke(4f * dp))
        drawCircle(primary, radius = (box.w / 2 * scale).toFloat(), center = c, style = Stroke(2f * dp))
    } else {
        val corners = Handles.corners.map { sp(Handles.position(box, it)) }
        outline.moveTo(corners[0].x, corners[0].y)
        for (k in 1..3) outline.lineTo(corners[k].x, corners[k].y)
        outline.close()
        drawPath(outline, surface, style = Stroke(4f * dp))
        drawPath(outline, primary, style = Stroke(2f * dp))
    }
    if (o.canRotate) {
        val top = sp(Handles.position(box, Handle(0, 1)))
        val r = sp(Handles.rotationHandle(box, rotateDp(box, view, density) * density / scale))
        drawLine(primary, top, r, strokeWidth = 2f * dp)
        drawHandle(r, dp, primary, surface)
    }
    if (o.canResize) {
        for (ph in placedHandles(Handles.forMode(resizeMode(o)), box, view, w, h, density)) drawHandle(ph.screen, dp, primary, surface)
    }
    // The name under the box (class objects without a picture are just a faint box).
    val text = if (o.className != null) "${o.name} · ${o.className}" else o.name
    val layout = measurer.measure(text, labelStyle.copy(color = labelColor))
    val bottom = Handles.corners.map { sp(Handles.position(box, it)) }.maxOf { it.y }
    val center = sp(Pt(box.x, box.y))
    val at = Offset(center.x - layout.size.width / 2f, bottom + 18 * dp)
    drawRoundRect(
        labelBg,
        topLeft = at - Offset(6 * dp, 2 * dp),
        size = Size(layout.size.width + 12 * dp, layout.size.height + 4 * dp),
        cornerRadius = androidx.compose.ui.geometry.CornerRadius(6 * dp),
    )
    drawText(layout, topLeft = at)
}
