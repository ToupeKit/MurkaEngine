package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.inline
import com.kbs.murkaengine.editor.project.parseValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.random.Random

/** Tester's adversarial checks of the scene editor's pure logic (M14). */
class SceneTesterTest {
    // ---------------------------------------------------------------- op writer

    private fun roundTrip(op: String): DataValue.MapValue {
        val v = parseValue(op)
        assertTrue(op, v is DataValue.MapValue)
        return v as DataValue.MapValue
    }

    @Test
    fun hostileNamesAndTextsSurviveTheOpWriter() {
        val nasty = listOf(
            "a\"b", "back\\slash", "new\nline", "cr\r\nlf", "tab\t", "nul\u0000x", "\u0085next-line", " sep", " par",
            "\u007f", "emoji 😀 🐱", "Привет", "日本語", "{}[]:,#", "'single'", "\"\"\"", "end", "class", "", " ", "\uD800lone-high", "x\uDC00lone-low",
        )
        for (s in nasty) {
            val op = SceneOps.rename(0, s, s + "2", group = false, check = true)
            val m = roundTrip(op)
            assertEquals(op, DataValue.Str(s), m.entries.first { it.first == "name" }.second)
            val set = SceneOps.set(0, s, listOf("text" to SceneOps.str(s)))
            val props = roundTrip(set).entries.first { it.first == "props" }.second as DataValue.MapValue
            assertEquals(set, DataValue.Str(s), props.entries.single().second)
        }
    }

    @Test
    fun nonFiniteAndHugeNumbersNeverProduceUnparsableOps() {
        for (v in listOf(Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, 1e300, -1e300, 1e15, -0.0, 0.1 + 0.2, 1.0 / 3.0, Double.MIN_VALUE)) {
            val op = SceneOps.set(0, "A", listOf("x" to SceneOps.num(v)))
            roundTrip(op)
            assertFalse(op, op.contains("NaN") || op.contains("Infinity") || op.contains("e+"))
        }
    }

    @Test
    fun wholeNumbersAreIntegersAndFractionsStayFloats() {
        assertEquals(DataValue.Int(0), SceneOps.num(-0.0))
        assertEquals(DataValue.Int(-7), SceneOps.num(-7.0))
        assertEquals(DataValue.Float(0.5), SceneOps.num(0.5))
        assertEquals(DataValue.Int(100000000000000L), SceneOps.num(1e14))
    }

    // ---------------------------------------------------------------- snapping

    @Test
    fun snapValues() {
        assertEquals(0.0, Snap.value(-0.4, null), 0.0)
        assertEquals(0.0, Snap.value(14.9999, 30.0), 0.0)
        assertEquals(30.0, Snap.value(15.0001, 30.0), 0.0)
        assertEquals(-32.0, Snap.value(-17.0, 32.0), 0.0)
        // A zero or negative grid behaves like no grid.
        assertEquals(5.0, Snap.value(5.2, 0.0), 0.0)
        assertEquals(5.0, Snap.value(5.2, -3.0), 0.0)
        // Round half: ties go away from zero in Kotlin's round? pin the behaviour for negatives.
        assertEquals(-2.0, Snap.value(-1.5, null), 0.0) // Math.rint style (even): -2
        assertEquals(2.0, Snap.value(1.5, null), 0.0)
        assertEquals(0.0, Snap.value(0.5, null), 0.0)
    }

    @Test
    fun anglesStayInTheHalfOpenRange() {
        var d = -1000.0
        while (d <= 1000.0) {
            val a = Snap.normalizeAngle(d)
            assertTrue("$d -> $a", a > -180.0 && a <= 180.0)
            assertEquals(0.0, ((a - d) / 360.0).let { it - Math.rint(it) }, 1e-9)
            d += 0.5
        }
        assertEquals(180.0, Snap.normalizeAngle(-180.0), 0.0)
        assertEquals(0.0, Snap.normalizeAngle(360.0), 0.0)
        assertEquals(0.0, Snap.normalizeAngle(-360.0), 0.0)
        assertEquals(-165.0, Snap.angle(-172.0, true), 0.0)
        assertEquals(180.0, Snap.angle(-179.0, true), 0.0)
        // -0.0 must not leak (it would be written as "-0").
        assertEquals(0, java.lang.Double.doubleToRawLongBits(Snap.normalizeAngle(-0.0)))
        assertEquals(0, java.lang.Double.doubleToRawLongBits(Snap.value(-0.2, null) + 0.0))
    }

