package com.kbs.murkaengine.editor.scene

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

internal fun obj(
    index: Int,
    box: Box = Box(0.0, 0.0, 10.0, 10.0),
    kind: ObjKind = ObjKind.Square,
    name: String = "O$index",
    fixed: Boolean = false,
    fixedLocked: Boolean = false,
    props: Map<String, Any?> = emptyMap(),
    locked: Map<String, LockInfo> = emptyMap(),
    group: Int = 1,
    groupFirst: Boolean = true,
    base: String = kind.name,
    className: String? = null,
) = SceneObject(
    index, kind, className, base, name, true, index + 1, index + 1, index + 1, box, fixed, fixedLocked,
    group, groupFirst, props, locked, emptyList(),
)

class SceneGeometryTest {
    private val eps = 1e-9

    private fun assertPt(e: Pt, a: Pt, d: Double = 1e-6) {
        assertEquals(e.x, a.x, d)
        assertEquals(e.y, a.y, d)
    }

    @Test
    fun viewMapsWorldYUpToScreenYDown() {
        val v = SceneView(100.0, 50.0, 2.0)
        // The view center is the middle of the canvas.
        assertPt(Pt(400.0, 300.0), v.toScreen(800.0, 600.0, Pt(100.0, 50.0)))
        // World up is screen up (smaller y).
        assertPt(Pt(420.0, 280.0), v.toScreen(800.0, 600.0, Pt(110.0, 60.0)))
        for (p in listOf(Pt(0.0, 0.0), Pt(-123.5, 77.25), Pt(1e4, -1e4))) {
            assertPt(p, v.toWorld(800.0, 600.0, v.toScreen(800.0, 600.0, p)))
        }
        assertEquals(1.0, v.zoom(2.0), eps)
    }

    @Test
    fun panFollowsTheFinger() {
        val v = SceneView(0.0, 0.0, 2.0)
        val p = Pt(10.0, 20.0)
        val before = v.toScreen(800.0, 600.0, p)
        val moved = v.panBy(30.0, -40.0)
        val after = moved.toScreen(800.0, 600.0, p)
        assertPt(Pt(before.x + 30, before.y - 40), after)
    }

    @Test
    fun zoomKeepsTheFocusPointAndClamps() {
        val v = SceneView(10.0, 10.0, 1.0)
        val focus = Pt(600.0, 100.0)
        val world = v.toWorld(800.0, 600.0, focus)
        val z = v.zoomAround(800.0, 600.0, focus.x, focus.y, 2.0, 1.0)
        assertEquals(2.0, z.s, eps)
        assertPt(focus, z.toScreen(800.0, 600.0, world))
        assertEquals(SceneView.ZOOM_MAX, v.zoomAround(800.0, 600.0, 0.0, 0.0, 1e6, 1.0).s, eps)
        assertEquals(SceneView.ZOOM_MIN, v.zoomAround(800.0, 600.0, 0.0, 0.0, 1e-6, 1.0).s, eps)
    }

    @Test
    fun fitWithInsetsFillsTheSpaceBetweenThem() {
        // A 2340x750 canvas at density 3; insets of 56dp and 64dp are capped at 30% of the height.
        val frame = Box(0.0, 0.0, 1000.0, 400.0)
        val v = SceneView.fit(2340.0, 750.0, frame, 24.0, 3.0, top = 168.0, bottom = 192.0)
        val k = 0.3 * 750.0 / 360.0
        val top = 168.0 * k
        val bottom = 192.0 * k
        val a = v.toScreen(2340.0, 750.0, Pt(-500.0, 200.0))
        val z = v.toScreen(2340.0, 750.0, Pt(500.0, -200.0))
        assertEquals(top + 24.0, a.y, 1e-6)
        assertEquals(750.0 - bottom - 24.0, z.y, 1e-6)
        assertTrue("zoom ${v.zoom(3.0)}", v.zoom(3.0) > 0.35)
        // Small insets are used as they are.
        val w = SceneView.fit(2340.0, 750.0, frame, 0.0, 3.0, top = 60.0, bottom = 60.0)
        assertEquals(60.0, w.toScreen(2340.0, 750.0, Pt(0.0, 200.0)).y, 1e-6)
        assertEquals(690.0, w.toScreen(2340.0, 750.0, Pt(0.0, -200.0)).y, 1e-6)
    }

