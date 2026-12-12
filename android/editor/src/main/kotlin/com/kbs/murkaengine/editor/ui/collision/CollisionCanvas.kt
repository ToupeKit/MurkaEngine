package com.kbs.murkaengine.editor.ui.collision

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
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import com.kbs.murkaengine.editor.collision.CollisionSelection
import com.kbs.murkaengine.editor.collision.McolAnalysis
import com.kbs.murkaengine.editor.collision.McolEdit
import com.kbs.murkaengine.editor.collision.McolHit
import com.kbs.murkaengine.editor.collision.McolModel
import com.kbs.murkaengine.editor.collision.McolShape
import com.kbs.murkaengine.editor.collision.McolShapes
import com.kbs.murkaengine.editor.collision.McolSnap
import com.kbs.murkaengine.editor.collision.McolTarget
import com.kbs.murkaengine.editor.collision.PolygonDraft
import com.kbs.murkaengine.editor.collision.ShapeKind
import com.kbs.murkaengine.editor.scene.GridLines
import com.kbs.murkaengine.editor.scene.Handle
import com.kbs.murkaengine.editor.scene.Handles
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.ui.scene.GRID_MIN_GAP_DP
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Zoom limits of the collision editor (§5.3): 100 % = one picture pixel per dp. */
const val COLLISION_ZOOM_MIN = 0.1
const val COLLISION_ZOOM_MAX = 64.0

/** What the canvas asks the screen to do. */
interface CollisionCanvasActions {
    fun view(v: SceneView)
    fun select(s: CollisionSelection?)
    /** A drag in progress (null: it ended without a change). */
    fun live(m: McolModel?, sel: CollisionSelection?)
    /** A drag ended: write [m] (one undo step). */
    fun commit(m: McolModel, sel: CollisionSelection?)
    /** A tap while a polygon is drawn: [p] snapped; [onFirst] when it hit the first point. */
    fun draftTap(p: Pt, onFirst: Boolean)
}

/** Everything the canvas draws (one value, so the gesture code reads the latest). */
data class CollisionCanvasModel(
    val model: McolModel,
    val selection: CollisionSelection?,
    val analysis: McolAnalysis,
    val picture: ImageBitmap?,
    val showGrid: Boolean,
    val gridSize: Int,
    val grid: Double?,
    val showPieces: Boolean,
    val draft: PolygonDraft?,
    /** The outlines Auto would make (preview while its sheet is open), file units. */
    val preview: List<List<Pt>>?,
)

private const val POINT_DP = 10f
private const val HANDLE_DP = 12f

/**
 * The collision editor's canvas (docs/collision-editor.md §5.2–§5.3): checkerboard, picture,
 * grid, size box, shapes, pieces, problems and handles, and every gesture.
 */