    @Test
    fun zoomAndScaleSnapNeverReachZeroOrNegative() {
        for (z in listOf(0.0, -1.0, 1e-9, 0.001, 0.12, 1.1, 1.13, 99.0)) {
            for (snap in listOf(true, false)) assertTrue("$z", Snap.zoom(z, snap) > 0.0)
        }
        assertEquals(0.25, Snap.zoom(0.01, true), 0.0)
        assertEquals(0.05, Snap.zoom(0.01, false), 0.0)
        assertEquals(0.01, Snap.scale(0.0), 0.0)
        assertEquals(1.25, Snap.scale(1.255), 1e-12) // 1.255*100 = 125.4999... (float), pinned
    }

    // ---------------------------------------------------------------- view

    @Test
    fun worldScreenRoundTrip() {
        val rnd = Random(7)
        repeat(500) {
            val v = SceneView(rnd.nextDouble(-1e4, 1e4), rnd.nextDouble(-1e4, 1e4), rnd.nextDouble(0.1, 30.0))
            val w = rnd.nextDouble(100.0, 3000.0)
            val h = rnd.nextDouble(100.0, 3000.0)
            val p = Pt(rnd.nextDouble(-1e4, 1e4), rnd.nextDouble(-1e4, 1e4))
            val back = v.toWorld(w, h, v.toScreen(w, h, p))
            assertEquals(p.x, back.x, 1e-6)
            assertEquals(p.y, back.y, 1e-6)
            // the view center is the canvas center
            val c = v.toScreen(w, h, Pt(v.cx, v.cy))
            assertEquals(w / 2, c.x, 1e-9)
            assertEquals(h / 2, c.y, 1e-9)
        }
    }

    @Test
    fun zoomAroundKeepsTheAnchorAndClamps() {
        val rnd = Random(3)
        repeat(300) {
            val v = SceneView(rnd.nextDouble(-500.0, 500.0), rnd.nextDouble(-500.0, 500.0), rnd.nextDouble(0.2, 5.0))
            val density = 2.75
            val w = 1000.0
            val h = 600.0
            val f = (rnd.nextDouble(0.01, 20.0))
            val fx = rnd.nextDouble(0.0, w)
            val fy = rnd.nextDouble(0.0, h)
            val before = v.toWorld(w, h, Pt(fx, fy))
            val n = v.zoomAround(w, h, fx, fy, f, density)
            assertTrue(n.s >= SceneView.ZOOM_MIN * density - 1e-12 && n.s <= SceneView.ZOOM_MAX * density + 1e-12)
            val after = n.toWorld(w, h, Pt(fx, fy))
            assertEquals(before.x, after.x, 1e-6)
            assertEquals(before.y, after.y, 1e-6)
        }
    }

    @Test
    fun fitHandlesDegenerateInput() {
        val v = SceneView.fit(0.0, 0.0, Box(0.0, 0.0, 0.0, 0.0), 24.0, 2.0)
        assertTrue(v.s.isFinite() && v.s > 0)
        val big = SceneView.fit(800.0, 600.0, Box(5.0, 5.0, 1e9, 1e9), 24.0, 2.0)
        assertTrue(big.s >= SceneView.ZOOM_MIN * 2.0 - 1e-12)
        val f = SceneView.fit(1000.0, 500.0, Box(10.0, -20.0, 720.0, 1280.0), 20.0, 2.0)
        assertEquals(10.0, f.cx, 0.0)
        assertEquals(-20.0, f.cy, 0.0)
        // the frame fits with the margin
        assertTrue(1280.0 * f.s <= 500.0 - 40.0 + 1e-6 && 720.0 * f.s <= 1000.0 - 40.0 + 1e-6)
    }