    @Test
    fun fitShowsTheWholeFrameCentered() {
        val frame = Box(100.0, -50.0, 1280.0, 720.0)
        val v = SceneView.fit(1000.0, 1000.0, frame, 20.0, 1.0)
        assertEquals(100.0, v.cx, eps)
        assertEquals(-50.0, v.cy, eps)
        // Width limits: (1000 - 2 * 20) / 1280.
        assertEquals(960.0 / 1280.0, v.s, 1e-9)
    }

    @Test
    fun snapping() {
        assertEquals(64.0, Snap.value(70.0, 32.0), eps)
        assertEquals(-32.0, Snap.value(-40.0, 32.0), eps)
        assertEquals(13.0, Snap.value(12.6, null), eps)
        assertEquals(45.0, Snap.angle(40.0, true), eps)
        assertEquals(41.0, Snap.angle(40.6, false), eps)
        assertEquals(180.0, Snap.normalizeAngle(-180.0), eps)
        assertEquals(-90.0, Snap.normalizeAngle(270.0), eps)
        assertEquals(10.0, Snap.normalizeAngle(730.0), eps)
        assertEquals(1.25, Snap.zoom(1.2, true), eps)
        assertEquals(0.25, Snap.zoom(0.01, true), eps)
        assertEquals(1.23, Snap.scale(1.234), eps)
        assertEquals(0.01, Snap.scale(0.0), eps)
    }

    @Test
    fun rotationIsClockwiseAndInvertible() {
        // Clockwise 90°: local "up" points to world right.
        assertPt(Pt(1.0, 0.0), Rot.toWorld(Pt(0.0, 1.0), 90.0))
        val p = Pt(3.0, -7.0)
        assertPt(p, Rot.toLocal(Rot.toWorld(p, 33.0), 33.0))
    }

    @Test
    fun hitTestHonoursRotationCirclesAndDrawOrder() {
        val long = Box(0.0, 0.0, 100.0, 10.0, rotation = 90.0)
        assertTrue(HitTest.contains(long, Pt(0.0, 40.0)))
        assertFalse(HitTest.contains(long, Pt(40.0, 0.0)))
        val circle = Box(0.0, 0.0, 20.0, 20.0, circle = true)
        assertFalse(HitTest.contains(circle, Pt(9.0, 9.0)))
        assertTrue(HitTest.contains(circle, Pt(9.0, 9.0), tolerance = 4.0))

        // A fixed object is drawn above later non-fixed ones.
        val objects = listOf(obj(0, fixed = true), obj(1), obj(2))
        assertEquals(listOf(1, 2, 0), HitTest.drawOrder(objects))
        assertEquals(listOf(0, 2, 1), HitTest.hits(objects, Pt(0.0, 0.0), 0.0))
        assertEquals(0, HitTest.pick(objects, Pt(0.0, 0.0), 0.0, null, false))
        // A second tap at the same spot cycles down, then wraps.
        assertEquals(2, HitTest.pick(objects, Pt(0.0, 0.0), 0.0, 0, true))
        assertEquals(1, HitTest.pick(objects, Pt(0.0, 0.0), 0.0, 2, true))
        assertEquals(0, HitTest.pick(objects, Pt(0.0, 0.0), 0.0, 1, true))
        assertNull(HitTest.pick(objects, Pt(100.0, 100.0), 0.0, 0, true))
    }

    @Test
    fun freeResizeKeepsTheOppositeCorner() {
        val start = Box(0.0, 0.0, 100.0, 50.0)
        val b = Handles.resize(start, Handle(1, 1), Pt(70.0, 45.0), ResizeMode.Free, null)
        // The bottom-left corner (-50, -25) stays.
        assertEquals(120.0, b.w, eps)
        assertEquals(70.0, b.h, eps)
        assertPt(Pt(10.0, 10.0), Pt(b.x, b.y))
        // An edge changes one axis only.
        val e = Handles.resize(start, Handle(0, 1), Pt(999.0, 35.0), ResizeMode.Free, null)
        assertEquals(100.0, e.w, eps)
        assertEquals(60.0, e.h, eps)
        // Never below the minimum, even when dragged past the opposite side.
        val tiny = Handles.resize(start, Handle(1, 0), Pt(-500.0, 0.0), ResizeMode.Free, null)
        assertEquals(1.0, tiny.w, eps)
    }