@Composable
fun CollisionCanvas(c: CollisionCanvasModel, view: SceneView, actions: CollisionCanvasActions, modifier: Modifier = Modifier) {
    val density = LocalDensity.current.density.toDouble()
    val colors = MaterialTheme.colorScheme
    val latest by rememberUpdatedState(c)
    val latestView by rememberUpdatedState(view)
    val latestActions by rememberUpdatedState(actions)
    val lastTap = remember { floatArrayOf(Float.NaN, Float.NaN) }
    val light = colors.surfaceContainerHighest
    val dark = colors.surfaceContainerLow
    val checker = remember(light, dark, density) { checkerBrush(light, dark, (8 * density).roundToInt().coerceAtLeast(2)) }

    Canvas(
        modifier
            .fillMaxSize()
            .pointerInput(Unit) {
                val slop = viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val cm = latest
                    val v0 = latestView
                    val act = latestActions
                    val w = size.width.toDouble()
                    val h = size.height.toDouble()
                    val start = down.position
                    val startPt = Pt(start.x.toDouble(), start.y.toDouble())
                    val startWorld = v0.toWorld(w, h, startPt)
                    val target = if (cm.draft != null) McolTarget.Empty else McolHit.target(cm.model, cm.selection, v0, w, h, startPt, density)
                    var dragging = false
                    var pinching = false
                    var liveModel: McolModel? = null
                    var liveSel: CollisionSelection? = cm.selection
                    var view = v0
                    var lastCentroid = Offset.Zero
                    var lastSpan = 0f
                    while (true) {
                        val event = awaitPointerEvent()
                        val pressed = event.changes.filter { it.pressed }
                        if (pressed.isEmpty()) {
                            if (!pinching) {
                                if (dragging) {
                                    val m = liveModel
                                    if (m != null && m != cm.model) act.commit(m, liveSel) else act.live(null, null)
                                } else {
                                    tap(cm, v0, w, h, start, target, density, lastTap, slop, act)
                                }
                            }
                            break
                        }
                        if (pressed.size >= 2) {
                            val cen = centroid(pressed)
                            val span = span(pressed, cen)
                            if (!pinching) {
                                pinching = true
                                // A pinch cancels a one-finger drag.
                                if (liveModel != null) act.live(null, null)
                                liveModel = null
                            } else if (lastSpan > 0f && span > 0f) {
                                view = view.zoomAround(
                                    w, h, cen.x.toDouble(), cen.y.toDouble(), (span / lastSpan).toDouble(), density,
                                    COLLISION_ZOOM_MIN, COLLISION_ZOOM_MAX,
                                ).panBy((cen.x - lastCentroid.x).toDouble(), (cen.y - lastCentroid.y).toDouble())
                                act.view(view)
                            }
                            lastCentroid = cen
                            lastSpan = span
                            pressed.forEach(PointerInputChange::consume)
                            continue
                        }
                        if (pinching) continue
                        val ch = pressed[0]
                        val pos = ch.position
                        if (!dragging && (pos - start).getDistance() > slop) dragging = true
                        if (!dragging) continue
                        ch.consume()
                        val p = view.toWorld(w, h, Pt(pos.x.toDouble(), pos.y.toDouble()))
                        val m0 = cm.model
                        val grid = cm.grid
                        when (target) {
                            McolTarget.Empty -> {
                                view = v0.panBy((pos.x - start.x).toDouble(), (pos.y - start.y).toDouble())
                                act.view(view)
                            }
                            is McolTarget.Point -> {
                                val orig = m0.shapes[target.shape].points[target.point]
                                val np = McolSnap.point(orig + (p - startWorld), grid)
                                liveModel = McolEdit.movePoint(m0, target.shape, target.point, np)
                                liveSel = CollisionSelection(target.shape, target.point)
                            }
                            is McolTarget.Ghost -> {
                                val s = m0.shapes[target.shape]
                                val g = McolShapes.ghosts(s)[target.edge]
                                val np = McolSnap.point(g + (p - startWorld), grid)
                                val (m, at) = McolEdit.insertPoint(m0, target.shape, target.edge, np)
                                liveModel = m
                                liveSel = CollisionSelection(target.shape, at)
                            }
                            is McolTarget.BoxHandle -> {
                                val s = m0.shapes[target.shape]
                                liveModel = McolEdit.setShape(m0, target.shape, McolEdit.resizeBox(s, target.handle, p + target.grab, grid))
                                liveSel = CollisionSelection(target.shape)
                            }
                            is McolTarget.Rotate -> {
                                val s = m0.shapes[target.shape]
                                liveModel = McolEdit.setShape(m0, target.shape, McolEdit.rotateBox(s, p, snap = true))
                                liveSel = CollisionSelection(target.shape)
                            }
                            is McolTarget.Radius -> {
                                val s = m0.shapes[target.shape]
                                liveModel = McolEdit.setShape(m0, target.shape, McolEdit.radius(s, p + target.grab, grid))
                                liveSel = CollisionSelection(target.shape)
                            }
                            is McolTarget.Inside -> {
                                val dx = McolSnap.value(p.x - startWorld.x, grid)
                                val dy = McolSnap.value(p.y - startWorld.y, grid)
                                liveModel = McolEdit.moveShape(m0, target.shape, dx, dy)
                                liveSel = CollisionSelection(target.shape)
                            }
                        }
                        if (liveModel != null) act.live(liveModel, liveSel)
                    }
                }
            },
    ) {
        val w = size.width.toDouble()
        val h = size.height.toDouble()
        val dp = density.toFloat()
        fun sp(p: Pt): Offset {
            val s = view.toScreen(w, h, p)
            return Offset(s.x.toFloat(), s.y.toFloat())
        }
        val m = c.model
        val tl = sp(Pt(-m.width / 2, m.height / 2))
        val br = sp(Pt(m.width / 2, -m.height / 2))
        val pictureRect = Rect(tl, br)

        // Checkerboard (transparency) and the picture, stretched over the size box like the game.
        drawRect(checker, pictureRect.topLeft, pictureRect.size)
        c.picture?.let { img ->
            val pixelsPerDp = (pictureRect.width / img.width) / dp
            drawImage(
                img,
                srcOffset = IntOffset.Zero,
                srcSize = IntSize(img.width, img.height),
                dstOffset = IntOffset(tl.x.roundToInt(), tl.y.roundToInt()),
                dstSize = IntSize(max(1, (br.x - tl.x).roundToInt()), max(1, (br.y - tl.y).roundToInt())),
                filterQuality = if (pixelsPerDp >= 4f) FilterQuality.None else FilterQuality.Low,
            )
        }

        // The grid over the picture (thinned to ≥ 14 dp), axes marked.
        if (c.showGrid) {
            val step = GridLines.step(c.gridSize.toDouble(), view.s, GRID_MIN_GAP_DP * density)
            val line = colors.onSurface.copy(alpha = 0.3f)
            clipRect(pictureRect.left, pictureRect.top, pictureRect.right, pictureRect.bottom) {
                val x0 = max(-m.width / 2, view.toWorld(w, h, Pt(0.0, 0.0)).x)
                val x1 = min(m.width / 2, view.toWorld(w, h, Pt(w, 0.0)).x)
                val y0 = max(-m.height / 2, view.toWorld(w, h, Pt(0.0, h)).y)
                val y1 = min(m.height / 2, view.toWorld(w, h, Pt(0.0, 0.0)).y)
                for (x in GridLines.lines(x0, x1, step)) {
                    val sx = sp(Pt(x, 0.0)).x
                    drawLine(line, Offset(sx, pictureRect.top), Offset(sx, pictureRect.bottom), strokeWidth = 1f)
                }
                for (y in GridLines.lines(y0, y1, step)) {
                    val sy = sp(Pt(0.0, y)).y
                    drawLine(line, Offset(pictureRect.left, sy), Offset(pictureRect.right, sy), strokeWidth = 1f)
                }
            }
            val axis = colors.primary.copy(alpha = 0.6f)
            val o = sp(Pt(0.0, 0.0))
            drawLine(axis, Offset(o.x, pictureRect.top), Offset(o.x, pictureRect.bottom), strokeWidth = 1.5f * dp)
            drawLine(axis, Offset(pictureRect.left, o.y), Offset(pictureRect.right, o.y), strokeWidth = 1.5f * dp)
        }

        // The size box, dashed.
        drawRect(
            colors.onSurfaceVariant,
            pictureRect.topLeft,
            pictureRect.size,
            style = Stroke(width = 1.5f * dp, pathEffect = PathEffect.dashPathEffect(floatArrayOf(8 * dp, 6 * dp))),
        )

        // Shapes; with Pieces on, the convex pieces each get a tint.
        val errorShapes = c.analysis.problems.filter { it.error }.map { it.shape }.toSet()
        val primary = colors.primary
        val error = colors.error
        if (c.showPieces) {
            c.analysis.pieces.forEachIndexed { i, piece ->
                val tint = Color.hsv((i * 47f) % 360f, 0.55f, 0.85f)
                piece.polygon?.let { poly ->
                    val path = polyPath(poly, ::sp)
                    drawPath(path, tint.copy(alpha = 0.35f))
                    drawPath(path, tint, style = Stroke(1f * dp))
                }
                piece.circle?.let { cc ->
                    drawCircle(tint.copy(alpha = 0.35f), (cc[2] * view.s).toFloat(), sp(Pt(cc[0], cc[1])))
                }
                piece.capsule?.let { (a, b, r) ->
                    drawLine(tint.copy(alpha = 0.35f), sp(a), sp(b), strokeWidth = (2 * r * view.s).toFloat(), cap = androidx.compose.ui.graphics.StrokeCap.Round)
                }
            }
        }
        m.shapes.forEachIndexed { i, s ->
            val color = if (i in errorShapes) error else primary
            drawShape(s, ::sp, view.s, if (c.showPieces) Color.Transparent else color.copy(alpha = 0.25f), color, if (c.selection?.shape == i) 2.5f * dp else 2f * dp)
        }
        // Points of every polygon; the selected shape's on top.
        m.shapes.forEachIndexed { i, s ->
            if (i == c.selection?.shape) return@forEachIndexed
            val color = if (i in errorShapes) error else primary
            for (p in s.points) drawDot(sp(p), POINT_DP * dp, color, colors.surface)
        }

        // The selection: points, ghosts and handles.
        val sel = c.selection?.let { si -> m.shapes.getOrNull(si.shape)?.let { si to it } }
        if (sel != null && c.draft == null) {
            val (si, s) = sel
            val color = if (si.shape in errorShapes) error else primary
            s.points.forEachIndexed { k, p ->
                if (k == si.point) {
                    drawCircle(colors.surface, (POINT_DP + 6) / 2 * dp + 2 * dp, sp(p))
                    drawCircle(colors.tertiary, (POINT_DP + 6) / 2 * dp, sp(p))
                } else {
                    drawDot(sp(p), POINT_DP * dp, color, colors.surface)
                }
            }
            for ((_, g) in McolHit.ghosts(s, view, density)) drawGhost(sp(g), dp, color, colors.surface)
            when {
                s.boxed -> {
                    val box = McolShapes.box(s)
                    val top = sp(Handles.position(box, Handle(0, 1)))
                    val r = sp(McolHit.rotateHandle(box, view, density))
                    drawLine(color, top, r, strokeWidth = 2f * dp)
                    drawDot(r, HANDLE_DP * dp, color, colors.surface)
                    for (ph in McolHit.boxHandles(box, view, w, h, density)) {
                        drawDot(Offset(ph.screen.x.toFloat(), ph.screen.y.toFloat()), HANDLE_DP * dp, color, colors.surface)
                    }
                }
                s.kind == ShapeKind.Circle -> drawDot(sp(McolHit.radiusHandle(s)), HANDLE_DP * dp, color, colors.surface)
                else -> Unit
            }
        }

        // Problem marks.
        for (pr in c.analysis.problems) {
            val at = pr.at ?: continue
            val q = sp(at)
            val col = if (pr.error) error else colors.tertiary
            drawCircle(col, 7 * dp, q, style = Stroke(2.5f * dp))
            drawLine(col, q + Offset(-4 * dp, -4 * dp), q + Offset(4 * dp, 4 * dp), strokeWidth = 2f * dp)
            drawLine(col, q + Offset(-4 * dp, 4 * dp), q + Offset(4 * dp, -4 * dp), strokeWidth = 2f * dp)
        }

        // Auto's preview.
        c.preview?.let { outlines ->
            val stroke = Stroke(width = 2f * dp, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6 * dp, 4 * dp)))
            for (o in outlines) {
                val path = polyPath(o, ::sp)
                drawPath(path, colors.tertiary.copy(alpha = 0.2f))
                drawPath(path, colors.tertiary, style = stroke)
            }
        }

        // The polygon being drawn.
        c.draft?.let { d ->
            if (d.points.size >= 2) {
                val path = Path()
                d.points.forEachIndexed { k, p ->
                    val q = sp(p)
                    if (k == 0) path.moveTo(q.x, q.y) else path.lineTo(q.x, q.y)
                }
                drawPath(path, colors.tertiary, style = Stroke(2f * dp))
            }
            d.points.forEachIndexed { k, p ->
                if (k == 0 && d.canFinish) drawCircle(colors.tertiary, (POINT_DP + 8) / 2 * dp, sp(p), style = Stroke(2f * dp))
                drawDot(sp(p), POINT_DP * dp, colors.tertiary, colors.surface)
            }
        }
    }
}