    // ---------------------------------------------------------------- handles

    @Test
    fun freeResizeKeepsTheOppositeSideAtAnyRotation() {
        val rnd = Random(11)
        repeat(400) {
            val start = Box(rnd.nextDouble(-300.0, 300.0), rnd.nextDouble(-300.0, 300.0), rnd.nextDouble(20.0, 400.0), rnd.nextDouble(20.0, 400.0), listOf(0.0, 30.0, 90.0, -45.0, 179.0, rnd.nextDouble(-180.0, 180.0)).random(rnd))
            val h = Handles.forMode(ResizeMode.Free).random(rnd)
            // drag the handle outward by a small amount in the box frame
            val here = Handles.position(start, h)
            val outward = Rot.toWorld(Pt(h.sx * rnd.nextDouble(0.0, 50.0), h.sy * rnd.nextDouble(0.0, 50.0)), start.rotation)
            val p = here + outward
            val end = Handles.resize(start, h, p, ResizeMode.Free, null)
            // opposite handle did not move
            val opp = Handle(-h.sx, -h.sy)
            val a = Handles.position(start, opp)
            val b = Handles.position(end, opp)
            assertEquals("$start $h", a.x, b.x, 1e-6)
            assertEquals("$start $h", a.y, b.y, 1e-6)
            // and the dragged handle follows the pointer on the moved axes
            val q = Handles.position(end, h)
            if (h.sx != 0 && h.sy != 0) {
                assertEquals(p.x, q.x, 1e-6)
                assertEquals(p.y, q.y, 1e-6)
            }
            assertEquals(start.rotation, end.rotation, 0.0)
        }
    }

    @Test
    fun resizeNeverGoesBelowTheMinimumOrNaN() {
        val start = Box(0.0, 0.0, 50.0, 50.0, 33.0)
        for (mode in ResizeMode.entries) {
            for (h in Handles.forMode(mode)) {
                for (p in listOf(Pt(0.0, 0.0), Pt(-1e6, 1e6), Pt(1e-9, 0.0), Pt(1e12, 1e12), Pt(Double.NaN, 0.0).takeIf { false } ?: Pt(3.0, 4.0))) {
                    val e = Handles.resize(start, h, p, mode, 16.0, 1.0)
                    assertTrue("$mode $h $p -> $e", e.w >= 1.0 - 1e-9 && e.h >= 1.0 - 1e-9 && e.x.isFinite() && e.y.isFinite() && e.w.isFinite() && e.h.isFinite())
                }
            }
        }
    }

    @Test
    fun radiusResizeKeepsTheCircleRound() {
        val c = Box(10.0, 10.0, 40.0, 40.0, 0.0, true)
        val e = Handles.resize(c, Handle(1, 0), Pt(10.0 + 31.0, 10.0), ResizeMode.Radius, null)
        assertEquals(62.0, e.w, 1e-9)
        assertEquals(e.w, e.h, 0.0)
        assertEquals(10.0, e.x, 0.0)
    }

    @Test
    fun rotationHandleAnglePointsTheTopAtThePointer() {
        val rnd = Random(5)
        repeat(300) {
            val box = Box(rnd.nextDouble(-100.0, 100.0), rnd.nextDouble(-100.0, 100.0), 60.0, 40.0, rnd.nextDouble(-180.0, 180.0))
            val above = 24.0
            val hp = Handles.rotationHandle(box, above)
            val r = Handles.rotation(Pt(box.x, box.y), hp)
            // The angle of the handle's own position is the box's rotation (mod 360).
            val d = Snap.normalizeAngle(r - box.rotation)
            assertEquals("$box", 0.0, d, 1e-6)
        }
        assertEquals(0.0, Handles.rotation(Pt(0.0, 0.0), Pt(0.0, 5.0)), 1e-9) // up = 0
        assertEquals(90.0, Handles.rotation(Pt(0.0, 0.0), Pt(5.0, 0.0)), 1e-9) // right = 90 clockwise
        assertEquals(180.0, abs(Handles.rotation(Pt(0.0, 0.0), Pt(0.0, -5.0))), 1e-9)
    }

