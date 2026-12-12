package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.scene.Handle
import com.kbs.murkaengine.editor.scene.Pt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** M14.1 tester: adversarial tests of the pure logic of the collision editor. */
class CollisionTesterTest {
    private fun poly(vararg p: Pair<Double, Double>) = McolShape(ShapeKind.Polygon, points = p.map { Pt(it.first, it.second) })
    private fun tri() = poly(0.0 to 0.0, 10.0 to 0.0, 0.0 to 10.0)
    private fun model(vararg s: McolShape) = McolModel("pictures/cat.png", 64.0, 48.0, s.toList())

    // ---- point editing ------------------------------------------------------------------

    @Test
    fun editsWithBadIndicesDoNothingAndDoNotThrow() {
        val m = model(tri())
        for (i in listOf(-1, 1, 5, Int.MAX_VALUE, Int.MIN_VALUE)) {
            assertEquals(m, McolEdit.movePoint(m, i, 0, Pt(1.0, 1.0)))
            assertEquals(m, McolEdit.moveShape(m, i, 1.0, 1.0))
            assertEquals(m, McolEdit.delete(m, i))
            assertEquals(m, McolEdit.duplicate(m, i, 4.0))
            assertEquals(m, McolEdit.toFront(m, i))
            assertEquals(m, McolEdit.toBack(m, i))
            assertEquals(m, McolEdit.toPolygon(m, i))
            assertEquals(m, McolEdit.setShape(m, i, tri()))
            assertNull(McolEdit.deletePoint(m, i, 0))
            assertEquals(m to -1, McolEdit.insertPoint(m, i, 0, Pt(1.0, 1.0)))
        }
        for (p in listOf(-1, 3, 99, Int.MIN_VALUE)) {
            assertEquals(m, McolEdit.movePoint(m, 0, p, Pt(1.0, 1.0)))
        }
    }

    @Test
    fun insertPointClampsTheEdge() {
        val m = model(tri())
        val (a, ia) = McolEdit.insertPoint(m, 0, 2, Pt(5.0, 5.0)) // last edge: after last point
        assertEquals(3, ia)
        assertEquals(4, a.shapes[0].points.size)
        val (b, ib) = McolEdit.insertPoint(m, 0, -7, Pt(5.0, 5.0))
        assertEquals(0, ib)
        assertEquals(4, b.shapes[0].points.size)
        val (c, ic) = McolEdit.insertPoint(m, 0, 1000, Pt(5.0, 5.0))
        assertEquals(3, ic)
        assertEquals(Pt(5.0, 5.0), c.shapes[0].points[ic])
        // inserting into a circle (no points) must not throw
        val circle = model(McolShape(ShapeKind.Circle, r = 3.0))
        McolEdit.insertPoint(circle, 0, 0, Pt(1.0, 1.0))
    }

    @Test
    fun deletingPointsDownToThreeAndNoFurther() {
        var m = model(poly(0.0 to 0.0, 10.0 to 0.0, 10.0 to 10.0, 5.0 to 14.0, 0.0 to 10.0))
        m = McolEdit.deletePoint(m, 0, 3)!!
        m = McolEdit.deletePoint(m, 0, 0)!!
        assertEquals(3, m.shapes[0].points.size)
        assertNull(McolEdit.deletePoint(m, 0, 0))
        // original model is untouched (immutability for undo)
        val before = model(tri())
        McolEdit.movePoint(before, 0, 0, Pt(99.0, 99.0))
        assertEquals(Pt(0.0, 0.0), before.shapes[0].points[0])
    }