private fun checkerBrush(light: Color, dark: Color, cell: Int): ShaderBrush {
    val img = ImageBitmap(cell * 2, cell * 2)
    val canvas = androidx.compose.ui.graphics.Canvas(img)
    val paint = Paint()
    paint.color = light
    canvas.drawRect(0f, 0f, cell * 2f, cell * 2f, paint)
    paint.color = dark
    canvas.drawRect(0f, 0f, cell.toFloat(), cell.toFloat(), paint)
    canvas.drawRect(cell.toFloat(), cell.toFloat(), cell * 2f, cell * 2f, paint)
    return ShaderBrush(ImageShader(img, TileMode.Repeated, TileMode.Repeated))
}

private fun polyPath(points: List<Pt>, sp: (Pt) -> Offset): Path {
    val path = Path()
    points.forEachIndexed { k, p ->
        val q = sp(p)
        if (k == 0) path.moveTo(q.x, q.y) else path.lineTo(q.x, q.y)
    }
    path.close()
    return path
}

private fun DrawScope.drawShape(s: McolShape, sp: (Pt) -> Offset, scale: Double, fill: Color, line: Color, width: Float) {
    if (s.kind == ShapeKind.Circle) {
        val r = (s.r * scale).toFloat()
        drawCircle(fill, r, sp(Pt(s.x, s.y)))
        drawCircle(line, r, sp(Pt(s.x, s.y)), style = Stroke(width))
        return
    }
    val outline = McolShapes.outline(s)
    if (outline.size < 2) return
    val path = polyPath(outline, sp)
    drawPath(path, fill)
    drawPath(path, line, style = Stroke(width))
}