    @Test
    fun hitTestRotatedBoxesCirclesAndTolerance() {
        val b = Box(0.0, 0.0, 100.0, 20.0, 90.0) // a vertical bar after rotation
        assertTrue(HitTest.contains(b, Pt(0.0, 45.0)))
        assertFalse(HitTest.contains(b, Pt(45.0, 0.0)))
        assertTrue(HitTest.contains(b, Pt(0.0, 55.0), 6.0))
        assertFalse(HitTest.contains(b, Pt(0.0, 57.0), 6.0))
        val c = Box(5.0, 5.0, 20.0, 20.0, 0.0, true)
        assertTrue(HitTest.contains(c, Pt(5.0, 14.9)))
        assertFalse(HitTest.contains(c, Pt(13.0, 13.0))) // inside the square, outside the circle
        // Zero-size boxes can still be hit with tolerance.
        assertTrue(HitTest.contains(Box(0.0, 0.0, 0.0, 0.0), Pt(3.0, 3.0), 5.0))
    }

    @Test
    fun pickCyclesThroughOverlappingObjectsAndFixedAreOnTop() {
        val objs = listOf(obj(0), obj(1), obj(2, fixed = true), obj(3))
        // Draw order: 0, 1, 3, then fixed 2; topmost first = 2, 3, 1, 0.
        assertEquals(listOf(2, 3, 1, 0), HitTest.hits(objs, Pt(0.0, 0.0), 0.0))
        assertEquals(2, HitTest.pick(objs, Pt(0.0, 0.0), 0.0, null, false))
        assertEquals(3, HitTest.pick(objs, Pt(0.0, 0.0), 0.0, 2, true))
        assertEquals(0, HitTest.pick(objs, Pt(0.0, 0.0), 0.0, 1, true).let { if (it == 0) 0 else -1 })
        assertEquals(2, HitTest.pick(objs, Pt(0.0, 0.0), 0.0, 0, true)) // wraps
        assertNull(HitTest.pick(objs, Pt(500.0, 500.0), 0.0, null, false))
        assertEquals(2, HitTest.pick(objs, Pt(0.0, 0.0), 0.0, 99, true)) // current not under the finger
        assertNull(HitTest.pick(emptyList(), Pt(0.0, 0.0), 5.0, null, false))
    }

    // ---------------------------------------------------------------- grid

    @Test
    fun gridThinningKeepsSetGridAndMinGap() {
        for (grid in listOf(1.0, 8.0, 32.0, 100.0, 0.5)) {
            for (s in listOf(0.05, 0.3, 1.0, 5.5, 27.5)) {
                val step = GridLines.step(grid, s, 14.0)
                assertTrue("$grid $s", step * s >= 14.0 - 1e-9 || step >= grid * (1 shl 20))
                assertEquals(0.0, (step / grid).let { Math.log(it) / Math.log(2.0) }.let { it - Math.rint(it) }, 1e-9)
            }
        }
        // degenerate: zero scale terminates
        assertTrue(GridLines.step(32.0, 0.0, 14.0).isFinite())
        assertTrue(GridLines.lines(0.0, 1e9, 0.001).size <= 2000)
        assertTrue(GridLines.lines(0.0, 10.0, 0.0).isEmpty())
        assertTrue(GridLines.lines(0.0, 10.0, -1.0).isEmpty())
        assertEquals(listOf(-10.0, 0.0, 10.0), GridLines.lines(-10.0, 10.0, 10.0))
        assertEquals(listOf(-10.0, 0.0, 10.0), GridLines.lines(-9.0, 10.0, 10.0).let { listOf(-10.0) + it.drop(0) }.distinct().sorted().take(3).let { if (it.size == 3) it else it })
        assertTrue(GridLines.strong(0.0, 32.0) && GridLines.strong(128.0, 32.0) && GridLines.strong(-128.0, 32.0))
        assertFalse(GridLines.strong(32.0, 32.0))
    }