    @Test
    fun resizeSnapsTheMovedEdgeToTheGrid() {
        val start = Box(0.0, 0.0, 100.0, 50.0)
        val b = Handles.resize(start, Handle(1, 0), Pt(70.0, 0.0), ResizeMode.Free, 32.0)
        // The right edge goes to 64, the left one stays at -50.
        assertEquals(114.0, b.w, eps)
        assertEquals(7.0, b.x, eps)
    }

    @Test
    fun rotatedResizeWorksInTheBoxFrame() {
        val start = Box(0.0, 0.0, 100.0, 50.0, rotation = 90.0)
        // Turned 90° clockwise: the box's local right is world down; the grid is ignored.
        val handle = Handles.position(start, Handle(1, 0))
        assertPt(Pt(0.0, -50.0), handle)
        val b = Handles.resize(start, Handle(1, 0), Pt(0.0, -70.0), ResizeMode.Free, 32.0)
        assertEquals(120.0, b.w, eps)
        assertPt(Pt(0.0, -10.0), Pt(b.x, b.y))
    }

    @Test
    fun aspectAndTextScaleKeepTheRatio() {
        val start = Box(0.0, 0.0, 100.0, 50.0)
        val a = Handles.resize(start, Handle(1, 1), Pt(150.0, 75.0), ResizeMode.Aspect, null)
        assertEquals(2.0, a.w / a.h, 1e-9)
        assertEquals(200.0, a.w, 1e-6)
        val t = Handles.resize(start, Handle(1, 1), Pt(100.0, 10.0), ResizeMode.TextScale, null)
        assertEquals(2.0, t.w / t.h, 1e-9)
        assertPt(Pt(0.0, 0.0), Pt(t.x, t.y))
        val r = Handles.resize(Box(5.0, 5.0, 20.0, 20.0, circle = true), Handle(1, 0), Pt(35.0, 5.0), ResizeMode.Radius, null)
        assertEquals(60.0, r.w, eps)
        assertPt(Pt(5.0, 5.0), Pt(r.x, r.y))
    }

    @Test
    fun centeredResizeKeepsTheCenter() {
        val start = Box(10.0, 10.0, 100.0, 50.0)
        val b = Handles.resize(start, Handle(1, 0), Pt(80.0, 10.0), ResizeMode.Free, null, centered = true)
        assertEquals(140.0, b.w, eps)
        assertPt(Pt(10.0, 10.0), Pt(b.x, b.y))
    }

    @Test
    fun rotationHandleAngle() {
        assertEquals(0.0, Handles.rotation(Pt(0.0, 0.0), Pt(0.0, 10.0)), eps)
        assertEquals(90.0, Handles.rotation(Pt(0.0, 0.0), Pt(10.0, 0.0)), eps)
        assertEquals(-90.0, Handles.rotation(Pt(0.0, 0.0), Pt(-10.0, 0.0)), eps)
    }

    @Test
    fun gridLines() {
        // At a small scale, every other line is skipped until they are far enough apart.
        assertEquals(64.0, GridLines.step(32.0, 0.25, 10.0), eps)
        assertEquals(32.0, GridLines.step(32.0, 1.0, 10.0), eps)
        // From the grid line at or before the start (one may be just outside).
        assertEquals(listOf(-96.0, -64.0, -32.0, 0.0, 32.0), GridLines.lines(-70.0, 40.0, 32.0))
        assertTrue(GridLines.strong(0.0, 32.0))
        assertTrue(GridLines.strong(-128.0, 32.0))
        assertFalse(GridLines.strong(32.0, 32.0))
        assertEquals(5, GridLines.lines(0.0, 1e9, 1.0, max = 5).size)
    }

    @Test
    fun denseGridsSkipLinesAtLowZoom() {
        // 26% at density 3: s = 0.78; a 32 px grid would be 8 dp apart, so every 2nd line
        // is drawn (16.6 dp) to stay at or above 14 dp.
        val density = 3.0
        val s = 0.26 * density
        val step = GridLines.step(32.0, s, 14.0 * density)
        assertEquals(64.0, step, 1e-9)
        assertTrue(step * s / density >= 14.0)
        // At 100% the set grid is drawn as is.
        assertEquals(32.0, GridLines.step(32.0, density, 14.0 * density), 1e-9)
    }
}