private fun DrawScope.drawDot(at: Offset, diameter: Float, fill: Color, ring: Color) {
    drawCircle(ring, diameter / 2 + 1.5f * density, at)
    drawCircle(fill, diameter / 2, at)
}

/** The "+" in the middle of an edge of the selected polygon. */
private fun DrawScope.drawGhost(at: Offset, dp: Float, color: Color, surface: Color) {
    drawCircle(surface, 8 * dp, at)
    drawCircle(color, 8 * dp, at, style = Stroke(1.5f * dp))
    drawLine(color, at + Offset(-4 * dp, 0f), at + Offset(4 * dp, 0f), strokeWidth = 1.5f * dp)
    drawLine(color, at + Offset(0f, -4 * dp), at + Offset(0f, 4 * dp), strokeWidth = 1.5f * dp)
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

private fun tap(
    c: CollisionCanvasModel,
    view: SceneView,
    w: Double,
    h: Double,
    at: Offset,
    target: McolTarget,
    density: Double,
    lastTap: FloatArray,
    slop: Float,
    act: CollisionCanvasActions,
) {
    val p = view.toWorld(w, h, Pt(at.x.toDouble(), at.y.toDouble()))
    c.draft?.let { d ->
        val first = d.points.firstOrNull()?.let { view.toScreen(w, h, it) }
        val onFirst = first != null && hypot(first.x - at.x, first.y - at.y) <= McolHit.TOUCH_DP * density
        act.draftTap(McolSnap.point(p, c.grid), onFirst)
        return
    }
    val again = !lastTap[0].isNaN() && hypot(at.x - lastTap[0], at.y - lastTap[1]) <= slop
    lastTap[0] = at.x
    lastTap[1] = at.y
    when (target) {
        is McolTarget.Point -> act.select(CollisionSelection(target.shape, target.point))
        // A tap on a handle or ghost keeps the selection.
        is McolTarget.Ghost, is McolTarget.BoxHandle, is McolTarget.Rotate, is McolTarget.Radius -> Unit
        else -> {
            val picked = McolHit.pick(c.model, p, c.selection?.shape, again)
            act.select(picked?.let { CollisionSelection(it) })
        }
    }
}