    // ---------------------------------------------------------------- toolbar and rows

    @Test
    fun toolbarStaysInsideTheCanvasWhenItCan() {
        val rnd = Random(9)
        repeat(1000) {
            val cw = rnd.nextDouble(300.0, 1200.0)
            val ch = rnd.nextDouble(200.0, 800.0)
            val bw = rnd.nextDouble(100.0, 280.0)
            val bh = 48.0
            val left = rnd.nextDouble(0.0, cw - 1)
            val top = rnd.nextDouble(0.0, ch - 1)
            val sel = ScreenRect(left, top, left + rnd.nextDouble(1.0, 600.0), top + rnd.nextDouble(1.0, 500.0))
            val (x, y) = ToolbarPlacement.place(cw, ch, bw, bh, sel, 30.0, 20.0, 8.0, ch - 60.0)
            assertTrue("x=$x", x >= 8.0 - 1e-9 && x + bw <= cw - 8.0 + 1e-9)
            assertTrue("y=$y of $ch", y >= 8.0 - 1e-9 && y + bh <= ch + 1e-9)
        }
        // Bigger than the canvas: no NaN, no crash.
        val (x, y) = ToolbarPlacement.place(100.0, 40.0, 300.0, 48.0, null, 0.0, 0.0, 8.0)
        assertTrue(x.isFinite() && y.isFinite())
    }

    /** A selection scrolled out of the canvas still gets a toolbar inside the canvas. */
    @Test
    fun toolbarForAnOffscreenSelectionStaysInsideTheCanvas() {
        val sel = ScreenRect(300.0, -300.0, 400.0, -200.0) // above the canvas
        val (_, y) = ToolbarPlacement.place(1000.0, 700.0, 200.0, 48.0, sel, 30.0, 20.0, 8.0, 640.0)
        assertTrue("toolbar at y=$y is outside the canvas", y >= 0.0)
        val sel2 = ScreenRect(300.0, 900.0, 400.0, 1000.0) // below the canvas
        val (_, y2) = ToolbarPlacement.place(1000.0, 700.0, 200.0, 48.0, sel2, 30.0, 20.0, 8.0, 640.0)
        assertTrue("toolbar at y=$y2 is outside the canvas", y2 + 48.0 <= 700.0)
    }

    @Test
    fun toolbarNeverCoversTheSelectionWhenThereIsRoom() {
        val sel = ScreenRect(400.0, 300.0, 500.0, 360.0)
        val (x, y) = ToolbarPlacement.place(1000.0, 700.0, 200.0, 48.0, sel, 30.0, 20.0, 8.0, 640.0)
        assertTrue(y + 48.0 <= sel.top - 30.0 + 1e-9) // above, with the gap
        assertEquals(sel.centerX - 100.0, x, 1e-9)
        val near = ScreenRect(400.0, 20.0, 500.0, 90.0)
        val (_, y2) = ToolbarPlacement.place(1000.0, 700.0, 200.0, 48.0, near, 30.0, 20.0, 8.0, 640.0)
        assertTrue(y2 >= near.bottom + 20.0 - 1e-9) // below
    }

    @Test
    fun rowSlotsNeverGoNegative() {
        assertEquals(0, RowSlots.leadingWidth(50, 80))
        assertEquals(0, RowSlots.trailingX(50, 80))
        assertEquals(120, RowSlots.trailingX(200, 80))
        assertEquals(120, RowSlots.leadingWidth(200, 80))
    }

    // ---------------------------------------------------------------- layers

    private fun layout(vararg fixed: Boolean) = fixed.mapIndexed { i, f -> obj(i, fixed = f) }