    @Test
    fun deletePointOfBoxShapeIsRefused() {
        val m = model(McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 10.0, h = 10.0))
        assertNull(McolEdit.deletePoint(m, 0, 0))
    }

    @Test
    fun duplicateMovesCopyAndKeepsTheOriginal() {
        val m = model(tri())
        val d = McolEdit.duplicate(m, 0, 4.0)
        assertEquals(2, d.shapes.size)
        assertEquals(tri(), d.shapes[0])
        assertEquals(Pt(4.0, -4.0), d.shapes[1].points[0])
        // duplicate of a circle
        val c = McolEdit.duplicate(model(McolShape(ShapeKind.Circle, x = 1.0, y = 1.0, r = 2.0)), 0, 4.0)
        assertEquals(5.0, c.shapes[1].x, 0.0)
        assertEquals(-3.0, c.shapes[1].y, 0.0)
    }

    @Test
    fun reorderingKeepsAllShapes() {
        val a = tri(); val b = McolShape(ShapeKind.Circle, r = 2.0); val c = McolShape(ShapeKind.Rect, w = 2.0, h = 2.0)
        val m = model(a, b, c)
        assertEquals(listOf(b, c, a), McolEdit.toFront(m, 0).shapes)
        assertEquals(listOf(c, a, b), McolEdit.toBack(m, 2).shapes)
        assertEquals(m, McolEdit.toFront(m, 2))
        assertEquals(m, McolEdit.toBack(m, 0))
    }

    // ---- capsule / box -> polygon -----------------------------------------------------------

    @Test
    fun capsuleToPolygonStaysInsideTheCapsuleAndHasSixteenPoints() {
        for (rot in listOf(0.0, 30.0, 90.0, -45.0, 180.0, 359.0)) {
            val cap = McolShape(ShapeKind.Capsule, x = 3.0, y = -2.0, w = 40.0, h = 12.0, rotation = rot)
            val m = McolEdit.toPolygon(model(cap), 0)
            val p = m.shapes[0]
            assertEquals(ShapeKind.Polygon, p.kind)
            assertEquals(16, p.points.size)
            for (pt in p.points) {
                // slack = rounding to 0.01
                assertTrue("$rot: $pt not in capsule", McolShapes.contains(cap.copy(w = cap.w + 0.1, h = cap.h + 0.1), pt))
            }
        }
    }

    @Test
    fun rectToPolygonIsAClosedFourPointRect() {
        val r = McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 10.0, h = 20.0, rotation = 90.0)
        val p = McolEdit.toPolygon(model(r), 0).shapes[0]
        assertEquals(4, p.points.size)
        val xs = p.points.map { it.x }
        val ys = p.points.map { it.y }
        assertEquals(20.0, xs.max() - xs.min(), 0.02)
        assertEquals(10.0, ys.max() - ys.min(), 0.02)
    }

    @Test
    fun toPolygonKeepsUnknownKeys() {
        val r = McolShape(ShapeKind.Rect, w = 10.0, h = 20.0, extra = "name: \"door\"")
        assertEquals("name: \"door\"", McolEdit.toPolygon(model(r), 0).shapes[0].extra)
    }

    // ---- handles ------------------------------------------------------------------------------

    @Test
    fun resizeNeverGoesBelowTheMinimumEvenWhenDraggedPastTheOtherSide() {
        val r = McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 20.0, h = 20.0)
        for (h in listOf(Handle(-1, -1), Handle(1, 1), Handle(1, 0), Handle(0, -1), Handle(-1, 1))) {
            for (target in listOf(Pt(500.0, 500.0), Pt(-500.0, -500.0), Pt(0.0, 0.0), Pt(10.0, 10.0), Pt(-10.0, -10.0))) {
                val s = McolEdit.resizeBox(r, h, target, 8.0)
                assertTrue("w ${s.w} for $h -> $target", s.w >= McolSnap.MIN_SIZE)
                assertTrue("h ${s.h} for $h -> $target", s.h >= McolSnap.MIN_SIZE)
                assertTrue(s.x.isFinite() && s.y.isFinite() && s.w.isFinite() && s.h.isFinite())
            }
        }
    }

    @Test
    fun resizeIgnoresNonFinitePointer() {
        val r = McolShape(ShapeKind.Rect, w = 20.0, h = 20.0)
        val s = McolEdit.resizeBox(r, Handle(1, 1), Pt(Double.NaN, 3.0), null)
        assertTrue("NaN leaked: $s", s.x.isFinite() && s.y.isFinite() && s.w.isFinite() && s.h.isFinite())
    }

    @Test
    fun numberFormatRoundsHalvesAwayFromZero() {
        // Rust rounds half away from zero (0.005 -> 0.01); kotlin.math.round is half-even.
        assertEquals("0.01", McolNumbers.format(0.005))
        assertEquals("-0.01", McolNumbers.format(-0.005))
        assertEquals("0.01", McolNumbers.format(0.0050000001))
    }

    @Test
    fun snapRoundsHalvesAwayFromZero() {
        // value(0.25, null) = round(0.5) -> 0.0 (half-even) but 0.5 expected; 1.25 -> 1.5 expected
        assertEquals(0.5, McolSnap.value(0.25, null), 0.0)
        assertEquals(1.5, McolSnap.value(1.25, null), 0.0)
        assertEquals(8.0, McolSnap.value(4.0, 8.0), 0.0)
    }

    @Test
    fun dotOnlyNamesAreRefused() {
        assertNull(CollisionFiles.pathForName(".."))
        assertNull(CollisionFiles.pathForName("."))
    }

    @Test
    fun longPictureNamesStayWithinTheFileNameLimit() {
        val pic = "pictures/" + "x".repeat(251) + ".png" // a legal 255-character file name
        val path = (CollisionFiles.target(pic, emptyMap()) as NewCollisionTarget.Create).path
        assertTrue("name too long: ${path.length}", path.removePrefix("collisions/").length <= 255)
    }

    @Test
    fun rotationSnapsAndNormalizes() {
        val r = McolShape(ShapeKind.Rect, w = 20.0, h = 20.0)
        // straight above the center = 0 degrees
        assertEquals(0.0, McolEdit.rotateBox(r, Pt(0.0, 10.0), true).rotation, 0.0)
        // to the right = 90 clockwise
        assertEquals(90.0, McolEdit.rotateBox(r, Pt(10.0, 0.0), true).rotation, 0.0)
        // to the left = -90 or 270, but a canonical value
        val left = McolEdit.rotateBox(r, Pt(-10.0, 0.0), true).rotation
        assertTrue("$left", left == 270.0 || left == -90.0)
        // snapping to 15 degrees
        assertEquals(30.0, McolEdit.rotateBox(r, Pt(10.0, 17.0), true).rotation, 0.0) // about 30.5 deg
        // at the exact center: no NaN
        val c = McolEdit.rotateBox(r, Pt(0.0, 0.0), false).rotation
        assertTrue(c.isFinite())
    }

    @Test
    fun radiusNeverBelowMinimum() {
        val c = McolShape(ShapeKind.Circle, x = 5.0, y = 5.0, r = 4.0)
        assertEquals(McolSnap.MIN_SIZE, McolEdit.radius(c, Pt(5.0, 5.0), 8.0).r, 0.0)
        assertEquals(8.0, McolEdit.radius(c, Pt(13.0, 5.0), 8.0).r, 0.0)
        assertEquals(5.0, McolEdit.radius(c, Pt(5.0, 10.0), null).r, 0.0)
    }

    @Test
    fun snapHandlesNegativeAndHugeValues() {
        assertEquals(-8.0, McolSnap.value(-7.0, 8.0), 0.0)
        assertEquals(0.0, McolSnap.value(-0.2, 8.0), 0.0) // -0.0 equals 0.0 in assertEquals(double,double,delta)
        assertEquals(-0.5, McolSnap.value(-0.3, null), 0.0)
        assertEquals(0.5, McolSnap.value(0.26, null), 0.0)
        assertEquals(1.0, McolSnap.size(-5.0, 1.0), 1.0) // min size either way, just finite
        assertTrue(McolSnap.value(1e300, 8.0).isFinite())
        // a zero or negative grid acts as no grid
        assertEquals(McolSnap.value(3.3, null), McolSnap.value(3.3, 0.0), 0.0)
        assertEquals(McolSnap.value(3.3, null), McolSnap.value(3.3, -4.0), 0.0)
    }

    // ---- scaling and traces ---------------------------------------------------------------------

    @Test
    fun scaleToZeroOrNegativeSizesStaysFinite() {
        val m = model(tri(), McolShape(ShapeKind.Circle, x = 1.0, y = 2.0, r = 3.0), McolShape(ShapeKind.Rect, x = 1.0, y = 1.0, w = 2.0, h = 2.0))
        for ((w, h) in listOf(0.0 to 0.0, -10.0 to 20.0, 1e9 to 1e-9, Double.NaN to 1.0)) {
            val s = McolEdit.scaleTo(m, w, h)
            for (sh in s.shapes) {
                val all = sh.points.flatMap { listOf(it.x, it.y) } + listOf(sh.x, sh.y, sh.w, sh.h, sh.r)
                // report instead of fail hard for NaN input; but zero/negative must stay finite
                if (!w.isNaN()) assertTrue("non finite for $w x $h: $sh", all.all { it.isFinite() })
            }
        }
    }

    @Test
    fun scaleByZeroLeavesShapesAtMinimumNotZero() {
        val m = model(McolShape(ShapeKind.Circle, r = 3.0), McolShape(ShapeKind.Rect, w = 2.0, h = 2.0))
        val s = McolEdit.scaleTo(m, 0.0, 0.0)
        assertTrue(s.shapes[0].r >= McolSnap.MIN_SIZE)
        assertTrue(s.shapes[1].w >= McolSnap.MIN_SIZE && s.shapes[1].h >= McolSnap.MIN_SIZE)
    }

    @Test
    fun traceAppliedToAnEmptyOrZeroSizedModel() {
        val m = McolModel(null, 64.0, 48.0, emptyList())
        val out = McolEdit.applyTrace(m, listOf(listOf(Pt(-10.0, -10.0), Pt(10.0, -10.0), Pt(0.0, 10.0))), 0.0, 0.0, replace = true)
        assertEquals(1, out.shapes.size)
        val noOutlines = McolEdit.applyTrace(model(tri()), emptyList(), 64.0, 48.0, replace = true)
        assertTrue("replace with nothing clears the shapes", noOutlines.shapes.isEmpty())
        val add = McolEdit.applyTrace(model(tri()), listOf(listOf(Pt(0.0, 0.0), Pt(1.0, 0.0), Pt(0.0, 1.0))), 64.0, 48.0, replace = false)
        assertEquals(2, add.shapes.size)
        val half = McolEdit.applyTrace(McolModel(null, 128.0, 96.0, emptyList()), listOf(listOf(Pt(10.0, 10.0), Pt(20.0, 10.0), Pt(10.0, 20.0))), 64.0, 48.0, true)
        assertEquals(Pt(20.0, 20.0), half.shapes[0].points[0])
    }

    // ---- polygon drawing --------------------------------------------------------------------------

    @Test
    fun polygonDraftEdgeCases() {
        var d = PolygonDraft()
        // tapping "first" with nothing drawn adds the point
        d = d.tap(Pt(0.0, 0.0), onFirst = true).first
        assertEquals(1, d.points.size)
        // duplicate tap in the same place is ignored
        assertEquals(d, d.tap(Pt(0.0, 0.0), false).first)
        // tapping the first point with fewer than 3 does not close and does not add
        val (d2, closed) = d.tap(Pt(0.0, 0.0), onFirst = true)
        assertFalse(closed)
        assertEquals(1, d2.points.size)
        d = d.tap(Pt(10.0, 0.0), false).first.tap(Pt(0.0, 10.0), false).first
        assertTrue(d.canFinish)
        assertTrue(d.tap(Pt(0.0, 0.0), true).second)
        // undo past the start
        assertEquals(PolygonDraft(), PolygonDraft().undo())
        assertEquals(0, d.undo().undo().undo().undo().points.size)
    }

    @Test
    fun polygonDraftAllowsRepeatedPointsAtNonAdjacentPlacesButKnowsTheCost() {
        // a, b, a: valid for the draft, the engine reports it as a problem later
        val d = PolygonDraft().tap(Pt(0.0, 0.0), false).first.tap(Pt(5.0, 0.0), false).first.tap(Pt(0.0, 0.0), false).first
        assertEquals(3, d.points.size)
    }

    // ---- names and clashes ---------------------------------------------------------------------------

    @Test
    fun manyClashingPicturesGetNumberedFiles() {
        val existing = linkedMapOf<String, String?>("collisions/cat.mcol" to "pictures/a/cat.png")
        for (n in 2..40) existing["collisions/cat_$n.mcol"] = "pictures/p$n/cat.png"
        assertEquals(NewCollisionTarget.Create("collisions/cat_41.mcol"), CollisionFiles.target("pictures/z/cat.png", existing))
        // the one made for the same picture is found even deep in the chain
        assertEquals(NewCollisionTarget.Open("collisions/cat_17.mcol"), CollisionFiles.target("pictures/p17/cat.png", existing))
    }

    @Test
    fun clashIgnoresCaseAndOpensTheExistingSpelling() {
        val existing = mapOf("collisions/CAT.MCOL" to "pictures/cat.png")
        assertEquals(NewCollisionTarget.Open("collisions/CAT.MCOL"), CollisionFiles.target("pictures/cat.png", existing))
        val other = mapOf("collisions/CAT.mcol" to "pictures/dog.png")
        assertEquals(NewCollisionTarget.Create("collisions/cat_2.mcol"), CollisionFiles.target("pictures/cat.png", other))
    }

    @Test
    fun picturesWithOddNamesGetUsableFileNames() {
        for (pic in listOf("pictures/cat.v2.png", "pictures/кот.png", "pictures/a b.png", "pictures/..png", "pictures/.png", "x", "", "pictures/💥.png", "pictures/a\\b.png")) {
            val t = CollisionFiles.target(pic, emptyMap())
            val path = (t as NewCollisionTarget.Create).path
            assertTrue("$pic -> $path", path.startsWith("collisions/") && path.endsWith(".mcol"))
            val name = path.removePrefix("collisions/")
            assertTrue("name length ${name.length} for $pic", name.length <= 255)
            assertFalse("$pic -> $path", name.contains('/') || name.contains('\\'))
        }
    }

    @Test
    fun differentPicturesNeverShareAFileAfterCleaning() {
        // "cat.v2.png" and "catv2.png" clean to the same base name
        val first = CollisionFiles.target("pictures/cat.v2.png", emptyMap()) as NewCollisionTarget.Create
        val second = CollisionFiles.target("pictures/catv2.png", mapOf(first.path to "pictures/cat.v2.png"))
        assertTrue("$second", second is NewCollisionTarget.Create && second.path != first.path)
    }

    @Test
    fun withoutAPictureTheLowestFreeNumberIsUsed() {
        val existing = (1..5).associate { "collisions/collision$it.mcol" to null }.toMutableMap<String, String?>()
        existing.remove("collisions/collision3.mcol")
        assertEquals(NewCollisionTarget.Create("collisions/collision3.mcol"), CollisionFiles.target(null, existing))
    }

    @Test
    fun typedNames() {
        assertEquals("collisions/cat.mcol", CollisionFiles.pathForName("cat"))
        assertEquals("collisions/cat.mcol", CollisionFiles.pathForName("cat.mcol"))
        assertEquals("collisions/cat.mcol.mcol", CollisionFiles.pathForName("cat.mcol.mcol").also { println(it) })
        assertNull(CollisionFiles.pathForName(".mcol"))
        assertNull(CollisionFiles.pathForName("   "))
        assertNull(CollisionFiles.pathForName("a\\b"))
        assertNull(CollisionFiles.pathForName("a\nb"))
        assertNull(CollisionFiles.pathForName("x".repeat(251))) // + ".mcol" = 256
        assertNotNull(CollisionFiles.pathForName("x".repeat(250)))
        assertNull(CollisionFiles.pathForName("\u0000"))
        // an uppercase extension typed by the user: the engine reads .mcol only, check the
        // result either lower-cases it or the engine accepts it (see the Rust test)
        val up = CollisionFiles.pathForName("CAT.MCOL")
        println("pathForName(CAT.MCOL) = $up")
        assertNotNull(up)
        assertEquals("cat", CollisionFiles.displayName("collisions/cat.mcol"))
        assertEquals("cat", CollisionFiles.displayName("cat.mcol"))
        assertEquals("", CollisionFiles.displayName("collisions/.mcol"))
    }

    @Test
    fun pictureLineReading() {
        assertEquals("a\"b.png", CollisionFiles.pictureOf("mcol 1\npicture = res(\"a\\\"b.png\")\n"))
        assertEquals("a\\b.png", CollisionFiles.pictureOf("mcol 1\npicture = res(\"a\\\\b.png\")\n"))
        // a comment line must not count
        assertNull(CollisionFiles.pictureOf("mcol 1\n# picture = res(\"x.png\")\nsize = [1, 1]\n"))
        // picture with spaces around
        assertEquals("x.png", CollisionFiles.pictureOf("mcol 1\n   picture   =   res(  \"x.png\"  )\n"))
        // CRLF
        assertEquals("x.png", CollisionFiles.pictureOf("mcol 1\r\npicture = res(\"x.png\")\r\nsize = [1, 1]\r\n"))
        // the first one wins; empty text
        assertEquals("a.png", CollisionFiles.pictureOf("picture = res(\"a.png\")\npicture = res(\"b.png\")\n"))
        assertNull(CollisionFiles.pictureOf(""))
        // a picture that is not in the editor's own form
        assertNull(CollisionFiles.pictureOf("mcol 1\npicture = \"x.png\"\n"))
    }

    // ---- undo -------------------------------------------------------------------------------------------

    @Test
    fun undoRedoSequences() {
        val u = SnapshotUndo<Int>()
        assertNull(u.undo(0))
        assertNull(u.redo(0))
        u.push(1); u.push(2)
        assertEquals(2, u.undo(3))
        assertEquals(1, u.undo(2))
        assertEquals(2, u.redo(1))
        assertEquals(3, u.redo(2))
        assertNull(u.redo(3))
        // push after undo clears redo
        assertEquals(2, u.undo(3))
        u.push(9)
        assertFalse(u.canRedo)
        u.clear()
        assertFalse(u.canUndo)
        assertFalse(u.canRedo)
    }

    @Test
    fun undoLimitsAreSafeForZeroAndOne() {
        val z = SnapshotUndo<Int>(limit = 0)
        z.push(1)
        assertFalse(z.canUndo)
        assertNull(z.undo(2))
        val o = SnapshotUndo<Int>(limit = 1)
        o.push(1); o.push(2)
        assertEquals(2, o.undo(3))
        assertNull(o.undo(2))
        assertEquals(3, o.redo(2))
    }

    @Test
    fun redoStackIsBoundedToo() {
        val u = SnapshotUndo<Int>(limit = 5)
        for (i in 1..5) u.push(i)
        var cur = 6
        repeat(5) { cur = u.undo(cur)!! }
        // five redos possible, not more
        var n = 0
        while (u.redo(cur)?.also { cur = it } != null) n++
        assertEquals(5, n)
    }

    @Test
    fun restoreAfterFailedRedo() {
        val u = SnapshotUndo<Int>()
        u.push(1)
        val back = u.undo(2)!!
        val again = u.redo(back)!!
        u.restore(again, wasUndo = false)
        assertTrue(u.canRedo)
        assertEquals(2, u.redo(1))
    }

    // ---- text / numbers / json -------------------------------------------------------------------------

    @Test
    fun numbersAreRoundedLikeTheEngine() {
        assertEquals("0", McolNumbers.format(-0.0))
        assertEquals("0", McolNumbers.format(0.004))
        assertEquals("0", McolNumbers.format(-0.004))
        assertEquals("12.5", McolNumbers.format(12.5))
        assertEquals("-3", McolNumbers.format(-3.0))
        assertEquals("0", McolNumbers.format(Double.NaN))
        assertEquals("0", McolNumbers.format(Double.POSITIVE_INFINITY))
        assertFalse(McolNumbers.format(1e20).contains("e", ignoreCase = true))
        assertFalse(McolNumbers.format(1e-20).contains("e", ignoreCase = true))
        assertEquals("100000", McolNumbers.format(99999.999))
        // locale must not matter
        val old = java.util.Locale.getDefault()
        try {
            java.util.Locale.setDefault(java.util.Locale("ru", "RU"))
            assertEquals("12.5", McolNumbers.format(12.5))
        } finally {
            java.util.Locale.setDefault(old)
        }
    }

    @Test
    fun modelTextWithHostileValues() {
        val m = McolModel(
            picture = "pictures/a\"b\\c.png",
            width = 64.0, height = 48.0,
            shapes = listOf(
                McolShape(ShapeKind.Circle, x = Double.NaN, y = 1e30, r = -2.0),
                McolShape(ShapeKind.Polygon, points = emptyList()),
                McolShape(ShapeKind.Rect, w = 1.0, h = 1.0, rotation = 360.0, extra = "  a: 1  "),
            ),
            extra = "note = 5",
        )
        val t = m.toText()
        assertTrue(t.startsWith("mcol 1\n"))
        assertTrue("quote not escaped: $t", t.contains("picture = res(\"pictures/a\\\"b\\\\c.png\")"))
        assertFalse("NaN leaked: $t", t.contains("NaN") || t.contains("Infinity"))
        assertTrue(t.contains("note = 5"))
        assertTrue(t.contains("a: 1"))
        assertTrue(t.endsWith("]\n"))
    }

    @Test
    fun jsonReadingHostileAnswers() {
        for (j in listOf("", "{", "[]", "null", "5", "\"x\"", "{\"ok\":false}", "{\"status\":\"ok\"}", "{\"status\":\"ok\",\"size\":[1]}",
            "{\"status\":\"ok\",\"size\":[\"a\",null],\"shapes\":[1,2,{\"kind\":\"nope\"},{\"kind\":\"circle\",\"x\":\"s\"}]}",
            "{\"status\":\"error\",\"error\":5}", "{\"status\":\"error\",\"error\":{\"line\":\"x\"}}",
            "{\"status\":\"ok\",\"size\":[1,1],\"pieces\":[{\"shape\":0,\"circle\":[1]},{\"capsule\":5},{}],\"problems\":[1,{\"shape\":\"x\"}]}",
            "{\"status\":\"ok\",\"size\":[1,1],\"shapes\":[{\"kind\":\"polygon\",\"points\":[[1],[1,2,3],5,[1,2]]}]}")) {
            McolJson.read(j)
            McolJson.write(j)
            McolJson.trace(j)
        }
        val r = McolJson.read("{\"status\":\"ok\",\"size\":[1,1],\"shapes\":[{\"kind\":\"polygon\",\"points\":[[1],[1,2,3],5,[1,2]]}]}") as McolRead.Ok
        assertEquals(listOf(Pt(1.0, 2.0)), r.model.shapes[0].points)
    }

    @Test
    fun traceJsonDropsDegenerateOutlines() {
        val t = McolJson.trace("{\"ok\":true,\"size\":[10,10],\"outlines\":[[[0,0],[1,1]],[[0,0],[1,0],[0,1]]],\"points\":5,\"pieceCount\":1}")!!
        assertEquals(1, t.outlines.size)
        assertNull(McolJson.trace("{\"ok\":true,\"outlines\":[]}"))
    }

    // ---- hit tests ----------------------------------------------------------------------------------

    @Test
    fun containsAndPickOnDegenerateShapes() {
        val empty = McolShape(ShapeKind.Polygon)
        val two = poly(0.0 to 0.0, 5.0 to 5.0)
        assertFalse(McolShapes.contains(empty, Pt(0.0, 0.0)))
        assertFalse(McolShapes.contains(two, Pt(2.0, 2.0)))
        McolShapes.bounds(empty)
        McolShapes.outline(empty)
        McolShapes.ghosts(empty)
        McolShapes.bounds(two)
        val zeroRect = McolShape(ShapeKind.Rect, w = 0.0, h = 0.0)
        McolShapes.contains(zeroRect, Pt(0.0, 0.0))
        McolShapes.outline(zeroRect)
        val m = model(empty, two, zeroRect)
        McolHit.pick(m, Pt(0.0, 0.0), null, false)
        McolHit.inside(m, Pt(0.0, 0.0))
    }

    @Test
    fun rotatedBoxContainsAreCorrect() {
        val r = McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 40.0, h = 10.0, rotation = 90.0)
        assertTrue(McolShapes.contains(r, Pt(0.0, 15.0)))
        assertFalse(McolShapes.contains(r, Pt(15.0, 0.0)))
        val cap = McolShape(ShapeKind.Capsule, w = 40.0, h = 10.0)
        assertTrue(McolShapes.contains(cap, Pt(19.0, 0.0)))
        assertFalse(McolShapes.contains(cap, Pt(19.9, 4.9)))
    }

    @Test
    fun coordinateConversionRoundTrips() {
        for ((w, h) in listOf(1.0 to 1.0, 63.0 to 47.0, 4096.0 to 1.0)) {
            for ((x, y) in listOf(0.0 to 0.0, w to h, w / 2 to h / 2, 0.5 to 0.25)) {
                val p = McolCoords.toFile(x, y, w, h)
                val b = McolCoords.toPicture(p, w, h)
                assertEquals(x, b.x, 1e-9)
                assertEquals(y, b.y, 1e-9)
            }
        }
    }
}