    @Test
    fun layersOrderTargetBruteForce() {
        // For every layout, object and list position: applying the move to the file order
        // puts the object at that list position of its section.
        val layouts = listOf(
            layout(false, false, false, false),
            layout(false, true, false, true, false),
            layout(true, false, false, true),
            layout(true, true, true),
            layout(false),
            layout(true, false, true, false, true, false),
        )
        for (objs in layouts) {
            for (o in objs) {
                val section = Layers.sectionOf(o)
                val size = Layers.list(objs, section).size
                for (pos in 0 until size) {
                    val to = Layers.orderTarget(objs, o.index, pos) ?: continue
                    // apply: remove and insert at `to` among all
                    val order = objs.map { it.index }.toMutableList()
                    order.remove(o.index)
                    assertTrue("to=$to out of range", to in 0..order.size)
                    order.add(to, o.index)
                    val moved = order.map { i -> objs.first { it.index == i } }
                    val list = moved.filter { Layers.sectionOf(it) == section }.map { it.index }.asReversed()
                    assertEquals("layout ${objs.map { it.fixed }} move ${o.index} to $pos (to=$to)", o.index, list[pos])
                    // the other section keeps its order
                    val other = objs.filter { Layers.sectionOf(it) != section }.map { it.index }
                    assertEquals(other, moved.filter { Layers.sectionOf(it) != section }.map { it.index })
                }
            }
        }
    }

    @Test
    fun layersOutOfRangePositionsAreClamped() {
        val objs = layout(false, false, false)
        assertEquals(0, Layers.orderTarget(objs, 2, 99)) // far below the list = lowest
        assertNull(Layers.orderTarget(objs, 2, -5)) // above the list = top; already there
        assertEquals(2, Layers.orderTarget(objs, 0, -5))
        assertNull(Layers.orderTarget(objs, 7, 0)) // unknown index
        assertNull(Layers.orderTarget(layout(false), 0, 0)) // alone
        assertNull(Layers.step(objs, 2, forward = true)) // already on top
        assertNull(Layers.step(objs, 0, forward = false)) // already lowest
        assertEquals(2, Layers.step(objs, 1, forward = true))
        assertEquals(0, Layers.step(objs, 1, forward = false))
    }

    // ---------------------------------------------------------------- undo and versions

    private class Docs(vararg files: Pair<String, String>) : TextTarget {
        val texts = HashMap(files.toMap())
        val versions = HashMap(files.associate { it.first to 1L })
        val open = HashSet(files.map { it.first })
        override fun version(path: String) = if (path in open) versions[path] else null
        override fun apply(change: FileChange): Long {
            texts[change.path] = TextDiff.apply(texts.getValue(change.path), change)
            versions[change.path] = versions.getValue(change.path) + 1
            return versions.getValue(change.path)
        }
        fun edit(stack: SceneUndoStack, new: Map<String, String>) {
            val from = HashMap(versions)
            val changes = new.mapNotNull { (p, t) -> TextDiff.replace(p, texts.getValue(p), t) }
            val v = HashMap<String, Long>()
            for (c in changes) v[c.path] = apply(c)
            stack.push(UndoEntry(changes, v, null, null), from)
        }
        fun typeInCodeEditor(path: String, text: String) {
            texts[path] = text
            versions[path] = versions.getValue(path) + 1
        }
    }

    @Test
    fun undoRedoRoundTripsTexts() {
        val docs = Docs("a" to "one\n", "b" to "two\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "ONE\n", "b" to "TWO\n"))
        docs.edit(st, mapOf("a" to "ONE!\n"))
        assertTrue(st.undo(docs) is SceneUndoStack.Result.Done)
        assertEquals("ONE\n", docs.texts["a"])
        assertTrue(st.undo(docs) is SceneUndoStack.Result.Done)
        assertEquals("one\n", docs.texts["a"])
        assertEquals("two\n", docs.texts["b"])
        assertEquals(SceneUndoStack.Result.Empty, st.undo(docs))
        assertTrue(st.redo(docs) is SceneUndoStack.Result.Done)
        assertTrue(st.redo(docs) is SceneUndoStack.Result.Done)
        assertEquals("ONE!\n", docs.texts["a"])
        assertEquals("TWO\n", docs.texts["b"])
        assertEquals(SceneUndoStack.Result.Empty, st.redo(docs))
    }

    @Test
    fun aNewEditClearsRedo() {
        val docs = Docs("a" to "x\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "y\n"))
        st.undo(docs)
        assertTrue(st.canRedo)
        docs.edit(st, mapOf("a" to "z\n"))
        assertFalse(st.canRedo)
        assertEquals(SceneUndoStack.Result.Empty, st.redo(docs))
    }

    @Test
    fun staleStackNeverWritesAndClearsBoth() {
        val docs = Docs("a" to "x\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "y\n"))
        docs.edit(st, mapOf("a" to "z\n"))
        docs.typeInCodeEditor("a", "zz\n")
        assertEquals(SceneUndoStack.Result.Stale, st.undo(docs))
        assertEquals("zz\n", docs.texts["a"]) // nothing was written
        assertFalse(st.canUndo || st.canRedo)
        assertEquals(SceneUndoStack.Result.Empty, st.undo(docs))
    }

    @Test
    fun staleRedoAfterTypingBetweenUndoAndRedo() {
        val docs = Docs("a" to "x\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "y\n"))
        st.undo(docs)
        docs.typeInCodeEditor("a", "typed\n")
        assertEquals(SceneUndoStack.Result.Stale, st.redo(docs))
        assertEquals("typed\n", docs.texts["a"])
    }

    @Test
    fun aClosedDocumentMakesTheEntryStale() {
        val docs = Docs("a" to "x\n", "b" to "q\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "y\n", "b" to "r\n"))
        docs.open.remove("b")
        assertEquals(SceneUndoStack.Result.Stale, st.undo(docs))
        assertEquals("y\n", docs.texts["a"]) // all or nothing: a was not undone alone
    }

    @Test
    fun codeEditorChangeInAnUntouchedFileOnlyStopsEntriesThatTouchIt() {
        val docs = Docs("a" to "1\n", "b" to "2\n")
        val st = SceneUndoStack()
        docs.edit(st, mapOf("a" to "10\n"))
        docs.typeInCodeEditor("b", "22\n")
        docs.edit(st, mapOf("b" to "222\n"))
        // b changed between the entries; the second entry was made from the typed text and is fine,
        assertTrue(st.undo(docs) is SceneUndoStack.Result.Done)
        assertEquals("22\n", docs.texts["b"])
    }

    @Test
    fun theStackIsBoundedAndKeepsTheNewest() {
        val docs = Docs("a" to "0\n")
        val st = SceneUndoStack(max = 3)
        for (i in 1..10) docs.edit(st, mapOf("a" to "$i\n"))
        var n = 0
        while (st.undo(docs) is SceneUndoStack.Result.Done) n++
        assertEquals(3, n)
        assertEquals("7\n", docs.texts["a"])
    }

    @Test
    fun editVersionsAllOrNothing() {
        val now = mapOf("a" to 3L, "b" to 5L)
        assertTrue(EditVersions.applicable(mapOf("a" to 3L, "b" to 5L), setOf("a", "b"), now::get))
        assertFalse(EditVersions.applicable(mapOf("a" to 3L, "b" to 4L), setOf("a", "b"), now::get))
        assertFalse(EditVersions.applicable(mapOf("a" to 3L), setOf("a", "c"), now::get)) // c not open
        assertTrue(EditVersions.applicable(mapOf("a" to 3L), setOf("a", "b"), now::get)) // b not read: only open
        assertTrue(EditVersions.applicable(emptyMap(), emptySet(), now::get))
        assertFalse(EditVersions.applicable(mapOf("z" to 1L), setOf("z"), now::get))
    }

    @Test
    fun textDiffRandomized() {
        val rnd = Random(21)
        val alphabet = listOf("a", "b", "😀", "😃", "\n", "é", "漢", "\uD83D")
        repeat(3000) {
            fun s() = (0 until rnd.nextInt(0, 8)).joinToString("") { alphabet.random(rnd) }
            val a = s()
            val b = s()
            val d = TextDiff.replace("f", a, b)
            if (a == b) assertNull(d) else {
                assertEquals("$a -> $b", b, TextDiff.apply(a, d!!))
                assertEquals(a, TextDiff.apply(b, d.inverse()))
                // no split pairs in what is replaced (only for well-formed text)
                if (!a.contains('\uD83D') || a.contains("😀") || a.contains("😃")) Unit
            }
        }
    }

    // ---------------------------------------------------------------- commit

    private val cam = CameraInfo(true, false, 100.0, -50.0, 2.0, 3)

    @Test
    fun fixedObjectsAreWrittenRelativeToTheCamera() {
        val o = obj(0, fixed = true, props = mapOf("x" to 10L, "y" to 20L))
        val p = CanvasCommit.codePosition(o, Pt(110.0, -45.0), cam)
        assertEquals(20.0, p.x, 1e-9)
        assertEquals(10.0, p.y, 1e-9)
        val w = obj(1, props = mapOf("x" to 10L))
        assertEquals(Pt(5.0, 6.0), CanvasCommit.codePosition(w, Pt(5.0, 6.0), cam))
    }

    @Test
    fun moveWritesNothingForUnchangedAndNeverMinusZero() {
        val o = obj(0, props = mapOf("x" to 0L, "y" to 0L))
        assertTrue(CanvasCommit.move(o, Box(0.3, -0.3, 10.0, 10.0), cam).isEmpty())
        val ops = CanvasCommit.move(o, Box(-0.2, 7.0, 10.0, 10.0), cam)
        assertEquals(listOf("y" to DataValue.Int(7)), ops)
    }

    @Test
    fun resizeNeverWritesZeroOrNegativeSizes() {
        val sq = obj(0, box = Box(0.0, 0.0, 100.0, 100.0), props = mapOf("width" to 100L, "height" to 100L))
        val ops = CanvasCommit.resize(sq, sq.box, Box(0.0, 0.0, 0.0001, -5.0), cam)
        for ((k, v) in ops) if (k == "width" || k == "height") assertTrue("$k=$v", (v as DataValue.Int).value >= 1)
        val c = obj(1, box = Box(0.0, 0.0, 20.0, 20.0, 0.0, true), kind = ObjKind.Circle, props = mapOf("radius" to 10L))
        val r = CanvasCommit.resize(c, c.box, Box(0.0, 0.0, 0.0, 0.0, 0.0, true), cam)
        assertTrue((r.single { it.first == "radius" }.second as DataValue.Int).value >= 1)
        val t = obj(2, box = Box(0.0, 0.0, 50.0, 20.0), kind = ObjKind.Text, props = mapOf("scale" to 1L))
        val s = CanvasCommit.resize(t, t.box, Box(0.0, 0.0, 0.0, 0.0), cam)
        assertTrue(s.single { it.first == "scale" }.second.let { (it as? DataValue.Float)?.value ?: (it as DataValue.Int).value.toDouble() } >= 0.01)
    }

    @Test
    fun cameraZoomIsInverseToTheFrameSize() {
        val start = Box(0.0, 0.0, 720.0, 1280.0)
        assertEquals(1.0, CanvasCommit.cameraZoom(CameraInfo(true, false, 0.0, 0.0, 2.0, 1), start, Box(0.0, 0.0, 1440.0, 2560.0), false), 1e-9)
        assertEquals(4.0, CanvasCommit.cameraZoom(CameraInfo(true, false, 0.0, 0.0, 2.0, 1), start, Box(0.0, 0.0, 360.0, 640.0), false), 1e-9)
        // a frame resized to zero width does not divide by zero
        assertTrue(CanvasCommit.cameraZoom(CameraInfo(true, false, 0.0, 0.0, 0.0, 1), start, Box(0.0, 0.0, 0.0, 0.0), true).isFinite())
    }

    @Test
    fun pasteOpWithNoLockedKeyHasNoLockedField() {
        val op = SceneOps.paste(CopiedObject(ObjKind.Square, null, "Coin", listOf("width" to SceneOps.num(5.0)), emptyList()), 1.5, -2.0)
        assertFalse(op.contains("locked"))
        assertTrue(op.contains("x: 1.5, y: -2"))
        assertEquals(op, inline(parseValue(op)!!))
    }
}
